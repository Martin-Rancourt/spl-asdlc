//! The next candidate cut by the bridge (`release.auto_candidate = true`,
//! `docs/reference/05-release-cycle.md` §7, rule C8WN): once the release
//! branch moved past the latest candidate with more than bookkeeping and
//! every fix of the release is merged, the bridge dispatches the cut
//! workflow (`candidate`) on the release branch, once per branch head.
//!
//! Every fix of the release is merged when no gate-fix ticket of the
//! release (a child of the release item carrying the gate-fix marker) and
//! no open blocker of the release item, read as the GO reads them
//! ([`release::open_blockers`], ASDLC-5YDU: a ticket that `blocks` it, the
//! bridge's note task aside, or a blocking finding whose relation is
//! missing), is still before To Deploy. A
//! ticket still before To Deploy whose fix is merged into the release
//! branch counts as merged on the same tick, before the PR pass moves its
//! status, and a gate-fix ticket that no PR into the release branch names
//! holds nothing (ASDLC-32FE, [`open_fixes`]). While a ticket holds the
//! cut, the bridge says which on the release item, once per branch head.
//! The
//! bridge never cuts a candidate already reaching its GO (the GO computed,
//! or the release tag already there), nor past the last allowed pass
//! (`release.max_rc_passes`): there the escalation hands the cycle to the
//! owner (§10).
//!
//! The dispatch is written first, then the comment that carries its marker
//! on the release item: a dispatch that failed writes no marker and is
//! retried at the next tick; a head whose marker is there is never
//! dispatched again. Without `auto_candidate` nothing is dispatched, and
//! `release status` says the branch moved past the candidate and that a cut
//! is due.

use serde_json::json;

use crate::action_log::ActionLog;
use crate::github::PullRequest;
use crate::method::release::go::GoDecision;
use crate::method::release::shape::Shape;
use crate::method::texts;
use crate::method::ticket_state::{self, Facts};
use crate::method::vocabulary::Status;
use crate::tracker::Item;

use super::identity;
use super::link::{self, Linked};
use super::merge::{for_tracker, tracker_said};
use super::release::{self, Candidate};
use super::release_note;
use super::{Report, Tick};

/// The marker of the cut the bridge dispatched for `branch` at `head`.
pub fn marker(branch: &str, head: &str) -> String {
    texts::marker("auto-candidate", &[("branch", branch), ("head", head)])
}

/// A signed, candidate-scoped request for exactly one additional candidate.
/// Author ids come from the tracker; comment text never supplies identity.
pub(super) fn extra_candidate(t: &Tick, item: &Item, c: &Candidate) -> Result<bool, String> {
    let marker = texts::marker("allow-candidate", &[("candidate", &c.tag)]);
    let comments = t.tracker.comments(&item.key).map_err(|e| e.to_string())?;
    let requests: Vec<_> = comments
        .iter()
        .filter(|comment| {
            !comment.by_bridge && super::tracker_verdict::opens_with(&comment.body, &marker)
        })
        .collect();
    if requests.is_empty() {
        return Ok(false);
    }
    let owner = t
        .tracker
        .user(&t.config.owner.tracker_user)
        .map_err(|e| e.to_string())?;
    let signed_by = |id: &str| {
        requests.iter().any(|comment| {
            comment
                .author
                .as_ref()
                .is_some_and(|author| author.id == id)
        })
    };
    if signed_by(&owner.id) {
        return Ok(true);
    }
    Ok(cfg_coordinator(t)?.is_some_and(|coordinator| signed_by(&coordinator.id)))
}

fn cfg_coordinator(t: &Tick) -> Result<Option<crate::tracker::User>, String> {
    release::section(t)
        .coordinator_assignee
        .as_ref()
        .map(|name| t.tracker.user(name).map_err(|e| e.to_string()))
        .transpose()
}

