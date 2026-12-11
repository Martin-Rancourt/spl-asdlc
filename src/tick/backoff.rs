//! The back-off of a write GitHub refused for good (ASDLC-7FV4,
//! `docs/reference/07-the-bridge.md`, "Refusals the bridge backs off").
//!
//! A merge, a branch update or the contract check that GitHub refuses with
//! a 403 or a 405 (a missing App permission, a repository rule) gets the
//! same answer at every tick while nothing changes: retried every few
//! minutes, it spends the installation's quota, which every repository the
//! App serves shares. Such a refusal is said once on the PR, with its remedy
//! when the message names one, and the write is tried again only after a
//! delay, one hour doubled at each new refusal of the same answer (at most a
//! day), or at once when the PR's head changes.
//!
//! The state lives in the action log, like the waiting notes: each attempt
//! of a gated write carries its key (`backoff`: kind, target, head), each
//! refusal its answer (`refused`: status, digest, message); a tick reads the
//! last row of refusals back ([`ActionLog::refusals`]). Losing the file costs
//! one more try, never a duplicate. Any other failure (a 5xx, a timeout, a
//! rate limit, a PR GitHub says is not mergeable while it computes it, a
//! moved base) is retried at the next tick, as before.

use serde_json::{Value, json};

use crate::action_log::{ActionLog, BACKOFF, REFUSED};
use crate::github::{PullRequest, Timestamp, WriteError};
use crate::method::texts;

use crate::tracker::Decision;

use super::merge::{for_tracker, say_once, say_once_on_item};
use super::{Report, Tick};

/// The first delay after a refusal, in seconds: one hour.
pub const FIRST_DELAY: i64 = 3600;
/// The longest delay, in seconds: one day.
pub const LONGEST_DELAY: i64 = 24 * 3600;

/// A write the bridge backs off: its kind (`merge`, `update branch`,
/// `contract check`), what it acts on (`pr#12`, `repository`), and the head
/// it was tried at (empty when the answer does not depend on one).
#[derive(Debug, Clone)]
pub struct Gate<'a> {
    pub kind: &'static str,
    pub target: String,
    pub head: &'a str,
    /// The ticket the PR implements, when it has one: a refusal for good
    /// waits for a person, so it is asked on the ticket too (ASDLC-PPSS).
    pub ticket: Option<&'a str>,
}

impl<'a> Gate<'a> {
    /// A write on a PR, at its head.
    pub fn pr(kind: &'static str, pr: &'a PullRequest) -> Gate<'a> {
        Gate {
            kind,
            target: format!("pr#{}", pr.number),
            head: &pr.head_sha,
            ticket: None,
        }
    }

    /// The same write, on the PR of this ticket.
    pub fn of_ticket(mut self, key: &'a str) -> Gate<'a> {
        self.ticket = Some(key);
        self
    }
}

/// The marker kind of the bridge's request on a ticket whose PR's write
/// GitHub refused for good.
pub const ASK_KIND: &str = "refused-ask";

/// A refusal a retry cannot change: its status and its normalised message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub status: u16,
    pub message: String,
}

impl Refusal {
    pub fn reason(&self) -> String {
        texts::digest(&self.message.to_lowercase())
    }
}

/// The wordings of a 403 or a 405 that a retry may change, whatever else
/// the message says: a rate limit (primary or secondary), GitHub's abuse
/// detection, mergeability GitHub is still computing after a push or a check
/// turning green, a base or head that moved, an explicit "try again".
const TRANSIENT: [&str; 6] = [
    "rate limit",
    "abuse",
    "mergeable",
    "was modified",
    "try again",
    "try the merge again",
];

/// The wordings that name a cause a retry cannot change: a missing App
/// permission or a repository rule.
const PERMANENT: [&str; 5] = [
    "permission",
    "resource not accessible by integration",
    "repository rule",
    "rule violation",
    "protected branch",
];

