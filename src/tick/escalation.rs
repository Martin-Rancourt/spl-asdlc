//! The general net (ASDLC-W4GR): a ticket the bridge cannot move on is never
//! left waiting in silence.
//!
//! The merge pass says, at every tick, why it holds each PR
//! ([`Report::waiting`]), and the action log keeps since when it has said the
//! same of the same head ([`ActionLog::waiting_since`]). A PR held so for
//! `escalation.after_hours` or more, whose one ticket has no open decision
//! request and no open item of the bridge served for it (an angle review, a
//! consolidation), is a stall no rule of the method handles. The bridge then
//! hands that same ticket to `escalation.assignee`: it assigns it, moves it to
//! a status in which it is served (Ready, or In Progress when it was there),
//! and comments once, per PR and per head, what it saw, why it cannot act,
//! who had the ticket, and what it asks. It creates no item. Without
//! `escalation.assignee`, the comment alone says the ticket waits, and the
//! ticket keeps its assignee (`doctor` warns of the missing setting).
//!
//! Nothing here holds a merge, a release or a patch: the net only assigns,
//! moves the ticket to a served status, and comments. While the escalation
//! owner has the ticket, the merge pass does not take it back to In Review
//! ([`held_by_owner`]); once it is given back to anyone else, or the PR
//! moves to a new head, the normal flow takes it up again.
//!
//! [`ActionLog::waiting_since`]: crate::action_log::ActionLog::waiting_since

use serde_json::json;

use crate::action_log::ActionLog;
use crate::github::PullRequest;
use crate::method::texts;
use crate::method::vocabulary::Status;
use crate::tracker::{Item, User};

use super::merge::{OpenPrs, for_tracker, tracker_said};
use super::{Report, Tick, Waiting};

/// The marker kind of the bridge's escalation comment on a ticket.
pub const KIND: &str = "escalation";

/// The marker of an escalation for this PR at this head.
pub fn marker(pr: u64, head: &str) -> String {
    texts::marker(
        KIND,
        &[("pr", &pr.to_string()), ("head", texts::short(head))],
    )
}

/// The participant `escalation.assignee` names, when the tracker knows it.
fn owner(t: &Tick) -> Option<User> {
    let name = t.config.escalation.assignee.as_ref()?;
    t.tracker.user(name).ok()
}

/// Every held PR past the threshold, escalated once per head.
pub fn pass(t: &Tick, log: &mut ActionLog, report: &mut Report, open: &OpenPrs) {
    let threshold = i64::from(t.config.escalation.after_hours) * 3600;
    let waiting = report.waiting.clone();
    for w in &waiting {
        if !t.in_time() {
            report.out_of_time = true;
            return;
        }
        // A draft, or a PR no ticket or several tickets claim, has no one
        // ticket to hand over (other rules speak for those).
        let Some(ticket) = open.ticket_of(w.pr) else {
            continue;
        };
        let Some(since) = log.waiting_since(&t.repo, &w.object(), &w.head, &w.reason) else {
            continue;
        };
        if (t.now.0 - since.0).whole_seconds() < threshold {
            continue;
        }
        escalate(t, log, report, ticket, w, &since.to_string());
    }
}

/// The stall of one held PR, said and handed over once per head.
fn escalate(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    key: &str,
    w: &Waiting,
    since: &str,
) {
    let object = format!("{} {key}", w.object());
    let item = match t.tracker.get(key) {
        Ok(i) => i,
        Err(e) => return t.unreadable(report, &object, format!("the ticket: {e}")),
    };
    if item.archived || item.state.is_resolved() {
        return;
    }
    let marker = marker(w.pr, &w.head);
    match tracker_said(t, key, &marker) {
        Ok(true) => return,
        Ok(false) => {}
        Err(e) => return t.unreadable(report, &object, format!("the ticket's comments: {e}")),
    }
    // A decision request already covers the item: someone was asked.
    if t.tracker.holds_decisions() {
        match t.tracker.decisions(key) {
            Ok(d) if d.iter().any(|d| d.is_open()) => return,
            Ok(_) => {}
            Err(e) => {
                return t.unreadable(report, &object, format!("the ticket's decisions: {e}"));
            }
        }
    }
    // An open item of the bridge (an angle review, a consolidation) is
    // someone served for the PR: that is a wait, not a stall.
    match t.tracker.children(key) {
        Ok(children) => {
            if children.iter().any(|c| {
                !c.state.is_resolved()
                    && texts::bridge_item(&c.description, c.parent.as_deref()).is_some()
            }) {
                return;
            }
        }
        Err(e) => return t.unreadable(report, &object, format!("the ticket's children: {e}")),
    }
    let owner = owner(t);
    let previous = item.assignee.as_ref();
    if let Some(owner) = &owner {
        if !hand_over(t, log, report, &object, &item, owner) {
            return;
        }
    }
    let body = for_tracker(
        t,
        &format!(
            "{}\n\n{marker}",
            text(t, w, since, previous, owner.as_ref())
        ),
    );
    t.act(
        log,
        report,
        key,
        &format!("comment {KIND}"),
        json!({"pr": w.pr, "head": w.head, "reason": w.reason, "since": since}),
        || {
            t.tracker
                .comment(key, &body)
                .map(|_| ())
                .map_err(|e| e.to_string())
        },
    );
}