/// Cut the next candidate when the policy lets the bridge and the facts
/// call for it. `merged_pulls` are the PRs merged into `branch`, as the
/// release pass read them. Reads fail closed: nothing is dispatched, the
/// failure is reported and the next tick retries.
#[allow(clippy::too_many_arguments)]
pub fn cut(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    item: &Item,
    c: &Candidate,
    branch: &str,
    label: &str,
    decision: &GoDecision,
    merged_pulls: &[PullRequest],
) {
    let cfg = release::section(t);
    let extra = if c.pass() >= u64::from(cfg.max_rc_passes) {
        match extra_candidate(t, item, c) {
            Ok(extra) => extra,
            Err(e) => {
                t.unreadable(report, &item.key, e);
                return;
            }
        }
    } else {
        false
    };
    if (!cfg.auto_candidate && !extra)
        || decision.go
        || (c.pass() >= u64::from(cfg.max_rc_passes) && !extra)
    {
        return;
    }
    let moved = match t.github.compare(&t.repo, &c.sha, branch) {
        // A list GitHub cut holds more than bookkeeping (rule X4PV).
        Ok(cmp) => cmp.files_cut || cmp.files.iter().any(|f| !release::bookkeeping(cfg, c, f)),
        Err(e) => {
            t.unreadable(
                report,
                &item.key,
                format!("{branch} could not be compared with {}: {e}", c.tag),
            );
            return;
        }
    };
    if !moved {
        return;
    }
    let head = match branch_head(t, branch) {
        Ok(h) => h,
        Err(e) => {
            t.unreadable(report, &item.key, e);
            return;
        }
    };
    let marker = marker(branch, &head);
    match tracker_said(t, &item.key, &marker) {
        Ok(false) => {}
        Ok(true) => return,
        Err(e) => {
            t.unreadable(report, &item.key, format!("comments: {e}"));
            return;
        }
    }
    // A release tag already there: the GO is under way (or a person's),
    // never a new candidate.
    let release_tag = Shape::of(&t.config.product.name, cfg).release_tag(c.version);
    match release::release_tag_commit(t, &release_tag) {
        Ok(None) => {}
        Ok(Some(_)) => return,
        Err(e) => {
            t.unreadable(report, &item.key, format!("the tag {release_tag}: {e}"));
            return;
        }
    }
    let pending = match open_fixes(t, item, label, branch, merged_pulls) {
        Ok(p) => p,
        Err(e) => {
            t.unreadable(report, &item.key, e);
            return;
        }
    };
    if !t.in_time() {
        return;
    }
    if !pending.is_empty() {
        hold(t, log, report, item, c, branch, &head, &pending);
        return;
    }
    let extra_marker = texts::marker("candidate-allowed", &[("after", &c.tag)]);
    if extra {
        match tracker_said(t, &item.key, &extra_marker) {
            Ok(false) => {}
            Ok(true) => return,
            Err(e) => {
                t.unreadable(report, &item.key, e);
                return;
            }
        }
    }
    // A person's cut since this pass read the candidates (ASDLC-32FE): the
    // next tick takes their candidate over, never a second one on the head.
    match newer_candidate(t, c) {
        Ok(None) => {}
        Ok(Some(_)) => return,
        Err(e) => {
            t.unreadable(report, &item.key, format!("the candidate tags: {e}"));
            return;
        }
    }
    let workflow = &cfg.cut_workflow;
    let dispatched = t.act(
        log,
        report,
        &item.key,
        &format!("dispatch {workflow} (candidate)"),
        json!({"ref": branch, "head": head, "after": c.tag}),
        || {
            t.github
                .dispatch_workflow(
                    &t.repo,
                    workflow,
                    branch,
                    &[("action".to_string(), "candidate".to_string())],
                )
                .map_err(|e| e.to_string())
        },
    );
    if dispatched.is_none() {
        return;
    }
    let mut body = comment(branch, &head, &c.tag, workflow, &marker);
    if extra {
        body.push_str(&format!("\n\n{extra_marker}"));
    }
    let body = for_tracker(t, &body);
    t.act(
        log,
        report,
        &item.key,
        "comment next candidate cut",
        json!({"ref": branch, "head": head}),
        || {
            t.tracker
                .comment(&item.key, &body)
                .map(|_| ())
                .map_err(|e| e.to_string())
        },
    );
}

/// A fix ticket of the release that holds the next cut, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub key: String,
    pub why: &'static str,
}