/// The refusal GitHub would repeat, if this answer is one: a 403 or a 405
/// whose message names a missing permission or a repository rule, and no
/// rate limit, mergeability or invitation to try again. Anything else (a
/// 405 "Pull Request is not mergeable", another 403 or 405, a 5xx, no
/// status, a 409, a 422) is retried at the next tick.
pub fn permanent(status: Option<u16>, detail: &str) -> Option<Refusal> {
    let status = status.filter(|s| matches!(s, 403 | 405))?;
    let message = normalise(detail);
    let lower = message.to_lowercase();
    if TRANSIENT.iter().any(|w| lower.contains(w)) {
        return None;
    }
    if !PERMANENT.iter().any(|w| lower.contains(w)) {
        return None;
    }
    Some(Refusal { status, message })
}

/// GitHub's message, without the `HTTP <status>:` prefix the client adds,
/// its whitespace collapsed.
fn normalise(detail: &str) -> String {
    let d = detail.trim();
    let d = match d.strip_prefix("HTTP ") {
        Some(rest) => match rest.split_once(':') {
            Some((code, msg)) if code.chars().all(|c| c.is_ascii_digit()) => msg,
            _ => d,
        },
        None => d,
    };
    d.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What to do about a refusal, when its message names it.
pub fn remedy(message: &str) -> Option<&'static str> {
    let m = message.to_lowercase();
    if m.contains("workflow") {
        Some(
            "The GitHub App needs the Workflows permission (read and write) to write a branch \
             that changes a file under `.github/workflows/`: grant it, or merge this PR by hand.",
        )
    } else if m.contains("resource not accessible by integration") {
        Some("The GitHub App lacks a permission this action needs: `spl-asdlc doctor` names it.")
    } else if m.contains("rule") || m.contains("protected branch") {
        Some(
            "A repository rule or the branch protection refuses it: change the rule or its \
             bypass list, or merge this PR by hand.",
        )
    } else {
        None
    }
}

/// The delay after `count` refusals in a row of the same answer: one hour,
/// doubled at each one, at most a day.
pub fn delay(count: u32) -> i64 {
    let doublings = count.saturating_sub(1).min(16);
    (FIRST_DELAY << doublings).min(LONGEST_DELAY)
}

/// A write held by the back-off: the last refusal, and when it is tried
/// again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub status: u64,
    pub message: String,
    pub until: Timestamp,
}

impl Held {
    /// Why it waits, for the tick's report.
    pub fn reason(&self, kind: &str) -> String {
        format!(
            "GitHub refused its {kind} at this head (HTTP {}: {}); tried again after {}, or at once on a new head",
            self.status, self.message, self.until
        )
    }
}

/// Whether the back-off holds this write now: GitHub refused it for good at
/// this head, and its delay has not run out.
pub fn held(t: &Tick, log: &mut ActionLog, gate: &Gate) -> Option<Held> {
    let r = log.refusals(&t.repo, gate.kind, &gate.target)?;
    if r.head != gate.head {
        return None;
    }
    let until = Timestamp(r.last.0 + time::Duration::seconds(delay(r.count)));
    (t.now < until).then_some(Held {
        status: r.status,
        message: r.message,
        until,
    })
}

/// The inputs of an attempt of a gated write: its key, and its refusal.
pub fn inputs(mut inputs: Value, gate: &Gate, refusal: Option<&Refusal>) -> Value {
    if !inputs.is_object() {
        inputs = json!({});
    }
    inputs[BACKOFF] = json!({"kind": gate.kind, "target": gate.target, "head": gate.head});
    if let Some(r) = refusal {
        inputs[REFUSED] = json!({"status": r.status, "reason": r.reason(), "message": r.message});
    }
    inputs
}

