//! A ready, green PR that its review left waiting with nobody served
//! (ASDLC-7YSN): an unresolved review thread, or a coordinator's request
//! for changes from an older head, holds its merge, and no open item hands
//! that work to anyone.
//!
//! The bridge serves the PR's latest consolidation item again, once per head
//! (`merge::serve_consolidation`). When it cannot (the PR has no
//! consolidation item, it was canceled, or it was already served again at
//! this head and closed with the PR still held), it says so here instead of
//! waiting in silence: on a tracker with decision requests
//! ([`Tracker::holds_decisions`]) it raises one on the ticket, once per PR and
//! per head (its marker carries both), and withdraws its open request of an
//! older head; on a tracker without them, it says it once per head in a
//! comment on the ticket. It says it once per head on the PR as well. Once
//! the PR is a merge candidate, its open requests are withdrawn.
//!
//! [`Tracker::holds_decisions`]: crate::tracker::Tracker::holds_decisions

use serde_json::json;

use crate::action_log::ActionLog;
use crate::github::PullRequest;
use crate::method::texts;
use crate::tracker::Decision;

use super::merge::{for_tracker, say_once, say_once_on_item};
use super::{Report, Tick};

/// The marker kind of the bridge's word on a PR its review left unserved.
pub const KIND: &str = "review-stranded";

/// The marker of this PR at this head.
pub fn marker(pr: u64, head: &str) -> String {
    texts::marker(
        KIND,
        &[("pr", &pr.to_string()), ("head", texts::short(head))],
    )
}

/// Whether a request is the bridge's word on this PR, whatever its head.
fn of_pr(question: &str, pr: u64) -> bool {
    question.contains(&format!("spl-asdlc:{KIND} pr={pr} "))
}

/// What the bridge says: the PR, what holds it, why nobody is served, and
/// what unblocks it.
pub fn text(pr: &PullRequest, held: &str, why: &str) -> String {
    format!(
        "PR #{} ({}) is ready and green at `{}`, but {held}, and nobody is served to handle it: {why}. \
         Until someone does, the bridge cannot merge it. Recommended: reopen the PR's consolidation \
         item (or assign the work to a reviewer) to re-check the open threads at this head, then \
         resolve them and approve, or request changes. This is withdrawn once the PR can merge.",
        pr.number,
        pr.url,
        texts::short(&pr.head_sha),
    )
}

/// The bridge's requests of this PR on the ticket; `None` when unreadable
/// (reported).
fn ours(t: &Tick, report: &mut Report, pr: &PullRequest, ticket: &str) -> Option<Vec<Decision>> {
    match t.tracker.decisions(ticket) {
        Ok(all) => Some(
            all.into_iter()
                .filter(|d| d.by_bridge && of_pr(&d.question, pr.number))
                .collect(),
        ),
        Err(e) => {
            t.unreadable(
                report,
                &format!("pr#{}", pr.number),
                format!("the decision requests of {ticket}: {e}"),
            );
            None
        }
    }
}

/// Withdraw every open request of this PR on the ticket that does not
/// carry `keep` (all of them without it).
fn withdraw(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: &PullRequest,
    ticket: &str,
    requests: &[Decision],
    keep: Option<&str>,
) {
    for d in requests
        .iter()
        .filter(|d| d.is_open() && keep.is_none_or(|m| !texts::has_marker(&d.question, m)))
    {
        t.act(
            log,
            report,
            ticket,
            "withdraw review-stranded decision",
            json!({"pr": pr.number, "request": d.id}),
            || {
                t.tracker
                    .withdraw_decision(ticket, &d.id)
                    .map_err(|e| e.to_string())
            },
        );
    }
}

/// Say that nobody is served for the PR at its head: on the PR, and on the
/// ticket (a decision request where the tracker has them, a comment
/// elsewhere), once per head; the report says why the PR waits.
pub fn signal(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: &PullRequest,
    ticket: &str,
    held: &str,
    why: &str,
) {
    let head = texts::short(&pr.head_sha);
    let number = pr.number.to_string();
    let fields = [("pr", number.as_str()), ("head", head)];
    let body = text(pr, held, why);
    t.wait(
        report,
        pr,
        format!("{held}, and nobody is served to handle it: {why}"),
    );
    say_once(t, log, report, pr, KIND, &fields, &body);
    if !t.tracker.holds_decisions() {
        say_once_on_item(t, log, report, ticket, KIND, &fields, &body);
        return;
    }
    let current = marker(pr.number, &pr.head_sha);
    let Some(requests) = ours(t, report, pr, ticket) else {
        return;
    };
    withdraw(t, log, report, pr, ticket, &requests, Some(&current));
    // A request of this head that still stands, answered or not, is never
    // raised again: the owner hears of it once per head.
    if requests
        .iter()
        .any(|d| !d.withdrawn && texts::has_marker(&d.question, &current))
    {
        return;
    }
    let q = for_tracker(t, &format!("{body}\n\n{current}"));
    let raised = t.act(
        log,
        report,
        ticket,
        "request review-stranded decision",
        json!({"pr": pr.number, "head": pr.head_sha}),
        || {
            t.tracker
                .request_decision(ticket, &q)
                .map_err(|e| e.to_string())
        },
    );
    if raised.is_none() {
        // The request failed: the ticket still hears of it.
        say_once_on_item(t, log, report, ticket, KIND, &fields, &body);
    }
}

/// The PR can merge: the bridge's open requests of the PR are withdrawn.
pub fn clear(t: &Tick, log: &mut ActionLog, report: &mut Report, pr: &PullRequest, ticket: &str) {
    if !t.tracker.holds_decisions() {
        return;
    }
    if let Some(requests) = ours(t, report, pr, ticket) {
        withdraw(t, log, report, pr, ticket, &requests, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marker_names_the_pr_and_the_head_and_reads_back() {
        let m = marker(7, "0123456789abcdef");
        assert!(
            m.contains("spl-asdlc:review-stranded pr=7 head=0123456789ab "),
            "{m}"
        );
        assert!(of_pr(&m, 7));
        assert!(!of_pr(&m, 70));
        assert!(of_pr(&texts::visible_markers(&m), 7));
    }
}