/// The release's fix tickets whose fix is not merged yet: its gate-fix
/// tickets and the release item's open blockers ([`release::open_blockers`],
/// the very list the GO's HOLD reads, ASDLC-5YDU) still before To Deploy,
/// unless their fix is merged into the release branch already (a PR merged
/// into `branch` is linked to the ticket, no open PR into `branch` is, a
/// draft included, and the state rules would put it To Deploy: every box of
/// its contract outside `## Post deploy` checked, `ticket_state::decide`).
///
/// A gate-fix ticket that no PR into `branch` names, open or merged, holds
/// nothing (ASDLC-32FE): its gate failed for a cause no code change fixes
/// (the runner's timeout, a cancelled job), and only the next candidate's
/// green gate closes it, so waiting on it would wait forever. A blocking
/// finding's ticket, or any blocker of the release item but the bridge's
/// note task, always holds until its fix is merged. A state outside
/// the status table counts as open unless the tracker resolved it, and a
/// link that cannot be read is an error, never "not linked" (fail-closed).
///
/// A gate-fix ticket's identity needs the bridge's own identity comment on
/// it, never the description's marker alone (ASDLC-JSPA, like
/// [`release_note::bridge_markers`]): a child whose description carries the
/// marker but whose comments do not, written by any other tracker writer,
/// is read as what it is, a blocking finding or an ordinary ticket, never a
/// gate-fix stand-in that would exempt it from holding the cut.
pub fn open_fixes(
    t: &Tick,
    item: &Item,
    label: &str,
    branch: &str,
    merged_pulls: &[PullRequest],
) -> Result<Vec<Pending>, String> {
    let children = release::release_children(t, item).map_err(|e| format!("children: {e}"))?;
    let mut before: Vec<(Item, bool)> = Vec::new();
    for ch in children {
        let gate_fix = match texts::gate_fix_candidate(&ch.description) {
            Some(cand) => identity::said(t, &ch.key, &texts::gate_fix_marker(&cand))?,
            None => false,
        };
        if gate_fix && !ch.archived && before_to_deploy(&ch) {
            before.push((ch, true));
        }
    }
    // The release item's open blockers, as the GO's HOLD reads them
    // (ASDLC-5YDU): one source, so a blocker the HOLD calls open is never
    // taken for merged here. The bridge's note task is no fix: its note is
    // written on the release branch after the cut, as bookkeeping.
    let blockers =
        release::open_blockers(t, item, label).map_err(|(object, e)| format!("{object}: {e}"))?;
    for b in blockers {
        let i = b.item;
        if !before_to_deploy(&i) || before.iter().any(|(x, _)| x.key == i.key) {
            continue;
        }
        if b.linked && !release_note::bridge_markers(t, &i, &item.key)?.is_empty() {
            continue;
        }
        before.push((i, false));
    }
    if before.is_empty() {
        return Ok(Vec::new());
    }
    let on_branch: Vec<&PullRequest> = merged_pulls
        .iter()
        .filter(|p| p.base_ref == branch)
        .collect();
    let merged = tickets_of(t, &on_branch)?;
    let linked = |keys: &[String], i: &Item| keys.iter().any(|k| k.eq_ignore_ascii_case(&i.key));
    let complete = |i: &Item| {
        let facts = Facts {
            open: &[],
            open_known: true,
            description: &i.description,
            merged: true,
        };
        matches!(ticket_state::decide(&facts), Some((Status::ToDeploy, _)))
    };
    // The open PRs into the branch matter only for a ticket that may be
    // merged already or for a gate fix that no merged PR names.
    let needs_open = before.iter().any(|(i, gate_fix)| {
        (linked(&merged, i) && complete(i)) || (*gate_fix && !linked(&merged, i))
    });
    let in_flight = if needs_open {
        let open = t
            .github
            .open_pulls(&t.repo, Some(branch))
            .map_err(|e| format!("the open PRs of {branch}: {e}"))?;
        let open: Vec<&PullRequest> = open.iter().filter(|p| p.base_ref == branch).collect();
        tickets_of(t, &open)?
    } else {
        Vec::new()
    };
    let mut pending = Vec::new();
    for (i, gate_fix) in before {
        let is_merged = linked(&merged, &i);
        let is_open = linked(&in_flight, &i);
        let why = if is_open {
            "a PR of it into the release branch is still open"
        } else if is_merged && complete(&i) {
            continue;
        } else if is_merged {
            "its PR is merged but a box of its contract is still open"
        } else if gate_fix {
            continue;
        } else {
            "no PR of it is merged into the release branch"
        };
        pending.push(Pending { key: i.key, why });
    }
    Ok(pending)
}

