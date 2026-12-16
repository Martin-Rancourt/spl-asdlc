//! The next candidate cut by the bridge (`release.auto_candidate = true`,
//! `docs/reference/05-release-cycle.md` §7, rule C8WN): once the release
//! branch moved past the latest candidate with more than bookkeeping and
//! every fix of the release is merged, the bridge dispatches the cut
//! workflow (`candidate`) on the release branch, once per branch head.
//!
//! Every fix of the release is merged when no gate-fix ticket of the
//! release (a child of the release item carrying the gate-fix marker) and
//! no blocking finding's ticket of the release (the release label and the
//! blocker marker naming the release item) is still before To Deploy. A
//! ticket still before To Deploy whose fix is merged into the release
//! branch counts as merged on the same tick, before the PR pass moves its
//! status ([`merged_on_branch`]). The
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
use crate::method::release::findings;
use crate::method::release::go::GoDecision;
use crate::method::release::shape::Shape;
use crate::method::texts;
use crate::method::ticket_state::{self, Facts};
use crate::method::vocabulary::Status;
use crate::tracker::Item;

use super::link::{self, Linked};
use super::merge::{for_tracker, tracker_said};
use super::release::{self, Candidate};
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
    if !pending.is_empty() || !t.in_time() {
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

/// The release's fix tickets whose fix is not merged yet: its gate-fix
/// tickets and its blocking findings' tickets still before To Deploy,
/// unless their fix is merged into the release branch already
/// ([`merged_on_branch`]). A state outside the status table counts as
/// open unless the tracker resolved it (fail-closed).
pub fn open_fixes(
    t: &Tick,
    item: &Item,
    label: &str,
    branch: &str,
    merged_pulls: &[PullRequest],
) -> Result<Vec<String>, String> {
    let children = release::release_children(t, item).map_err(|e| format!("children: {e}"))?;
    let gate_fixes = children
        .into_iter()
        .filter(|ch| texts::gate_fix_candidate(&ch.description).is_some());
    let findings = t
        .tracker
        .list_by_label(label)
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|i| {
            findings::parse_blocker_marker(&i.description).as_deref() == Some(item.key.as_str())
        });
    let mut before: Vec<Item> = Vec::new();
    for i in gate_fixes.chain(findings) {
        if !i.archived && before_to_deploy(&i) && !before.iter().any(|b| b.key == i.key) {
            before.push(i);
        }
    }
    if before.is_empty() {
        return Ok(Vec::new());
    }
    let merged = merged_on_branch(t, branch, merged_pulls, &before)?;
    Ok(before
        .into_iter()
        .filter(|i| !merged.contains(&i.key))
        .map(|i| i.key)
        .collect())
}

/// The tickets of `pending` (each still before To Deploy) whose fix is
/// merged into the release branch, though the PR pass, which runs after the
/// release pass, has not moved their status yet: a PR merged into `branch`
/// is linked to the ticket, no open PR into `branch` is (a draft included),
/// and the state rules would put it To Deploy (every box of its contract
/// outside `## Post deploy` checked, `ticket_state::decide`). A ticket
/// whose fix PR is still open, or with no merged PR, stays pending. A link
/// that cannot be read is an error, never "not linked" (fail-closed).
fn merged_on_branch(
    t: &Tick,
    branch: &str,
    merged_pulls: &[PullRequest],
    pending: &[Item],
) -> Result<Vec<String>, String> {
    let on_branch: Vec<&PullRequest> = merged_pulls
        .iter()
        .filter(|p| p.base_ref == branch)
        .collect();
    if on_branch.is_empty() {
        return Ok(Vec::new());
    }
    let merged = tickets_of(t, &on_branch)?;
    let complete: Vec<&Item> = pending
        .iter()
        .filter(|i| merged.iter().any(|k| k.eq_ignore_ascii_case(&i.key)))
        .filter(|i| {
            let facts = Facts {
                open: &[],
                open_known: true,
                description: &i.description,
                merged: true,
            };
            matches!(ticket_state::decide(&facts), Some((Status::ToDeploy, _)))
        })
        .collect();
    if complete.is_empty() {
        return Ok(Vec::new());
    }
    let open = t
        .github
        .open_pulls(&t.repo, Some(branch))
        .map_err(|e| format!("the open PRs of {branch}: {e}"))?;
    let open: Vec<&PullRequest> = open.iter().filter(|p| p.base_ref == branch).collect();
    let in_flight = tickets_of(t, &open)?;
    Ok(complete
        .into_iter()
        .filter(|i| !in_flight.iter().any(|k| k.eq_ignore_ascii_case(&i.key)))
        .map(|i| i.key.clone())
        .collect())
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
