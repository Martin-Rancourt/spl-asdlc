//! `spl-asdlc tick` (`docs/reference/07-the-bridge.md`): one pass over one
//! repository. It reads GitHub and the tracker, decides with the method
//! (`crate::method`), writes the effects, and records each action in the
//! action log.
//!
//! Every write goes through [`Tick::act`]: it is logged with the facts it
//! rested on, a failure is logged and retried at the next tick, and a dry run
//! records the action as what it would do. A decision whose effect is
//! already in place calls no write and leaves no entry: a tick with nothing
//! to do writes nothing, anywhere (invariant 7), but the action log's note
//! of why a PR waits when that reason changes ([`Report::waiting`]).

pub mod auto_candidate;
pub mod backoff;
pub mod ci_rerun;
pub mod closure;
pub mod contract_check;
pub mod contract_decision;
pub mod escalation;
pub mod identity;
pub mod link;
pub mod merge;
pub mod merge_back;
pub mod method_texts;
pub mod pause;
pub mod pin_update;
pub mod post_deploy;
pub mod publication_alert;
pub mod release;
pub mod release_note;
pub mod release_steps;
pub mod retract;
pub mod several_tickets;
pub mod stranded_review;
pub mod sweep;
pub mod tracker_verdict;

#[cfg(test)]
pub(crate) mod release_tests;
#[cfg(test)]
mod tests;

use std::time::Instant;

use serde_json::Value;

use crate::action_log::{ActionLog, Outcome};
use crate::config::Config;
use crate::github::{GitHub, PullRequest, RepoSlug, Timestamp};
use crate::notify::Signal;
use crate::tracker::Tracker;

/// What one tick works with.
pub struct Tick<'a> {
    pub config: &'a Config,
    pub repo: RepoSlug,
    pub github: &'a dyn GitHub,
    pub tracker: &'a dyn Tracker,
    pub signal: &'a dyn Signal,
    /// The login GitHub shows on the bridge's own comments: markers are read
    /// only there.
    pub github_login: String,
    pub now: Timestamp,
    /// The tick stops taking new decisions past this instant (a host's
    /// budget); what it skipped is taken at the next tick.
    pub deadline: Option<Instant>,
    pub dry_run: bool,
    /// The method's texts this tick has read ([`method_texts`]): each pin
    /// and each file once.
    pub method_texts: method_texts::MethodTexts,
    /// Little is left of the GitHub quota ([`crate::quota::Pace::Low`]):
    /// the sweep of merged and closed PRs waits for a later tick.
    pub low_quota: bool,
    /// Words no committed release note may carry, read from the host's
    /// `SPL_ASDLC_FORBIDDEN_WORDS` ([`release_note::parse_forbidden_words`]):
    /// the same list `scripts/check-no-instance-names.sh` reads in CI, which
    /// never runs on a note the GO commits straight to the release branch
    /// (ASDLC-8D5N). Empty when the host sets none.
    pub forbidden_words: Vec<String>,
}

/// What a tick did, for its host.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// Actions taken (or, in a dry run, that would be taken).
    pub actions: usize,
    /// Actions that failed, and decisions that could not be taken because a
    /// read failed: each is retried at the next tick.
    pub failures: Vec<String>,
    /// The deadline cut the tick short.
    pub out_of_time: bool,
    /// The PRs the merge pass holds, each with why (spec 07): said at every
    /// tick, written nowhere but the action log, and there only when the
    /// reason changes.
    pub waiting: Vec<Waiting>,
    /// The pause switch is on (`pause::VARIABLE`): the tick wrote nothing
    /// but, once, the notice on the release item of a cycle in flight.
    pub paused: bool,
    /// What the host should know that is no failure: a pause switch that
    /// could not be read, and so did not pause.
    pub notes: Vec<String>,
    /// The release tags this tick retracts, or began to: no ticket is
    /// settled as shipped in one of them, whatever a read made before the
    /// retraction says (ASDLC-6B6M).
    pub retracting: std::collections::BTreeSet<String>,
}