/// The tickets `prs` are linked to (`link::ticket_item`), each PR resolved
/// once: a PR no ticket names, or several do, names none.
fn tickets_of(t: &Tick, prs: &[&PullRequest]) -> Result<Vec<String>, String> {
    let mut keys = Vec::new();
    for pr in prs {
        match link::ticket_item(pr, t.tracker, &t.config.tracker) {
            Ok(Linked::One(ticket)) => keys.push(ticket.key),
            Ok(Linked::None | Linked::Several(_)) => {}
            Err(e) => return Err(format!("the ticket of PR #{}: {e}", pr.number)),
        }
    }
    Ok(keys)
}

/// Whether a ticket's fix is not merged yet: Triage to In Review, or an
/// open state the status table does not place.
fn before_to_deploy(i: &Item) -> bool {
    match i.state.status {
        Some(s) => matches!(
            s,
            Status::Triage
                | Status::Backlog
                | Status::Ready
                | Status::InProgress
                | Status::InReview
        ),
        None => !i.state.is_resolved(),
    }
}

/// The candidate tag newer than `c`, read again right before a dispatch: a
/// cut a person (or another runner) made while this pass ran. `None` when
/// `c` is still the newest candidate of the product.
pub fn newer_candidate(t: &Tick, c: &Candidate) -> Result<Option<String>, String> {
    let shape = Shape::of(&t.config.product.name, release::section(t));
    let tags = t
        .github
        .tags(&t.repo, shape.candidate_tag_prefix())
        .map_err(|e| e.to_string())?;
    Ok(shape
        .newest_candidate(tags.iter().map(|r| r.name.as_str()))
        .map(|(tag, _, _)| tag)
        .filter(|tag| *tag != c.tag))
}

/// Says once per branch head why the next candidate is not cut yet
/// (ASDLC-32FE): which fix tickets of the release it waits on, so that a
/// held cut is never silent. A failed comment is retried at the next tick.
#[allow(clippy::too_many_arguments)]
fn hold(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    item: &Item,
    c: &Candidate,
    branch: &str,
    head: &str,
    pending: &[Pending],
) {
    let marker = hold_marker(branch, head);
    match tracker_said(t, &item.key, &marker) {
        Ok(false) => {}
        Ok(true) => return,
        Err(e) => {
            t.unreadable(report, &item.key, format!("comments: {e}"));
            return;
        }
    }
    let body = for_tracker(t, &hold_comment(branch, head, &c.tag, pending, &marker));
    t.act(
        log,
        report,
        &item.key,
        "comment next candidate held",
        json!({"ref": branch, "head": head, "waits_on": pending.iter().map(|p| p.key.as_str()).collect::<Vec<_>>()}),
        || {
            t.tracker
                .comment(&item.key, &body)
                .map(|_| ())
                .map_err(|e| e.to_string())
        },
    );
}

/// The marker of the hold the bridge said for `branch` at `head`.
pub fn hold_marker(branch: &str, head: &str) -> String {
    texts::marker("candidate-held", &[("branch", branch), ("head", head)])
}

/// The release item's record of a held cut.
fn hold_comment(
    branch: &str,
    head: &str,
    after: &str,
    pending: &[Pending],
    marker: &str,
) -> String {
    let lines: String = pending
        .iter()
        .map(|p| format!("- {}: {}\n", p.key, p.why))
        .collect();
    format!(
        "### Next candidate held\n\n`{branch}` moved past `{after}` (now at `{head}`), but a fix of the release is not merged yet: \
         the bridge cuts the next candidate once these are.\n\n{lines}\n{marker}"
    )
}

/// The commit the release branch names now.
fn branch_head(t: &Tick, branch: &str) -> Result<String, String> {
    let prefix = &release::section(t).branch_prefix;
    t.github
        .branches(&t.repo, prefix)
        .map_err(|e| format!("the branches {prefix}*: {e}"))?
        .into_iter()
        .find(|b| b.name == branch)
        .map(|b| b.sha)
        .ok_or_else(|| format!("the branch {branch} is not listed"))
}

/// The release item's record of the dispatch.
fn comment(branch: &str, head: &str, after: &str, workflow: &str, marker: &str) -> String {
    format!(
        "### Next candidate cut\n\n`{branch}` moved past `{after}` (now at `{head}`) and every fix of the release is merged: \
         the bridge dispatched `{workflow}` (`candidate`) on `{branch}`, once for this head. \
         The next candidate is taken over at the next tick once its tag is there.\n\n{marker}"
    )
}