/// [`Tick::act`] for a write GitHub may refuse for good: held by the back-off,
/// it is not tried, and the PR waits with why; refused for good, the failure
/// carries its remedy and the PR is told once. `None` when it was not done.
#[allow(clippy::too_many_arguments)]
pub fn act<T>(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    object: &str,
    action: &str,
    facts: Value,
    gate: &Gate,
    pr: &PullRequest,
    write: impl FnOnce() -> Result<T, WriteError>,
) -> Option<T> {
    if let Some(h) = held(t, log, gate) {
        t.wait(report, pr, h.reason(gate.kind));
        return None;
    }
    let result = write();
    let refusal = result
        .as_ref()
        .err()
        .and_then(|e| permanent(e.status, &e.detail));
    let done = t.act(
        log,
        report,
        object,
        action,
        inputs(facts, gate, refusal.as_ref()),
        || {
            result.map_err(
                |e| match refusal.as_ref().and_then(|r| remedy(&r.message)) {
                    Some(r) => format!("{e} ({r})"),
                    None => e.to_string(),
                },
            )
        },
    );
    if let Some(r) = &refusal {
        tell(t, log, report, pr, gate, r);
    } else if done.is_some() {
        settle(t, log, report, pr, gate, None);
    }
    done
}

/// Say on the PR, once per write, head and answer, that GitHub refused it
/// and what the bridge does now.
fn tell(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: &PullRequest,
    gate: &Gate,
    r: &Refusal,
) {
    let reason = r.reason();
    let remedy = remedy(&r.message)
        .map(|m| format!(" {m}"))
        .unwrap_or_default();
    say_once(
        t,
        log,
        report,
        pr,
        "refused",
        &[
            ("action", gate.kind),
            ("head", gate.head),
            ("reason", &reason),
        ],
        &format!(
            "GitHub refused the {} of this PR at `{}` (HTTP {}: {}).{remedy} The bridge does not \
             try it again at every pass: it waits one hour, twice as long after each new refusal \
             of the same answer (at most a day), and tries at once when the head changes.",
            gate.kind, gate.head, r.status, r.message
        ),
    );
    ask(t, log, report, pr, gate, r, &remedy);
}

/// The marker of the request on the ticket for this write, head and answer.
fn ask_marker(pr: &PullRequest, gate: &Gate, r: &Refusal) -> String {
    texts::marker(
        ASK_KIND,
        &[
            ("pr", &pr.number.to_string()),
            ("action", gate.kind),
            ("head", gate.head),
            ("reason", &r.reason()),
        ],
    )
}

/// Whether a request is the bridge's for this PR's write, whatever its head
/// and answer.
fn asks_for(question: &str, pr: &PullRequest, gate: &Gate) -> bool {
    let marker = texts::marker(
        ASK_KIND,
        &[("pr", &pr.number.to_string()), ("action", gate.kind)],
    );
    question.contains(&format!("{} ", texts::token(&marker)))
}

/// A refusal for good waits for a person (a permission to grant, a rule of
/// the repository to change), never for the implementer: the ticket, which
/// stays In Review, asks it as a decision request where the tracker has
/// them, once per write, head and answer, and in a comment elsewhere
/// (ASDLC-PPSS). An earlier request of the same write is withdrawn.
fn ask(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: &PullRequest,
    gate: &Gate,
    r: &Refusal,
    remedy: &str,
) {
    let Some(key) = gate.ticket else { return };
    let text = format!(
        "GitHub refused the {kind} of PR #{n} ({url}) at `{head}` (HTTP {status}: {message}).{remedy} \
         Nothing in the ticket or the PR can change this answer: a person with access to the \
         repository's settings or to the App's permissions has to act. Once that is done, answer \
         this request; the bridge tries again within a day, or at once on a new head.",
        kind = gate.kind,
        n = pr.number,
        url = pr.url,
        head = texts::short(gate.head),
        status = r.status,
        message = r.message,
    );
    let current = ask_marker(pr, gate, r);
    if !t.tracker.holds_decisions() {
        say_once_on_item(
            t,
            log,
            report,
            key,
            ASK_KIND,
            &[
                ("pr", &pr.number.to_string()),
                ("action", gate.kind),
                ("head", gate.head),
                ("reason", &r.reason()),
            ],
            &text,
        );
        return;
    }
    let Some(ours) = settle(t, log, report, pr, gate, Some(&current)) else {
        return;
    };
    if ours
        .iter()
        .any(|d| !d.withdrawn && texts::has_marker(&d.question, &current))
    {
        return;
    }
    let q = for_tracker(t, &format!("{text}\n\n{current}"));
    t.act(
        log,
        report,
        key,
        "request refusal decision",
        json!({"pr": pr.number, "action": gate.kind}),
        || {
            t.tracker
                .request_decision(key, &q)
                .map_err(|e| e.to_string())
        },
    );
}