/// What became of a notice ([`Tick::notify`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    /// Sent through every channel that takes its event.
    Sent,
    /// No configured channel takes its event: nothing to send.
    NoChannel,
}

/// A PR the merge pass holds, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub pr: u64,
    pub head: String,
    pub reason: String,
}

impl Waiting {
    /// What the action log is about.
    pub fn object(&self) -> String {
        format!("pr#{}", self.pr)
    }
}

impl std::fmt::Display for Waiting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "waiting: pr#{} {}", self.pr, self.reason)
    }
}

impl Report {
    pub fn ok(&self) -> bool {
        self.failures.is_empty() && !self.out_of_time
    }

    /// One line per PR the merge pass holds: `waiting: pr#<n> <reason>`.
    pub fn waiting_lines(&self) -> Vec<String> {
        self.waiting.iter().map(Waiting::to_string).collect()
    }

    /// One line for a host's job log.
    pub fn summary(&self) -> String {
        let mut s = if self.paused {
            format!("paused by {}: ", pause::VARIABLE)
        } else {
            String::new()
        };
        s.push_str(&format!("{} action(s)", self.actions));
        if !self.failures.is_empty() {
            s.push_str(&format!(
                ", {} failure(s): {}",
                self.failures.len(),
                self.failures.join("; ")
            ));
        }
        if self.out_of_time {
            s.push_str(", stopped at the time budget");
        }
        for n in &self.notes {
            s.push_str(&format!("; {n}"));
        }
        s
    }
}

impl Tick<'_> {
    /// Whether the tick may still take a decision.
    pub fn in_time(&self) -> bool {
        self.deadline.is_none_or(|d| Instant::now() < d)
    }

    /// Perform one write and log it. `None` when it failed (logged, and
    /// reported as a failure).
    pub fn act<T>(
        &self,
        log: &mut ActionLog,
        report: &mut Report,
        object: &str,
        action: &str,
        inputs: Value,
        write: impl FnOnce() -> Result<T, String>,
    ) -> Option<T> {
        let result = write();
        let outcome = match &result {
            Ok(_) if self.dry_run => Outcome::WouldDo,
            Ok(_) => Outcome::Done,
            Err(e) => Outcome::Failed(e.clone()),
        };
        log.record(self.now, &self.repo, object, action, inputs, outcome);
        match result {
            Ok(v) => {
                report.actions += 1;
                Some(v)
            }
            Err(e) => {
                report.failures.push(format!("{object}: {action}: {e}"));
                None
            }
        }
    }

    /// Send a notice through the channels that take `event` (spec 07,
    /// "Notices"). No configured channel takes it: nothing to send, which
    /// is not a failure and writes nothing here (the caller's tracker or PR
    /// comment is the record, and marks the notice done). A channel that
    /// takes it and fails is a failure: logged, retried at the next tick.
    /// `None` when it failed.
    pub fn notify(
        &self,
        log: &mut ActionLog,
        report: &mut Report,
        object: &str,
        event: &str,
        inputs: Value,
        text: &str,
    ) -> Option<Notice> {
        if !self.signal.takes(event) {
            return Some(Notice::NoChannel);
        }
        self.act(
            log,
            report,
            object,
            &format!("notify {event}"),
            inputs,
            || self.signal.signal(event, text).map(|_| ()),
        )
        .map(|()| Notice::Sent)
    }

    /// A decision that could not be taken because a read failed: nothing is
    /// written, the failure is reported, the next tick retries (fail closed).
    pub fn unreadable(&self, report: &mut Report, object: &str, detail: impl std::fmt::Display) {
        report.failures.push(format!("{object}: {detail}"));
    }

    /// A PR the merge pass holds: why goes in the report, nothing is
    /// written to GitHub or the tracker. Said once per PR and tick (the
    /// first reason found).
    pub fn wait(&self, report: &mut Report, pr: &PullRequest, reason: impl Into<String>) {
        if report.waiting.iter().any(|w| w.pr == pr.number) {
            return;
        }
        report.waiting.push(Waiting {
            pr: pr.number,
            head: pr.head_sha.clone(),
            reason: reason.into(),
        });
    }
}

