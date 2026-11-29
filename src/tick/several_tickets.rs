//! A PR that several tickets claim (`docs/reference/01-ticket-contract.md`
//! §7, ASDLC-D8CG): the bridge decides nothing on it, and says so on each
//! ticket, not only on the PR.
//!
//! The PR waits before its ticket moves In Review, so its ticket stays In
//! Progress with a ready PR: without a word on the ticket, the tracker
//! serves it to its implementer again at every heartbeat. On a tracker with
//! decision requests ([`Tracker::holds_decisions`]) the bridge raises one on
//! each linked ticket, once per PR and per set of linked tickets (its marker
//! carries both): an open request keeps the ticket out of every agent's
//! next work until a person answers it or the bridge withdraws it. The
//! bridge withdraws its open request of a PR once the set changes (a new
//! request then names the new set) or once a single ticket remains, on that
//! ticket and on every ticket the request named. It never picks the right
//! ticket nor removes a link: a person does. On a tracker without decision
//! requests, it says it once in a comment on each linked ticket.
//!
//! [`Tracker::holds_decisions`]: crate::tracker::Tracker::holds_decisions

use std::collections::{BTreeMap, BTreeSet};

use serde_json::json;

use crate::action_log::ActionLog;
use crate::github::PullRequest;
use crate::method::texts;
use crate::tracker::Decision;

use super::merge::{for_tracker, say_once_on_item};
use super::{Report, Tick};

/// The marker kind of the bridge's word on the tickets of a PR several
/// tickets claim.
pub const KIND: &str = "several-tickets";

/// The tickets in the order the marker names them: sorted, each once.
fn set(keys: &[String]) -> Vec<String> {
    let set: BTreeSet<&String> = keys.iter().collect();
    set.into_iter().cloned().collect()
}

/// The marker of this PR and this set of tickets.
pub fn marker(pr: u64, keys: &[String]) -> String {
    texts::marker(
        KIND,
        &[("pr", &pr.to_string()), ("tickets", &set(keys).join(","))],
    )
}

/// The head of the marker of this PR, whatever set of tickets it names.
fn head(pr: u64) -> String {
    format!("spl-asdlc:{KIND} pr={pr} tickets=")
}

/// The tickets a request of this PR names in its marker.
fn named(question: &str, pr: u64) -> Vec<String> {
    let head = head(pr);
    question
        .match_indices(&head)
        .flat_map(|(i, _)| {
            question[i + head.len()..]
                .split(|c: char| c.is_whitespace() || c == '`')
                .next()
                .unwrap_or("")
                .split(',')
                .filter(|k| !k.is_empty())
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// What the bridge says on each ticket: the PR, the tickets and what to do.
pub fn text(pr: &PullRequest, keys: &[String]) -> String {
    format!(
        "PR #{} ({}) is held: several tickets are linked to it ({}), and a PR implements exactly one \
         ticket (`docs/reference/01-ticket-contract.md` §7). The bridge does not review or merge it, \
         nor move these tickets, until one link remains. Remove the link of every ticket the PR does \
         not implement (the tracker's PR link, an id in the branch or at the end of the title, an item \
         URL in the description). Once one ticket remains, the PR goes on at the next tick and this is \
         withdrawn.",
        pr.number,
        pr.url,
        set(keys).join(", ")
    )
}

/// Read the bridge's requests of this PR on each ticket from `start` on,
/// following the tickets each request names, and withdraw every open one
/// that does not carry `keep` (all of them without it). Returns the
/// requests read, per ticket; a ticket whose requests could not be read is
/// reported and left out.
fn sweep(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: u64,
    start: &[String],
    keep: Option<&str>,
) -> BTreeMap<String, Vec<Decision>> {
    let mut read = BTreeMap::new();
    let mut seen: BTreeSet<String> = start.iter().cloned().collect();
    let mut todo: Vec<String> = start.to_vec();
    let of_pr = head(pr);
    while let Some(key) = todo.pop() {
        let ours: Vec<Decision> = match t.tracker.decisions(&key) {
            Ok(all) => all
                .into_iter()
                .filter(|d| d.by_bridge && d.question.contains(&of_pr))
                .collect(),
            Err(e) => {
                t.unreadable(
                    report,
                    &format!("pr#{pr}"),
                    format!("the decision requests of {key}: {e}"),
                );
                continue;
            }
        };
        for d in ours
            .iter()
            .filter(|d| d.is_open() && keep.is_none_or(|m| !texts::has_marker(&d.question, m)))
        {
            t.act(
                log,
                report,
                &key,
                "withdraw several-tickets decision",
                json!({"pr": pr, "request": d.id}),
                || {
                    t.tracker
                        .withdraw_decision(&key, &d.id)
                        .map_err(|e| e.to_string())
                },
            );
            for other in named(&d.question, pr) {
                if seen.insert(other.clone()) {
                    todo.push(other);
                }
            }
        }
        read.insert(key, ours);
    }
    read
}

/// Hold the PR on each of the tickets that claim it: a decision request on
/// each where the tracker has them, a comment elsewhere, once per PR and
/// per set of tickets.
pub fn hold(t: &Tick, log: &mut ActionLog, report: &mut Report, pr: &PullRequest, keys: &[String]) {
    let keys = set(keys);
    let current = marker(pr.number, &keys);
    let tickets = keys.join(",");
    let number = pr.number.to_string();
    let fields = [("pr", number.as_str()), ("tickets", tickets.as_str())];
    if !t.tracker.holds_decisions() {
        for key in &keys {
            say_once_on_item(t, log, report, key, KIND, &fields, &text(pr, &keys));
        }
        return;
    }
    let read = sweep(t, log, report, pr.number, &keys, Some(&current));
    for key in &keys {
        // A request of this set that still stands, answered or not, is
        // never raised again: the owner hears of it once.
        let Some(ours) = read.get(key) else { continue };
        if ours
            .iter()
            .any(|d| !d.withdrawn && texts::has_marker(&d.question, &current))
        {
            continue;
        }
        let q = for_tracker(t, &format!("{}\n\n{current}", text(pr, &keys)));
        let raised = t.act(
            log,
            report,
            key,
            "request several-tickets decision",
            json!({"pr": pr.number, "tickets": keys}),
            || {
                t.tracker
                    .request_decision(key, &q)
                    .map_err(|e| e.to_string())
            },
        );
        if raised.is_none() {
            // The request failed: the ticket still hears of it.
            say_once_on_item(t, log, report, key, KIND, &fields, &text(pr, &keys));
        }
    }
}

/// The PR now resolves to one ticket: the bridge's open requests of the PR
/// are withdrawn, on that ticket and on every ticket they named.
pub fn release(t: &Tick, log: &mut ActionLog, report: &mut Report, pr: u64, key: &str) {
    if t.tracker.holds_decisions() {
        sweep(t, log, report, pr, &[key.to_string()], None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marker_names_the_pr_and_the_sorted_set_and_reads_back() {
        let keys = vec!["ABC-2".to_string(), "ABC-1".into(), "ABC-2".into()];
        let m = marker(7, &keys);
        assert!(
            m.contains("spl-asdlc:several-tickets pr=7 tickets=ABC-1,ABC-2 "),
            "{m}"
        );
        let q = format!("Some text.\n\n{m}");
        assert_eq!(named(&q, 7), vec!["ABC-1", "ABC-2"]);
        assert!(named(&q, 8).is_empty());
        let visible = texts::visible_markers(&q);
        assert_eq!(named(&visible, 7), vec!["ABC-1", "ABC-2"]);
    }
}