/// Withdraw the bridge's open requests for this PR's write but the one that
/// carries `keep`; on a success (`keep` `None`), every one. Returns the
/// requests of this write, `None` when they could not be read.
fn settle(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: &PullRequest,
    gate: &Gate,
    keep: Option<&str>,
) -> Option<Vec<Decision>> {
    let key = gate.ticket?;
    if !t.tracker.holds_decisions() {
        return Some(Vec::new());
    }
    let ours: Vec<Decision> = match t.tracker.decisions(key) {
        Ok(all) => all
            .into_iter()
            .filter(|d| d.by_bridge && asks_for(&d.question, pr, gate))
            .collect(),
        Err(e) => {
            t.unreadable(report, key, format!("the decision requests: {e}"));
            return None;
        }
    };
    for d in ours
        .iter()
        .filter(|d| d.is_open() && !keep.is_some_and(|k| texts::has_marker(&d.question, k)))
    {
        t.act(
            log,
            report,
            key,
            "withdraw refusal decision",
            json!({"pr": pr.number, "request": d.id}),
            || {
                t.tracker
                    .withdraw_decision(key, &d.id)
                    .map_err(|e| e.to_string())
            },
        );
    }
    Some(ours)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_403_or_405_that_no_retry_changes_is_permanent() {
        let workflows = "HTTP 405: refusing to allow a GitHub App to create or update workflow \
                         `.github/workflows/ci.yml` without `workflows` permission";
        let r = permanent(Some(405), workflows).unwrap();
        assert_eq!(r.status, 405);
        assert!(r.message.starts_with("refusing to allow"), "{r:?}");
        assert!(remedy(&r.message).unwrap().contains("Workflows permission"));
        assert!(permanent(Some(405), "HTTP 405: Repository rule violations found").is_some());
        assert!(
            permanent(
                Some(405),
                "HTTP 405: At least 1 approving review is required. Protected branch update failed"
            )
            .is_some()
        );
        assert!(
            permanent(
                Some(403),
                "HTTP 403: Resource not accessible by integration"
            )
            .is_some()
        );
        for (status, detail) in [
            (Some(502), "HTTP 502: bad gateway"),
            (None, "timed out"),
            (Some(409), "HTTP 409: Head branch was modified"),
            (
                Some(403),
                "HTTP 403: API rate limit exceeded for installation",
            ),
            (
                Some(403),
                "HTTP 403: You have exceeded a secondary rate limit",
            ),
            (
                Some(405),
                "HTTP 405: Base branch was modified. Review and try the merge again.",
            ),
            (Some(405), "HTTP 405: Pull Request is not mergeable"),
            (Some(405), "HTTP 405: not now"),
        ] {
            assert_eq!(permanent(status, detail), None, "{status:?} {detail}");
        }
        assert_eq!(
            permanent(Some(403), "HTTP 403:  Repository rule\n violations found")
                .unwrap()
                .message,
            "Repository rule violations found",
            "whitespace does not make another answer"
        );
    }

    #[test]
    fn the_delay_starts_at_an_hour_and_doubles_up_to_a_day() {
        assert_eq!(delay(1), 3600);
        assert_eq!(delay(2), 7200);
        assert_eq!(delay(3), 4 * 3600);
        assert_eq!(delay(5), 16 * 3600);
        assert_eq!(delay(6), 24 * 3600);
        assert_eq!(delay(1000), 24 * 3600);
    }
}