/// Assign the ticket to the escalation owner, in a status in which it is
/// served: In Progress stays In Progress, any other open status becomes
/// Ready. False when the write failed (reported, retried at the next tick).
fn hand_over(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    object: &str,
    item: &Item,
    owner: &User,
) -> bool {
    let status = item.state.status;
    let assigned = item.assignee.as_ref().is_some_and(|a| a.id == owner.id);
    if status == Some(Status::InProgress) {
        if assigned {
            return true;
        }
        return t
            .act(
                log,
                report,
                object,
                "assign escalation",
                json!({"assignee": owner.name}),
                || {
                    t.tracker
                        .assign(&item.key, Some(owner))
                        .map_err(|e| e.to_string())
                },
            )
            .is_some();
    }
    if status == Some(Status::Ready) && assigned {
        return true;
    }
    t.act(
        log,
        report,
        object,
        "status Ready escalation",
        json!({"assignee": owner.name, "from": status.map(|s| s.to_string())}),
        || {
            t.tracker
                .set_status(&item.key, Status::Ready, Some(Some(owner)))
                .map_err(|e| e.to_string())
        },
    )
    .is_some()
}

/// What the bridge says on the ticket: what it saw, what it tried, why it
/// cannot act, who had the ticket, and the two things it asks.
pub fn text(
    t: &Tick,
    w: &Waiting,
    since: &str,
    previous: Option<&User>,
    owner: Option<&User>,
) -> String {
    let pr = format!("PR #{} (https://github.com/{}/pull/{})", w.pr, t.repo, w.pr);
    let previous = previous.map_or("nobody".to_string(), |u| u.name.clone());
    let saw = format!(
        "The bridge has held {pr} at `{}` since {since}, for the same reason: {}.",
        texts::short(&w.head),
        texts::inert(&w.reason)
    );
    let tried = "It re-read the PR and its ticket at every tick since, and found no move it can make: no open decision request, no open review item, and no rule of the method for this case. It cannot merge the PR nor send it anywhere until someone acts.";
    match owner {
        Some(o) => format!(
            "{saw} {tried}\n\nThis ticket is handed to {} (`escalation.assignee`), who had it before: {previous}.\n\n\
             {}, please:\n\
             1. Unblock this ticket, then give it back to the right assignee.\n\
             2. Say, in a comment here, whether a rule, a setting or a norm of the method is missing, so that this case does not come back.",
            o.name, o.name
        ),
        None => format!(
            "{saw} {tried}\n\nNobody receives such cases: `escalation.assignee` is not set (or names a participant the tracker does not know), so this ticket keeps its assignee: {previous}.\n\n\
             Whoever reads this, please:\n\
             1. Unblock this ticket, then give it back to the right assignee.\n\
             2. Say, in a comment here, whether a rule, a setting or a norm of the method is missing, so that this case does not come back."
        ),
    }
}

/// Whether the escalation owner holds this ticket for this PR at its head:
/// the merge pass then leaves the ticket in the status the escalation gave
/// it, rather than taking it back to In Review. False when anything cannot
/// be read: the normal flow goes on.
pub fn held_by_owner(t: &Tick, ticket: &Item, pr: &PullRequest) -> bool {
    let Some(assignee) = &ticket.assignee else {
        return false;
    };
    let Some(owner) = owner(t) else {
        return false;
    };
    assignee.id == owner.id
        && tracker_said(t, &ticket.key, &marker(pr.number, &pr.head_sha)).unwrap_or(false)
}