/// Reconcile pins without starving the passes that serve the update PR
/// itself and already-cut releases. The cut verb keeps its own refusal.
pub fn run_with_pin_sync(t: &Tick, log: &mut ActionLog, sync_pins: bool) -> Report {
    let mut report = Report::default();
    if sync_pins {
        pin_update::complete_updates(t, log, &mut report);
        pin_update::reconcile(t, log, &mut report);
    }
    let normal = run(t, log);
    report.actions += normal.actions;
    report.failures.extend(normal.failures);
    report.out_of_time |= normal.out_of_time;
    report.waiting.extend(normal.waiting);
    report.paused |= normal.paused;
    report.notes.extend(normal.notes);
    report.retracting.extend(normal.retracting);
    report
}

/// One tick over the repository of `t.config`: the release pass (with its
/// closure), the PR pass, the sweep, the post-deploy validation (spec 07,
/// "What a tick does"). Every green PR is merged before a failing one is
/// refreshed or handed back (invariant 6). The pause switch, read first, stops it before any pass
/// ([`pause`]). The caller flushes the action log.
pub fn run(t: &Tick, log: &mut ActionLog) -> Report {
    let mut report = Report::default();
    match pause::switch(t.github, &t.repo) {
        pause::Switch::On(variable) => {
            report.paused = true;
            pause::notice(t, log, &mut report, &variable);
            return report;
        }
        pause::Switch::Unreadable(e) => report.notes.push(format!(
            "the pause switch {} could not be read, so the bridge acts as not paused (the GitHub App needs Variables: read): {e}",
            pause::VARIABLE
        )),
        pause::Switch::Off | pause::Switch::Other(_) => {}
    }
    passes(t, log, &mut report);
    // Why each held PR waits is in the report at every tick; the log keeps
    // it only when it changes (a dry run keeps nothing).
    if !t.dry_run {
        for w in &report.waiting {
            log.note_waiting(t.now, &t.repo, &w.object(), &w.head, &w.reason);
        }
    }
    report
}

fn passes(t: &Tick, log: &mut ActionLog, report: &mut Report) {
    if !t.in_time() {
        report.out_of_time = true;
        return;
    }
    release::pass(t, log, report);
    if !t.in_time() {
        report.out_of_time = true;
        return;
    }
    let pass = merge::pass(t, log, report);

    // Every green candidate, oldest first; a refused merge does not starve
    // the others. A project that wants its PRs up to date merges one per
    // base: the next one is behind once the first lands.
    let mut moved: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
    for c in &pass.candidates {
        if !t.in_time() {
            report.out_of_time = true;
            break;
        }
        if t.config.review.require_up_to_date && moved.contains(c.pr.base_ref.as_str()) {
            t.wait(
                report,
                &c.pr,
                format!(
                    "ready, but {} moved this tick and the project requires an up-to-date branch",
                    c.pr.base_ref
                ),
            );
            continue;
        }
        if merge::merge(t, log, report, c, &pass.open) {
            moved.insert(&c.pr.base_ref);
        }
    }
    merge::deferred(t, log, report, &pass);
    if t.low_quota {
        report.notes.push(
            "the sweep of merged and closed PRs waits: little is left of the GitHub quota".into(),
        );
    } else if t.in_time() {
        sweep::pass(t, log, report, &pass.open);
    } else {
        report.out_of_time = true;
        return;
    }
    if t.in_time() {
        escalation::pass(t, log, report, &pass.open);
    } else {
        report.out_of_time = true;
        return;
    }
    if t.in_time() {
        post_deploy::pass(t, log, report);
    } else {
        report.out_of_time = true;
    }
}
