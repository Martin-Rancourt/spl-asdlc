//! The PR-review pass (`docs/reference/04-pr-review.md`, spec 07 step 3): per
//! open PR, in order, stopping at the first thing that holds it: exclusions
//! (a draft PR is out of the flow), the linked ticket, the review
//! reconciliation, the PR opened (its ticket In Review), CI, the ticket's
//! contract, the
//! business-rule guard, the branch, then the review round, changes
//! requested, and the merge, every green candidate before handling failures.
//!
//! A ticket may have several PRs (spec 04 §10): the pass reads the ticket of
//! every open PR first, each PR has its own review round, and the state of
//! the ticket follows the state rules of `method::ticket_state` whenever one
//! of its PRs resolves.
//!
//! Idempotence reads the observable state first (statuses, children, the
//! PR); a hidden marker is used only for what nobody can observe, a message
//! said once, and it is read only in comments the bridge itself wrote.

use std::collections::BTreeMap;

use serde_json::json;

use crate::action_log::ActionLog;
use crate::github::{PrState, PullRequest, RequiredChecks, same_login};
use crate::method::business_rules;
use crate::method::checks::{self, CheckState};
use crate::method::contract;
use crate::method::release::findings;
use crate::method::release::prs::trusted_author;
use crate::method::review::{self, Approval, BranchState, ReviewFacts};
use crate::method::texts::{self, BridgeItem, protocol};
use crate::method::ticket_state::{self, Facts, OpenPr};
use crate::method::vocabulary::{Status, TICKETLESS_LABEL, angle_label};
use crate::tracker::{Comment, Item, ItemKind, NewItem, Priority, RelationKind};

use super::identity;
use super::link::{self, Linked};
use super::method_texts;
use super::{Report, Tick};

/// What the base of a PR says, read once per base and tick.
struct Base {
    required: Result<RequiredChecks, String>,
}

/// A PR the pass found ready to merge.
pub struct Candidate {
    pub pr: PullRequest,
    pub ticket: Item,
    /// The coordinator whose approval at the head lets it merge; `None` for a
    /// PR with no angle, which merges with no round and no approval (spec 04
    /// §11).
    pub approved_by: Option<String>,
    /// The Apps' requests for changes that approval supersedes, dismissed
    /// right before the merge (spec 04 §6).
    pub dismiss: Vec<Dismissal>,
}

/// A review the bridge dismisses right before a merge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dismissal {
    pub id: u64,
    pub login: String,
}

/// Why a person's standing request for changes holds the PR, if one
/// stands besides the coordinators' own: the bridge never dismisses it.
pub fn held_by_a_person(pr: &PullRequest, coordinators: &[String]) -> Option<String> {
    let people: Vec<&str> = review::standing_changes_requested(&pr.reviews, coordinators)
        .into_iter()
        .filter(|s| !s.app)
        .map(|s| s.login)
        .collect();
    match people.as_slice() {
        [] => None,
        [one] => Some(format!(
            "changes requested by {one} (a person; the bridge never dismisses it)"
        )),
        many => Some(format!(
            "changes requested by {} (people; the bridge never dismisses them)",
            many.join(", ")
        )),
    }
}

/// The requests for changes standing besides the coordinators' on a PR a
/// coordinator approved at its head (spec 04 §6): an App's is superseded by
/// that approval and returned, to be dismissed right before the merge; a
/// person's holds the PR, and `Err` says why it waits.
pub fn superseded(pr: &PullRequest, coordinators: &[String]) -> Result<Vec<Dismissal>, String> {
    if let Some(why) = held_by_a_person(pr, coordinators) {
        return Err(why);
    }
    let mut out = Vec::new();
    for s in review::standing_changes_requested(&pr.reviews, coordinators) {
        for r in s.reviews {
            let Some(id) = r.id else {
                return Err(format!(
                    "changes requested by {} (an App, but GitHub gave no id to dismiss its review)",
                    s.login
                ));
            };
            out.push(Dismissal {
                id,
                login: s.login.to_string(),
            });
        }
    }
    Ok(out)
}

/// Dismiss the reviews a coordinator's approval at the head supersedes
/// (spec 04 §6), each logged, its message naming the approval and the head.
/// Whether every one was dismissed: the merge waits otherwise, and the next
/// tick dismisses what still stands.
pub fn dismiss(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    object: &str,
    pr: &PullRequest,
    approved_by: &str,
    dismissals: &[Dismissal],
) -> bool {
    let message = format!(
        "Dismissed by the bridge before the merge: {approved_by} approved this PR at its head \
         `{}`, which supersedes this request for changes from an App (`docs/reference/04-pr-review.md` §6).",
        pr.head_sha
    );
    dismissals.iter().all(|d| {
        t.act(
            log,
            report,
            object,
            &format!("dismiss review of {}", d.login),
            json!({"review": d.id, "author": d.login, "approved_by": approved_by, "head": pr.head_sha}),
            || {
                t.github
                    .dismiss_review(&t.repo, pr.number, d.id, &message)
                    .map_err(|e| e.to_string())
            },
        )
        .is_some()
    })
}

/// What the pass found: the PRs ready to merge, and the open PRs of each
/// ticket, which the state rules read when another PR of the ticket
/// resolves (spec 04 §10).
#[derive(Default)]
pub struct Pass {
    /// In the order they would be merged (oldest PR first). The caller
    /// attempts every green merge before handling failures.
    pub candidates: Vec<Candidate>,
    pub open: OpenPrs,
    deferred: Vec<(PullRequest, crate::tracker::TResult<link::Resolution>)>,
}

/// The open PRs of the repository, by the ticket they are linked to.
#[derive(Debug, Default)]
pub struct OpenPrs {
    by_ticket: BTreeMap<String, Vec<Open>>,
    /// Every open PR had its ticket read: "no other PR" can be said.
    pub known: bool,
}

#[derive(Debug, Clone)]
struct Open {
    number: u64,
    sent_back: bool,
}

impl OpenPrs {
    fn add(&mut self, ticket: &str, pr: &PullRequest, coordinators: &[String]) {
        self.by_ticket
            .entry(ticket.to_string())
            .or_default()
            .push(Open {
                number: pr.number,
                sent_back: review::changes_requested_at_head(pr, coordinators).is_some(),
            });
    }

    /// The one ticket that claims the PR; `None` when none or several do.
    pub fn ticket_of(&self, pr: u64) -> Option<&str> {
        let mut keys = self
            .by_ticket
            .iter()
            .filter(|(_, l)| l.iter().any(|o| o.number == pr))
            .map(|(k, _)| k.as_str());
        let one = keys.next()?;
        keys.next().is_none().then_some(one)
    }

    fn of(&self, ticket: &str, except: Option<u64>) -> Vec<&Open> {
        self.by_ticket
            .get(ticket)
            .map(|l| l.iter().filter(|o| Some(o.number) != except).collect())
            .unwrap_or_default()
    }
}

/// The open PRs of a ticket but `except`, as the state rules read them: a
/// PR not sent back is in review, round or not (spec 03). A draft PR is not
/// among them: it is out of the flow and counts for nothing.
pub fn open_prs_of(open: &OpenPrs, ticket: &str, except: Option<u64>) -> Vec<OpenPr> {
    open.of(ticket, except)
        .into_iter()
        .map(|o| OpenPr {
            number: o.number,
            sent_back: o.sent_back,
        })
        .collect()
}

/// Whether a ticket has nothing to deploy, such as documentation: it
/// carries the configured `tracker.no_deploy_label` (labels compare without
/// regard to case, as the trackers show them). Its merge delivers it (Done
/// rather than To Deploy, `docs/method.md`, "Merge") and no release embarks
/// it (spec 04 §10). Every project has a release cycle: this is the one way
/// past it.
pub fn nothing_to_deploy(t: &Tick, ticket: &Item) -> bool {
    let label = &t.config.tracker.no_deploy_label;
    ticket.labels.iter().any(|l| l.eq_ignore_ascii_case(label))
}

/// Whether the PR has a review round on the ticket that was not canceled:
/// angle sub-items or a consolidation item scoped to it, open or done.
fn live_round(children: &[Item], pr_url: &str) -> bool {
    children
        .iter()
        .any(|c| c.state.status != Some(Status::Canceled) && round_of(c, pr_url))
}

/// Whether an item is an angle sub-item or the consolidation item of a
/// review round of this PR (any head).
pub fn round_of(item: &Item, pr_url: &str) -> bool {
    let prefix = format!("{pr_url}@");
    match texts::bridge_item(&item.description, item.parent.as_deref()) {
        Some(BridgeItem::Angle { scope, .. } | BridgeItem::Consolidation { scope }) => {
            scope.starts_with(&prefix)
        }
        _ => false,
    }
}

/// One label per configured review angle, `angle/<key>`, so that a person
/// can put it on a ticket at refinement (spec 04 §3): created when the
/// tracker lacks it. A tracker whose labels exist by being used has them
/// all and is written nothing.
fn angle_labels(t: &Tick, log: &mut ActionLog, report: &mut Report) {
    for a in &t.config.review.angles {
        let label = angle_label(&a.key);
        match t.tracker.label_exists(&label) {
            Ok(true) => {}
            Ok(false) => {
                t.act(
                    log,
                    report,
                    &label,
                    "create label",
                    json!({"angle": a.key}),
                    || t.tracker.ensure_label(&label).map_err(|e| e.to_string()),
                );
            }
            Err(e) => t.unreadable(report, &label, format!("the angle's label: {e}")),
        }
    }
}

/// Run the pass. The tickets of every open PR are read first: the state of a
/// ticket depends on all its PRs.
pub fn pass(t: &Tick, log: &mut ActionLog, report: &mut Report) -> Pass {
    angle_labels(t, log, report);
    let mut prs = match t.github.open_pulls(&t.repo, None) {
        Ok(p) => p,
        Err(e) => {
            t.unreadable(report, "open PRs", e);
            return Pass::default();
        }
    };
    prs.sort_by_key(|p| p.number);
    let branch_prefix = t.config.release_machinery();
    let coordinators = &t.config.review.coordinators;
    let mut open = OpenPrs {
        known: true,
        ..OpenPrs::default()
    };
    let mut linked = Vec::new();
    for pr in prs {
        if !t.in_time() {
            report.out_of_time = true;
            return Pass::default();
        }
        // A PR from a fork is untrusted input. Running its Actions only
        // authorizes the workflow; it must never authorize the bridge to
        // mutate a linked ticket or merge the PR into the base repository.
        if pr.cross_repository {
            continue;
        }
        if review::excluded_from_merge_pass(&pr, branch_prefix).is_some() {
            continue;
        }
        // A draft PR is out of the flow (`docs/method.md`): nothing is read
        // of it nor written for it, and it counts for nothing among its
        // ticket's PRs; a round it had stays as it is and goes on once the PR
        // is marked ready.
        if pr.draft {
            t.wait(
                report,
                &pr,
                "it is a draft, out of the flow until it is marked ready",
            );
            continue;
        }
        let link = link::resolve(&pr, t.tracker, &t.config.tracker);
        match link.as_ref().map(|r| &r.linked) {
            Ok(Linked::One(item)) => open.add(&item.key, &pr, coordinators),
            // A PR that several tickets claim is live work on each of them.
            Ok(Linked::Several(keys)) => {
                for key in keys {
                    open.add(key, &pr, coordinators);
                }
            }
            Ok(Linked::None) => {}
            Err(_) => open.known = false,
        }
        linked.push((pr, link));
    }
    let mut bases: BTreeMap<String, Base> = BTreeMap::new();
    let mut candidates = Vec::new();
    let mut deferred = Vec::new();
    for (pr, link) in linked {
        if !t.in_time() {
            report.out_of_time = true;
            break;
        }
        let base = bases
            .entry(pr.base_ref.clone())
            .or_insert_with(|| read_base(t, &pr.base_ref));
        // Defer failing/conflicting PRs until every green candidate has had
        // its merge attempted. Their refresh must not move main first.
        let green = base
            .required
            .as_ref()
            .is_ok_and(|r| checks::pr_state(&pr, &r.contexts) == CheckState::Green);
        if !green || review::branch_state(&pr) == BranchState::Conflicting {
            deferred.push((pr, link));
            continue;
        }
        if let Some(c) = one(t, log, report, pr, link, base, &open) {
            candidates.push(c);
        }
    }
    Pass {
        candidates,
        open,
        deferred,
    }
}

/// Run only after the caller has attempted all green merges. Re-read each
/// PR: earlier merges in this pass may have changed its mergeability.
pub fn deferred(t: &Tick, log: &mut ActionLog, report: &mut Report, pass: &Pass) {
    for (pr, link) in &pass.deferred {
        if !t.in_time() {
            report.out_of_time = true;
            break;
        }
        let fresh = match t.github.pull(&t.repo, pr.number) {
            Ok(p) => p,
            Err(e) => {
                t.unreadable(report, &format!("pr#{}", pr.number), e);
                continue;
            }
        };
        if fresh.draft || fresh.state != PrState::Open {
            continue;
        }
        if fresh.head_sha != pr.head_sha
            || fresh.body != pr.body
            || fresh.base_ref != pr.base_ref
            || fresh.title != pr.title
        {
            t.wait(
                report,
                &fresh,
                "PR changed during the pass; waiting for a fresh ticket/PR snapshot",
            );
            continue;
        }
        let base = read_base(t, &fresh.base_ref);
        // A formerly failing PR which became green is merged next tick,
        // never refreshed on stale facts.
        let _ = one(t, log, report, fresh, link.clone(), &base, &pass.open);
    }
}

fn read_base(t: &Tick, base: &str) -> Base {
    let required = t
        .github
        .required_checks(&t.repo, base)
        .map_err(|e| e.to_string());
    Base { required }
}

/// One PR, up to the point where something holds it. The exclusions were
/// applied and its ticket resolved by the pass.
fn one(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: PullRequest,
    link: crate::tracker::TResult<link::Resolution>,
    base: &Base,
    open: &OpenPrs,
) -> Option<Candidate> {
    let object = format!("pr#{}", pr.number);
    let (link, unlinked) = match link {
        Ok(r) => (Ok(r.linked), r.unlinked),
        Err(e) => (Err(e), false),
    };

    // ---- the ticket ----
    let ticket = match link {
        Err(e) => {
            t.unreadable(report, &object, format!("the linked ticket: {e}"));
            return None;
        }
        Ok(Linked::None) if trusted_author(&pr, &t.config.review.ticketless_authors) => {
            open_pr_ticket(t, log, report, &pr);
            return None;
        }
        Ok(Linked::None) => {
            t.wait(report, &pr, "no ticket is linked to it");
            say_once(
                t,
                log,
                report,
                &pr,
                "no-ticket",
                &[("pr", &pr.url)],
                &format!(
                    "No ticket is linked to this PR, so the bridge does not review or merge it. \
                     Name the ticket in the branch (`<type>/<ticket-id>-<description>`, such as \
                     `fix/abc-12-short-description`) or at the end of the title (`… (ABC-12)`), \
                     or link it in the tracker (its PR link{}).",
                    match t.config.tracker.link_fallback {
                        crate::config::LinkFallback::BodyUrl =>
                            ", or the ticket's URL in this PR's description",
                        crate::config::LinkFallback::None => "",
                    }
                ),
            );
            return None;
        }
        Ok(Linked::Several(keys)) => {
            t.wait(
                report,
                &pr,
                format!("several tickets are linked to it ({})", keys.join(", ")),
            );
            say_once(
                t,
                log,
                report,
                &pr,
                "several-tickets",
                &[("pr", &pr.url)],
                &format!(
                    "Several tickets are linked to this PR ({}); a PR implements exactly one ticket \
                     (`docs/reference/01-ticket-contract.md` §7). The bridge waits until one link remains.",
                    keys.join(", ")
                ),
            );
            // Said on each ticket too, where its agent is served: a ticket
            // left In Progress with a ready PR is never served again and
            // again while the PR waits (ASDLC-D8CG).
            super::several_tickets::hold(t, log, report, &pr, &keys);
            return None;
        }
        Ok(Linked::One(item)) => *item,
    };
    if ticket.archived {
        t.wait(
            report,
            &pr,
            format!("its ticket {} is archived", ticket.key),
        );
        return None;
    }
    // One ticket remains: the requests raised while several claimed the PR
    // are withdrawn (ASDLC-D8CG).
    super::several_tickets::release(t, log, report, pr.number, &ticket.key);
    let object = format!("pr#{} {}", pr.number, ticket.key);
    // ---- the item a PR names is a ticket (ASDLC-JA74) ----
    if !make_ticket(t, log, report, &object, &ticket) {
        return None;
    }
    // ---- the contract check on the head (ASDLC-57KZ) ----
    // Every linked PR shows its ticket's contract on GitHub, whatever else
    // holds it: the same verdict as the gate below (rule C9VD).
    super::contract_check::publish(
        t,
        log,
        report,
        &pr,
        &ticket,
        &contract::Verdict::of(Some(&ticket.description)),
        false,
    );
    // Found by its id in the branch, the title or the body: the tracker's
    // link is laid, so that the release that ships the PR embarks the ticket.
    if unlinked {
        t.act(
            log,
            report,
            &ticket.key,
            &link::link_action(&pr.url),
            json!({}),
            || {
                t.tracker
                    .link_pr(&ticket.key, &pr.url, &pr.title)
                    .map_err(|e| e.to_string())
            },
        );
    }

    // ---- an open PR on a ticket past the merge (REQ-MERGE-028) ----
    if ticket
        .state
        .status
        .is_some_and(Status::is_terminal_for_open_pr)
    {
        reopen_for_open_pr(t, log, report, &pr, &ticket, open);
        return None;
    }

    // ---- the round's items: each agent closes its own (ASDLC-WMTX) ----
    let mut has_round = true;
    let mut open_angles = Vec::new();
    let mut read_children = None;
    if ticket.state.status == Some(Status::InReview) {
        match t.tracker.children(&ticket.key) {
            Ok(children) => {
                has_round = children.iter().any(|c| round_of(c, &pr.url));
                open_angles = angles_open(&children, &pr);
                repair_rounds(t, log, report, &pr, &children);
                read_children = Some(children);
            }
            Err(e) => {
                t.unreadable(report, &ticket.key, format!("the ticket's children: {e}"));
                return None;
            }
        }
    }

    // ---- a PR appears (spec 03) ----
    // In Progress is the implementer's, agent or person, who starts the
    // ticket: the bridge never writes it as a backup. A PR opened on a
    // ticket not marked started (Backlog, Ready) goes straight to In Review
    // below.
    let mut status = ticket.state.status;
    if !matches!(
        status,
        Some(Status::Backlog | Status::Ready | Status::InProgress | Status::InReview)
    ) {
        // Triage, a ticket past the merge, or a state outside the table:
        // the bridge never drags a ticket forward nor back here.
        let state = status
            .map(Status::name)
            .unwrap_or("in a state outside the table");
        t.wait(
            report,
            &pr,
            format!(
                "its ticket {} is {state}, not Backlog, Ready, In Progress or In Review",
                ticket.key
            ),
        );
        return None;
    }
    let head = texts::short(&pr.head_sha);
    let changes_at_head = review::changes_requested_at_head(&pr, &t.config.review.coordinators);

    // Ready is the implementer's declaration that the entire ticket is done.
    // Check before CI or review: returning to ready on the same head retries it.
    let missing = match ready_missing(t, &ticket) {
        Ok(missing) => missing,
        Err(e) => {
            t.unreadable(report, &ticket.key, e);
            return None;
        }
    };
    if !missing.is_empty() {
        hand_back(
            t,
            log,
            report,
            &pr,
            &ticket,
            status,
            open,
            ReturnReason::Contract(format!(
                "Complete every ticket box before marking this PR ready (except `## Post deploy`):\n\n{}",
                missing.join("\n")
            )),
        );
        return None;
    }

    // ---- the PR is opened: In Review at once, before CI (spec 03) ----
    // A PR with a round of its own that is In Progress was sent back (spec
    // 04 §5): its next round, on a new head, brings the ticket back.
    // The escalation owner holds it (ASDLC-W4GR): it stays where the
    // escalation put it until it is given back or the head moves.
    if status != Some(Status::InReview)
        && changes_at_head.is_none()
        && !super::escalation::held_by_owner(t, &ticket, &pr)
    {
        let children = match read_children.take() {
            Some(c) => c,
            None => match t.tracker.children(&ticket.key) {
                Ok(c) => c,
                Err(e) => {
                    t.unreadable(report, &object, format!("the ticket's children: {e}"));
                    return None;
                }
            },
        };
        // A write that fails does not hold the PR: its round, once CI is
        // green, writes In Review again.
        if !live_round(&children, &pr.url)
            && t.act(
                log,
                report,
                &object,
                "status In Review",
                json!({"pr": pr.url, "head": pr.head_sha, "opened": true}),
                || {
                    t.tracker
                        .set_status(&ticket.key, Status::InReview, None)
                        .map_err(|e| e.to_string())
                },
            )
            .is_some()
        {
            status = Some(Status::InReview);
            has_round = false;
        }
        read_children = Some(children);
    }
    // ---- CI ----
    let required = match &base.required {
        Ok(r) => r,
        Err(e) => {
            t.unreadable(
                report,
                &object,
                format!("the required checks of {}: {e}", pr.base_ref),
            );
            return None;
        }
    };
    let ci = checks::pr_state(&pr, &required.contexts);
    let branch = match review::branch_state(&pr) {
        BranchState::Behind if !t.config.review.require_up_to_date && !required.strict => {
            BranchState::Current
        }
        other => other,
    };
    if branch == BranchState::Conflicting {
        hand_back(
            t,
            log,
            report,
            &pr,
            &ticket,
            status,
            open,
            ReturnReason::Conflict,
        );
        return None;
    }
    if ci == CheckState::Red {
        refresh_or_return(t, log, report, &pr, &ticket, status, open);
        return None;
    }
    if ci != CheckState::Green {
        // A ready head with no real verification and nothing running: the
        // event that marked the PR ready ran nothing (ASDLC-GSTY). The
        // bridge sends it again, once per head.
        if let Some(why) = super::ci_rerun::lost(&pr, &required.contexts, &ci, t.now) {
            let reason = super::ci_rerun::rerun(t, log, report, &pr, &why);
            t.wait(report, &pr, reason);
            return None;
        }
        let head = texts::short(&pr.head_sha);
        let missing = checks::missing_required(&pr.checks, &required.contexts);
        let why = match ci {
            CheckState::Red => match checks::first_failure(&pr.checks) {
                Some(c) => format!("checks are red at {head} (`{}`)", c.name),
                None => format!("checks are red at {head}"),
            },
            CheckState::Pending if !missing.is_empty() => format!(
                "required checks have not reported at {head}: {}",
                missing.join(", ")
            ),
            CheckState::Pending if !checks::running(&pr.checks).is_empty() => {
                let running = checks::running(&pr.checks);
                let listed: Vec<String> =
                    running.iter().take(5).map(|n| format!("`{n}`")).collect();
                let more = running.len().saturating_sub(listed.len());
                format!(
                    "checks are still running at {head}: {}{}",
                    listed.join(", "),
                    if more > 0 {
                        format!(" and {more} more")
                    } else {
                        String::new()
                    }
                )
            }
            // Only a success counts: a skipped required check, a draft
            // run's for one, waits for a run that succeeds.
            CheckState::Pending => match checks::skipped_required(&pr.checks, &required.contexts) {
                Some(name) => format!(
                    "the required check `{name}` was skipped at {head}: only a success counts"
                ),
                None if checks::none_succeeded(&pr.checks) => {
                    format!("no check succeeded at {head}")
                }
                None => match checks::first_unsettled(&pr.checks) {
                    Some(name) => format!("the check `{name}` has no outcome yet at {head}"),
                    None => format!("checks are still running at {head}"),
                },
            },
            CheckState::None => format!("no check reported at {head}"),
            _ => format!("the checks of {head} could not be read whole"),
        };
        t.wait(report, &pr, why);
        return None;
    }

    // ---- the ticket's contract gates the review (spec 04 §2) ----
    // A held PR asks its owner on the ticket (ASDLC-G8M2): a decision
    // request where the tracker has them, a comment elsewhere.
    let ticket = super::contract_decision::gate(t, log, report, &pr, ticket)?;

    // ---- the diff and the business-rule guard ----
    let files = match t.github.pull_files(&t.repo, pr.number) {
        Ok(f) => Some(f),
        Err(e) => {
            // The plan holds the merge on an unread diff; the host is told.
            t.unreadable(report, &object, format!("the PR's files: {e}"));
            None
        }
    };
    if business_rules::needs_registry(&ticket.description, files.as_deref()) {
        let registry = business_rules::read_registry(t.github, &t.repo, &pr.head_sha);
        let gate = business_rules::evaluate(&ticket.description, &registry, files.as_deref());
        if gate.unreadable.is_some() {
            // Nobody has anything to fix: the next tick reads the registry
            // again, and the PR stays in the flow.
            t.wait(report, &pr, "the business-rule guard refuses it");
            say_once(
                t,
                log,
                report,
                &pr,
                "business-rule",
                &[
                    ("ticket", &ticket.key),
                    ("head", texts::short(&pr.head_sha)),
                ],
                &business_rules::refusal(&gate, &ticket.key),
            );
            business_rule_notice(
                t,
                log,
                report,
                &pr,
                &ticket.key,
                Some(&business_rules::refusal(&gate, &ticket.key)),
            );
            return None;
        }
        if !gate.ok() {
            // A rule file to add or an id to fix is the implementer's: the
            // PR returns to draft and the ticket to In Progress, as for an
            // unchecked box, so that it never waits In Review unseen
            // (ASDLC-PPSS).
            hand_back(
                t,
                log,
                report,
                &pr,
                &ticket,
                status,
                open,
                ReturnReason::BusinessRules(business_rules::refusal(&gate, &ticket.key)),
            );
            return None;
        }
    }
    // A previous refusal may have cleared even when the registry is no
    // longer needed. Notification failures never change the merge decision.
    if files.is_some() {
        business_rule_notice(t, log, report, &pr, &ticket.key, None);
    }

    // ---- the branch ----
    let must_be_current = t.config.review.require_up_to_date || required.strict;
    match branch {
        BranchState::Conflicting => {
            t.wait(report, &pr, format!("it conflicts with {}", pr.base_ref));
            hand_back(
                t,
                log,
                report,
                &pr,
                &ticket,
                status,
                open,
                ReturnReason::Conflict,
            );
            return None;
        }
        BranchState::Behind if must_be_current => {
            // A branch update GitHub refused for good waits with why first.
            super::backoff::act(
                t,
                log,
                report,
                &object,
                "update branch",
                json!({"head": pr.head_sha, "base": pr.base_ref}),
                &super::backoff::Gate::pr("update branch", &pr).of_ticket(&ticket.key),
                &pr,
                || t.github.update_branch(&t.repo, pr.number, &pr.head_sha),
            );
            t.wait(
                report,
                &pr,
                format!(
                    "it is behind {}, which it must be up to date with: its branch is updated",
                    pr.base_ref
                ),
            );
            return None;
        }
        _ => {}
    }

    // ---- the review round ----
    let skipped = checks::skipped_required(&pr.checks, &required.contexts);
    // An `angle/<key>` label naming no configured angle asks for nothing:
    // the ticket is told once, and the PR is not held for it (spec 04 §3).
    for label in review::unknown_angle_labels(&ticket.labels, &t.config.review) {
        say_once_on_item(
            t,
            log,
            report,
            &ticket.key,
            "unknown-angle-label",
            &[("label", &label)],
            &format!(
                "The label `{label}` asks for a PR review angle this project does not configure \
                 (`[[review.angles]]` in `.spl-asdlc/config.toml`), so it asks for nothing: \
                 remove it, or add the angle to the configuration."
            ),
        );
    }
    let plan = review::plan(
        &ReviewFacts {
            labels: &ticket.labels,
            changed_paths: files.as_deref(),
            additions: pr.additions,
            deletions: pr.deletions,
            skipped_required: skipped.as_deref(),
        },
        &t.config.review,
    );
    let changes_wait =
        |by: &str| format!("{by} requested changes at {head}: the implementer's turn");
    // No angle under the current configuration (spec 04 §11): no round is
    // opened, and a round opened under an older one no longer applies. Its
    // open items are canceled first, and the PR merges on its CI.
    if plan.unreviewed() {
        if let Some(by) = &changes_at_head {
            t.wait(report, &pr, changes_wait(by));
            send_back(t, log, report, &pr, &ticket, status, open, by);
            return None;
        }
        // A ticket whose PR is opened always goes through In Review
        // (BR-ASDLC-037): when the write above failed, or a round of an
        // older configuration skipped it, it is written now, and the merge
        // waits for it.
        if status != Some(Status::InReview)
            && !super::escalation::held_by_owner(t, &ticket, &pr)
            && t.act(
                log,
                report,
                &object,
                "status In Review",
                json!({"pr": pr.url, "head": pr.head_sha, "unreviewed": true}),
                || {
                    t.tracker
                        .set_status(&ticket.key, Status::InReview, None)
                        .map_err(|e| e.to_string())
                },
            )
            .is_none()
        {
            return None;
        }
        let children = match read_children {
            Some(c) => c,
            None => match t.tracker.children(&ticket.key) {
                Ok(c) => c,
                Err(e) => {
                    t.unreadable(report, &object, format!("the ticket's children: {e}"));
                    return None;
                }
            },
        };
        // An item not canceled would be closed Done by the merge: the merge
        // waits for the next tick instead.
        if !drop_unasked(t, log, report, &pr, &children, &plan).1 {
            return None;
        }
        return unreviewed(t, log, report, pr, ticket, &plan, branch, &children);
    }
    // Items may exist after an interrupted opening, before its round comment.
    // Complete that opening before taking the normal In Review path.
    let opening_incomplete = read_children.as_ref().is_some_and(|children| {
        let scope = texts::round_scope(&pr.url, &pr.head_sha);
        !stale_round_items(children, &pr).is_empty() && children.iter().any(|c| matches!(
            texts::bridge_item(&c.description, c.parent.as_deref()),
            Some(BridgeItem::Angle { scope: s, .. } | BridgeItem::Consolidation { scope: s }) if s == scope))
    }) && match tracker_said(t, &ticket.key, &texts::marker("review-round", &[("pr", &pr.url), ("head", head)])) {
        Ok(said) => !said,
        Err(e) => {
            t.unreadable(report, &object, format!("the ticket's comments: {e}"));
            return None;
        }
    };
    // A ticket In Review for another of its PRs: this PR gets its own round
    // (a round is scoped to its PR, BR-ASDLC-007).
    if status != Some(Status::InReview) || !has_round || opening_incomplete {
        if let Some(by) = &changes_at_head {
            t.wait(report, &pr, changes_wait(by));
            return None;
        }
        if status != Some(Status::InReview) && super::escalation::held_by_owner(t, &ticket, &pr) {
            t.wait(
                report,
                &pr,
                "its ticket is with the escalation owner (ASDLC-W4GR)",
            );
            return None;
        }
        enter_review(t, log, report, &pr, &ticket, status, &plan);
        return None;
    }
    if let Some(children) = &read_children {
        let scope = texts::round_scope(&pr.url, &pr.head_sha);
        let current: Vec<String> = children.iter().filter(|c| {
            matches!(texts::bridge_item(&c.description, c.parent.as_deref()),
                Some(BridgeItem::Angle { scope: s, .. } | BridgeItem::Consolidation { scope: s }) if s == scope)
        }).map(|c| c.key.clone()).collect();
        if !current.is_empty() && !supersede_rounds(t, log, report, &pr, children, &current) {
            return None;
        }
    }
    // Fewer angles than the round has: the angle sub-items the current
    // configuration no longer asks for are canceled, the rest of the round
    // stands. Only on a diff read in full: an unread diff ran no path
    // trigger, so a missing angle says nothing.
    if plan.diff_read {
        if let Some(children) = &read_children {
            let (canceled, _) = drop_unasked(t, log, report, &pr, children, &plan);
            open_angles.retain(|k| !canceled.contains(k));
        }
    }
    // A round opened before the rule, an angle done, a relation lost: the
    // ticket is blocked by the open angles of its round, no other (rule
    // L3HU). A failed write is retried at the next tick and does not hold
    // the PR: its open angles hold the merge anyway.
    if read_children.is_some() {
        block_ticket(t, log, report, &ticket.key, &pr, &open_angles);
    }

    if let Some(children) = &read_children {
        if !repair_self_consolidations(t, log, report, &pr, children) {
            return None;
        }
    }

    // ---- In Review: changes requested, or the merge ----
    let coordinators = counted_coordinators(
        t,
        report,
        &object,
        &pr,
        &ticket.key,
        read_children.as_deref(),
    )?;
    let approval = review::pr_approval(&pr, &coordinators);
    if let Approval::ChangesRequested { by } = &approval {
        if changes_at_head.is_none() {
            let held = format!(
                "{by} requested changes on an older head and has not reviewed {head} since"
            );
            t.wait(report, &pr, held.clone());
            // The head moved since: the implementer's turn is over, the
            // coordinator's comes back (ASDLC-7YSN).
            if open_angles.is_empty() {
                serve_or_signal(
                    t,
                    log,
                    report,
                    &pr,
                    &ticket.key,
                    read_children.as_deref(),
                    &held,
                );
            }
            return None;
        }
        t.wait(report, &pr, changes_wait(by));
        send_back(t, log, report, &pr, &ticket, status, open, by);
        return None;
    }
    let by = match approval {
        Approval::Qualified { by } => by,
        Approval::Unreadable => {
            t.unreadable(report, &object, "GitHub cut the review list");
            return None;
        }
        other => {
            if open_angles.is_empty() {
                serve_or_signal(
                    t,
                    log,
                    report,
                    &pr,
                    &ticket.key,
                    read_children.as_deref(),
                    &format!("it waits on a coordinator's approval at `{head}`"),
                );
            }
            if open_angles.is_empty()
                && plan.holds.is_empty()
                && review::unresolved_threads(&pr) == Some(0)
                && branch == BranchState::Current
                && superseded(&pr, &coordinators).is_ok()
            {
                approval_notice(t, log, report, &pr, read_children.as_deref().unwrap_or(&[]));
            }
            t.wait(report, &pr, approval_wait(&pr, &other));
            return None;
        }
    };
    // Another reviewer's standing request for changes: a person's holds the
    // PR; an App's is superseded by the approval at the head and dismissed
    // at the merge (spec 04 §6).
    let dismiss = match superseded(&pr, &coordinators) {
        Ok(d) => d,
        Err(why) => {
            t.wait(report, &pr, why);
            return None;
        }
    };
    // The consolidation starts only after its angles (BR-ASDLC-018): an
    // approval given while an angle sub-item of the round is open does not
    // count, even when a dispatcher ignored the blocking relation.
    if !open_angles.is_empty() {
        say_once(
            t,
            log,
            report,
            &pr,
            "angles-open",
            &[("pr", &pr.url), ("head", texts::short(&pr.head_sha))],
            &format!(
                "Waiting for the angle reviews: {} still open, so the approval at `{}` does not \
                 count yet and the PR is not merged (BR-ASDLC-018).",
                open_angles.join(", "),
                texts::short(&pr.head_sha)
            ),
        );
        t.wait(
            report,
            &pr,
            format!(
                "its angle reviews are still open ({}): the approval at {head} does not count yet",
                open_angles.join(", ")
            ),
        );
        return None;
    }
    if !plan.holds.is_empty() {
        t.wait(report, &pr, format!("held: {}", plan.holds.join("; ")));
        return None;
    }
    match review::unresolved_threads(&pr) {
        Some(0) => {}
        Some(n) => {
            let held = format!("{n} unresolved review thread(s) hold its merge");
            t.wait(report, &pr, held.clone());
            serve_or_signal(
                t,
                log,
                report,
                &pr,
                &ticket.key,
                read_children.as_deref(),
                &held,
            );
            return None;
        }
        None => {
            t.unreadable(report, &object, "GitHub cut the review threads");
            return None;
        }
    }
    if branch != BranchState::Current {
        t.wait(report, &pr, format!("it is behind {}", pr.base_ref));
        return None;
    }
    super::stranded_review::clear(t, log, report, &pr, &ticket.key);
    Some(Candidate {
        pr,
        ticket,
        approved_by: Some(by),
        dismiss,
    })
}

/// The latest bridge comment for this PR is the state: Livela cannot edit
/// comments, so write only transitions and changed diagnostics.
fn business_rule_notice(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: &PullRequest,
    key: &str,
    refusal: Option<&str>,
) {
    let marker = texts::marker("business-rule-notice", &[("pr", &pr.url)]);
    let comments = match t.tracker.comments(key) {
        Ok(comments) => comments,
        Err(e) => {
            t.unreadable(
                report,
                key,
                format!("business-rule notification comments: {e}"),
            );
            return;
        }
    };
    let last = comments
        .iter()
        .rev()
        .find(|c| c.by_bridge && texts::has_marker(&c.body, &marker));
    let body = match refusal {
        Some(reason) => format!(
            "Business-rule merge block for {key}, PR [{}]({}):\n\n{reason}\n\n{marker}",
            pr.number, pr.url
        ),
        None if last.is_some_and(|c| c.body.contains("Business-rule merge block for")) => format!(
            "Business-rule merge block cleared for {key}, PR [{}]({}).\n\n{marker}",
            pr.number, pr.url
        ),
        None => return,
    };
    let body = for_tracker(t, &body);
    if last.is_some_and(|c| c.body == body) {
        return;
    }
    t.act(
        log,
        report,
        key,
        "comment business-rule notice",
        json!({"pr": pr.url}),
        || {
            t.tracker
                .comment(key, &body)
                .map(|_| ())
                .map_err(|e| e.to_string())
        },
    );
}

/// A coordinator requested changes at the head (spec 04 §5): the ticket In
/// Review goes back In Progress, its implementer's turn. The review rule
/// first: while another PR of the ticket is in review, the ticket stays In
/// Review (BR-ASDLC-008); when an open PR's ticket could not be read, it
/// may be one: the state waits.
#[allow(clippy::too_many_arguments)]
fn send_back(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: &PullRequest,
    ticket: &Item,
    status: Option<Status>,
    open: &OpenPrs,
    by: &str,
) {
    let another = open_prs_of(open, &ticket.key, Some(pr.number))
        .iter()
        .any(OpenPr::in_review);
    if status != Some(Status::InReview) || another || !open.known {
        return;
    }
    if t.act(
        log,
        report,
        &format!("pr#{} {}", pr.number, ticket.key),
        "status In Progress",
        json!({"changes_requested_by": by, "head": pr.head_sha}),
        || {
            t.tracker
                .set_status(&ticket.key, Status::InProgress, None)
                .map_err(|e| e.to_string())
        },
    )
    .is_some()
    {
        // Back to its implementer: no angle review holds it any more
        // (rule L3HU).
        block_ticket(t, log, report, &ticket.key, pr, &[]);
    }
}

/// A PR with no angle (spec 04 §11): no round, no sub-item, no approval (a
/// round opened under an earlier configuration was canceled first). It
/// merges on what the pass already checked (CI green, the contract complete
/// with a box ticked, the business-rule guard), once nothing holds it, no
/// thread is open and its branch is current; its ticket went In Review when
/// the PR was opened, as any. A coordinator's standing request for changes
/// still holds it.
#[allow(clippy::too_many_arguments)]
fn unreviewed(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: PullRequest,
    ticket: Item,
    plan: &review::ReviewPlan,
    branch: BranchState,
    children: &[Item],
) -> Option<Candidate> {
    let object = format!("pr#{} {}", pr.number, ticket.key);
    let coordinators = &t.config.review.coordinators;
    // What a round of an older configuration or an older head left behind:
    // the PR merges on its CI, but someone must handle it (ASDLC-7YSN).
    let mut left = None;
    if !coordinators.is_empty() {
        match review::pr_approval(&pr, coordinators) {
            Approval::ChangesRequested { by } => {
                left = Some(format!(
                    "{by} requested changes on an older head and has not reviewed `{}` since",
                    texts::short(&pr.head_sha)
                ));
            }
            Approval::Unreadable => {
                t.unreadable(report, &object, "GitHub cut the review list");
                return None;
            }
            _ => {}
        }
    }
    // No approval supersedes anything here: a person's request for changes
    // holds the PR, an App's is left to GitHub.
    if let Some(why) = held_by_a_person(&pr, coordinators) {
        t.wait(report, &pr, why);
        return None;
    }
    if !plan.holds.is_empty() {
        return None;
    }
    match review::unresolved_threads(&pr) {
        Some(0) => {}
        Some(n) => {
            let threads = format!("{n} unresolved review thread(s) hold its merge");
            left = Some(match left {
                Some(by) => format!("{by}, and {threads}"),
                None => threads,
            });
        }
        None => {
            t.unreadable(report, &object, "GitHub cut the review threads");
            return None;
        }
    }
    if branch != BranchState::Current {
        return None;
    }
    if let Some(held) = left {
        t.wait(report, &pr, held.clone());
        serve_or_signal(t, log, report, &pr, &ticket.key, Some(children), &held);
        return None;
    }
    super::stranded_review::clear(t, log, report, &pr, &ticket.key);
    Some(Candidate {
        pr,
        ticket,
        approved_by: None,
        dismiss: Vec::new(),
    })
}

/// Whether an older round still holds the PR (ASDLC-7YSN): an unresolved
/// review thread (or threads GitHub cut), or a coordinator's request for
/// changes. Its consolidation item is then the one to serve, never to cancel.
fn held_by_a_round(t: &Tick, pr: &PullRequest) -> bool {
    review::unresolved_threads(pr) != Some(0)
        || matches!(
            review::pr_approval(pr, &t.config.review.coordinators),
            Approval::ChangesRequested { .. } | Approval::Unreadable
        )
}

/// Cancel the open items of this PR's review rounds (any head) that the
/// current configuration no longer asks for (spec 04 §11): an angle sub-item
/// whose angle the plan does not give the PR, and, when the plan gives it no
/// angle at all, the consolidation item too. Each gets a comment saying so,
/// once (a marker the bridge reads in its own comments), then Canceled; a
/// replay finds the item resolved and writes nothing. Returns the items
/// canceled now and whether every one was.
fn drop_unasked(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: &PullRequest,
    children: &[Item],
    plan: &review::ReviewPlan,
) -> (Vec<String>, bool) {
    let prefix = format!("{}@", pr.url);
    let asked = if plan.angles.is_empty() {
        "no angle".to_string()
    } else {
        format!(
            "the angles {}",
            plan.angles
                .iter()
                .map(|a| format!("`{a}`"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    let mut canceled = Vec::new();
    let mut all = true;
    // A consolidation still needed for what its round left open stays: it
    // is the item served to handle it (ASDLC-7YSN).
    let held = held_by_a_round(t, pr);
    for child in children.iter().filter(|c| !c.state.is_resolved()) {
        let what = match texts::bridge_item(&child.description, child.parent.as_deref()) {
            Some(BridgeItem::Angle { scope, angle })
                if scope.starts_with(&prefix) && !plan.angles.contains(&angle) =>
            {
                format!("the `{angle}` review")
            }
            Some(BridgeItem::Consolidation { scope })
                if scope.starts_with(&prefix) && plan.angles.is_empty() && !held =>
            {
                "the consolidation".to_string()
            }
            _ => continue,
        };
        let object = child.key.as_str();
        let marker = texts::marker("not-asked", &[("pr", &pr.url)]);
        match tracker_said(t, object, &marker) {
            Ok(true) => {}
            Ok(false) => {
                let body = for_tracker(
                    t,
                    &format!(
                        "Neither the configuration nor the ticket's `angle/` labels ask for {what} of {} any more: \
                         they now give this PR {asked}. The bridge cancels this item \
                         (`docs/reference/04-pr-review.md` §11).\n\n{marker}",
                        pr.url
                    ),
                );
                let said = t.act(
                    log,
                    report,
                    object,
                    "comment not asked",
                    json!({"pr": pr.url, "angles": plan.angles}),
                    || {
                        t.tracker
                            .comment(object, &body)
                            .map(|_| ())
                            .map_err(|e| e.to_string())
                    },
                );
                if said.is_none() {
                    all = false;
                    continue;
                }
            }
            Err(e) => {
                t.unreadable(report, object, format!("its comments: {e}"));
                all = false;
                continue;
            }
        }
        let done = t.act(
            log,
            report,
            object,
            "status Canceled (no longer asked)",
            json!({"pr": pr.url, "angles": plan.angles}),
            || {
                t.tracker
                    .set_status(object, Status::Canceled, None)
                    .map_err(|e| e.to_string())
            },
        );
        if done.is_some() {
            canceled.push(child.key.clone());
        } else {
            all = false;
        }
    }
    (canceled, all)
}

/// Merge the first candidate: the Apps' requests for changes its approval
/// supersedes dismissed first, pinned to its head, then the branch deleted,
/// the PR's review round closed and the ticket where the state rules put it
/// (spec 04 §6, §10). Returns whether a merge happened.
pub fn merge(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    c: &Candidate,
    open: &OpenPrs,
) -> bool {
    let pr = &c.pr;
    let object = format!("pr#{} {}", pr.number, c.ticket.key);
    let method: crate::github::MergeMethod = t.config.review.merge_method.into();
    // A PR merged with no review says so in the action log and the dry run.
    let (action, inputs) = match &c.approved_by {
        Some(by) => (
            format!("merge ({})", method.as_str()),
            json!({"head": pr.head_sha, "approved_by": by, "base": pr.base_ref}),
        ),
        None => (
            format!("merge ({}, no PR review)", method.as_str()),
            json!({"head": pr.head_sha, "approved_by": null, "review": "none: no angle for this PR", "base": pr.base_ref}),
        ),
    };
    if let Some(by) = &c.approved_by {
        if !dismiss(t, log, report, &object, pr, by, &c.dismiss) {
            return false;
        }
    }
    let gate = super::backoff::Gate::pr("merge", pr).of_ticket(&c.ticket.key);
    let merged = super::backoff::act(t, log, report, &object, &action, inputs, &gate, pr, || {
        match t
            .github
            .merge_pull(&t.repo, pr.number, &pr.head_sha, method)
        {
            Ok(sha) => Ok(sha),
            // The answer may be lost, not the merge: GitHub says what happened.
            Err(e) => match t.github.pull(&t.repo, pr.number) {
                Ok(p) if p.state == PrState::Merged => Ok(p.merge_commit_sha.unwrap_or_default()),
                _ => Err(e),
            },
        }
    });
    if merged.is_none() {
        return false;
    }
    // A fork's branch is not the base repository's to delete.
    if !pr.head_ref.is_empty() && !pr.cross_repository {
        t.act(
            log,
            report,
            &object,
            &format!("delete branch {}", pr.head_ref),
            json!({}),
            || {
                t.github
                    .delete_branch(&t.repo, &pr.head_ref)
                    .map_err(|e| e.to_string())
            },
        );
    }
    close_round(t, log, report, &c.ticket.key, &pr.url, true);
    // Read again: the pass may have moved the ticket for another of its PRs.
    match t.tracker.get(&c.ticket.key) {
        Ok(ticket) => {
            let by = texts::MergedBy::Bridge {
                approved_by: c.approved_by.as_deref(),
                up_to_date: t.config.review.require_up_to_date,
            };
            after_merge(t, log, report, pr, &ticket, &by, open)
        }
        // The sweep catches the ticket up: its merge is not recorded yet.
        Err(e) => t.unreadable(report, &object, format!("the ticket: {e}")),
    }
    true
}

/// A PR resolves, so its review round is over (BR-ASDLC-007): the angle
/// sub-items and the consolidation item of every round of this PR still
/// open go Done at a merge, Canceled at a close without merge, whatever
/// becomes of the ticket.
pub fn close_round(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    ticket: &str,
    pr_url: &str,
    merged: bool,
) -> bool {
    let children = match t.tracker.children(ticket) {
        Ok(c) => c,
        Err(e) => {
            t.unreadable(report, ticket, format!("the ticket's children: {e}"));
            return false;
        }
    };
    let (status, why) = if merged {
        (Status::Done, "PR merged")
    } else {
        (Status::Canceled, "PR closed without merge")
    };
    let mut all = true;
    for child in children
        .iter()
        .filter(|c| !c.state.is_resolved() && round_of(c, pr_url))
    {
        all &= t
            .act(
                log,
                report,
                &child.key,
                &format!("status {status} ({why})"),
                json!({"pr": pr_url}),
                || {
                    t.tracker
                        .set_status(&child.key, status, None)
                        .map_err(|e| e.to_string())
                },
            )
            .is_some();
    }
    all
}

/// An open PR on a ticket past the merge (To Deploy, Done) puts the ticket
/// back where the state rules say (REQ-MERGE-028 under BR-ASDLC-008): In
/// Review, unless a request for changes or an open box sends it In
/// Progress. The PR is not operated on this tick. Post Deploy is not
/// reopened; the bridge's own items are not tickets.
fn reopen_for_open_pr(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: &PullRequest,
    ticket: &Item,
    open: &OpenPrs,
) {
    let object = format!("pr#{} {}", pr.number, ticket.key);
    let prs = open_prs_of(open, &ticket.key, None);
    let facts = Facts {
        open: &prs,
        open_known: open.known,
        description: &ticket.description,
        merged: true,
    };
    let Some((to, why)) = ticket_state::decide(&facts) else {
        t.unreadable(
            report,
            &object,
            "an open PR's ticket could not be read, so the state of this one waits",
        );
        return;
    };
    if ticket.state.status != Some(to) {
        t.act(
            log,
            report,
            &object,
            &format!("status {to}"),
            json!({"pr": pr.url, "from": ticket.state.status.map(|s| s.name()), "next": why.next()}),
            || {
                t.tracker
                    .set_status(&ticket.key, to, None)
                    .map_err(|e| e.to_string())
            },
        );
    }
}

/// A merged PR's ticket goes where the state rules say (spec 04 §10,
/// BR-ASDLC-008): In Review while another of its PRs is in review, In
/// Progress while a box of its contract is open, otherwise To Deploy, or, with nothing to deploy
/// ([`nothing_to_deploy`]), Done (Post Deploy while its own `## Post deploy`
/// boxes wait); never backwards past the merge (REQ-MERGE-062 as the spec
/// corrects it). The merge comment records it, once.
pub fn after_merge(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: &PullRequest,
    ticket: &Item,
    merged_by: &texts::MergedBy,
    open: &OpenPrs,
) {
    let object = format!("pr#{} {}", pr.number, ticket.key);
    // A merge into a branch no review guards records nothing and moves
    // nothing (spec 04 §10), whoever merged it.
    match t.github.default_branch(&t.repo) {
        Ok(default) => {
            if !review::merge_counts(&pr.base_ref, &default, t.config.release_machinery()) {
                return;
            }
        }
        Err(e) => {
            t.unreadable(report, &object, format!("the default branch: {e}"));
            return;
        }
    }
    let mut state = ticket.state.status;
    let mut next = "none — its state is left alone.".to_string();
    if matches!(
        state,
        Some(Status::InProgress | Status::InReview | Status::Ready)
    ) {
        let prs = open_prs_of(open, &ticket.key, Some(pr.number));
        let facts = Facts {
            open: &prs,
            open_known: open.known,
            description: &ticket.description,
            merged: true,
        };
        // Unknown: the sweep retries at the next tick, the merge not being
        // recorded yet.
        let Some((to, why)) = ticket_state::decide(&facts) else {
            t.unreadable(
                report,
                &object,
                "an open PR's ticket could not be read, so the state after the merge waits",
            );
            return;
        };
        let (to, why) = match delivered(t, ticket, to, why) {
            Ok(d) => d,
            Err(e) => {
                t.unreadable(report, &object, format!("its contract: {e}"));
                return;
            }
        };
        // The comment records the transition: without it, the sweep
        // retries the status at the next tick.
        if state != Some(to)
            && !set_state(
                t,
                log,
                report,
                &object,
                ticket,
                to,
                json!({"merged_pr": pr.url, "next": why.next()}),
            )
        {
            return;
        }
        state = Some(to);
        next = why.next();
    }
    let state = state.map(|s| s.name()).unwrap_or("unknown");
    match merge_recorded(t, &ticket.key, &pr.url) {
        Ok(true) => {}
        Ok(false) => {
            let body = texts::merged_comment(&pr.url, &pr.base_ref, merged_by, state, &next);
            t.act(log, report, &object, "comment merged", json!({}), || {
                t.tracker
                    .comment(&ticket.key, &body)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            });
        }
        Err(e) => t.unreadable(report, &object, format!("the ticket's comments: {e}")),
    }
}

/// For a ticket with nothing to deploy ([`nothing_to_deploy`]) merging is
/// delivering: a ticket the state rules put To Deploy goes where the Done
/// gate says ([`ticket_state::delivered`]). For any other ticket, or any
/// other state, the rules' answer stands: To Deploy waits for the release.
/// `Err` when the contract could not be read in full: nothing is written,
/// the next tick retries.
pub fn delivered(
    t: &Tick,
    ticket: &Item,
    to: Status,
    why: ticket_state::Why,
) -> Result<(Status, ticket_state::Why), String> {
    if to != Status::ToDeploy || !nothing_to_deploy(t, ticket) {
        return Ok((to, why));
    }
    let gate = super::closure::contract_gate(t, ticket)?;
    ticket_state::delivered(&ticket.key, &gate).ok_or_else(|| {
        gate.unreadable_reason
            .unwrap_or_else(|| "it could not be read in full".to_string())
    })
}

/// Write the status the state rules gave a ticket whose PR resolved; whether
/// it is in place. Post Deploy (only with nothing to deploy, at a merge) is
/// the ticket's status alone, as at the closure (BR-ASDLC-003).
pub fn set_state(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    object: &str,
    ticket: &Item,
    to: Status,
    inputs: serde_json::Value,
) -> bool {
    t.act(log, report, object, &format!("status {to}"), inputs, || {
        t.tracker
            .set_status(&ticket.key, to, None)
            .map_err(|e| e.to_string())
    })
    .is_some()
}

/// Whether the bridge already recorded this merge on the ticket.
pub fn merge_recorded(t: &Tick, key: &str, pr_url: &str) -> Result<bool, String> {
    let line = format!("merged_pr: {pr_url}");
    Ok(t.tracker
        .comments(key)
        .map_err(|e| e.to_string())?
        .iter()
        .any(|c| c.by_bridge && c.body.lines().any(|l| l.trim() == line)))
}

/// Whether the bridge recorded the merge of any PR on the ticket.
pub fn any_merge_recorded(t: &Tick, key: &str) -> Result<bool, String> {
    Ok(t.tracker
        .comments(key)
        .map_err(|e| e.to_string())?
        .iter()
        .any(|c| c.by_bridge && c.body.lines().any(|l| l.trim().starts_with("merged_pr: "))))
}

/// The URL of the ticket's latest PR the bridge recorded as merged (its
/// `merged_pr: <url>` line) among its comments, oldest first.
pub fn latest_merge(comments: &[crate::tracker::Comment]) -> Option<String> {
    comments
        .iter()
        .filter(|c| c.by_bridge)
        .flat_map(|c| c.body.lines())
        .filter_map(|l| l.trim().strip_prefix("merged_pr: "))
        .map(|url| url.trim().to_string())
        .next_back()
}

/// A coordinator author must never receive its own consolidation (rule K8RM).
/// GitHub logins and tracker participants are distinct namespaces: only the
/// explicit map can identify a replacement; never infer a name from an App slug.
fn consolidation_coordinator(
    t: &Tick,
    pr: &PullRequest,
) -> Result<Option<crate::tracker::User>, String> {
    let r = &t.config.review;
    let author = pr.author.as_ref().map(|a| a.login.as_str());
    let author_coordinates =
        author.is_some_and(|a| r.coordinators.iter().any(|c| same_login(c, a)));
    if !author_coordinates {
        if let Some(name) = &r.coordinator_assignee {
            return Ok(t.tracker.user(name).ok());
        }
    }
    let author_user = author
        .and_then(|a| r.coordinator_assignees.get(&crate::github::login_key(a)))
        .map(|name| t.tracker.user(name))
        .transpose()
        .map_err(|e| e.to_string())?;
    let eligible: Vec<_> = r
        .coordinators
        .iter()
        .filter(|c| !author.is_some_and(|a| same_login(c, a)))
        .collect();
    // Prefer an agent over a person: the owner is the fallback, never the
    // normal approver of an agent's PR.
    let independent_agent = eligible
        .iter()
        .any(|c| crate::github::login_key(c).ends_with("[bot]"));
    for app in [true, false] {
        if !app && independent_agent {
            break;
        }
        for login in &eligible {
            let key = crate::github::login_key(login);
            if key.ends_with("[bot]") != app {
                continue;
            }
            if let Some(name) = r.coordinator_assignees.get(&key) {
                let user = t.tracker.user(name).map_err(|e| e.to_string())?;
                if author_user.as_ref().is_some_and(|a| a.id == user.id) {
                    continue;
                }
                return Ok(Some(user));
            }
        }
    }
    if author_coordinates {
        if independent_agent {
            return Err("an independent coordinator exists but review.coordinator_assignees does not map it to a tracker participant".into());
        }
        return t
            .tracker
            .user(&t.config.owner.tracker_user)
            .map(Some)
            .map_err(|e| e.to_string());
    }
    Ok(None)
}

/// Repair only items known to be assigned to this PR's author. Other taken
/// items keep their assignee. This also repairs a round created before upgrade.
fn repair_self_consolidations(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: &PullRequest,
    children: &[Item],
) -> bool {
    let Some(author) = &pr.author else {
        return true;
    };
    let r = &t.config.review;
    if !r.coordinators.iter().any(|c| same_login(c, &author.login)) {
        return true;
    }
    let Some(name) = r
        .coordinator_assignees
        .get(&crate::github::login_key(&author.login))
    else {
        return true;
    };
    let author_user = match t.tracker.user(name) {
        Ok(u) => u,
        Err(e) => {
            t.unreadable(report, &pr.url, e);
            return false;
        }
    };
    for item in children.iter().filter(|c| {
        !c.state.is_resolved()
            && round_of(c, &pr.url)
            && matches!(
                texts::bridge_item(&c.description, c.parent.as_deref()),
                Some(BridgeItem::Consolidation { .. })
            )
            && c.assignee.as_ref().is_some_and(|u| u.id == author_user.id)
    }) {
        let replacement = match consolidation_coordinator(t, pr) {
            Ok(u) => u,
            Err(e) => {
                t.unreadable(report, &pr.url, e);
                return false;
            }
        };
        if t.act(
            log,
            report,
            &item.key,
            "reassign self consolidation",
            json!({"pr": pr.url}),
            || {
                t.tracker
                    .assign(&item.key, replacement.as_ref())
                    .map_err(|e| e.to_string())
            },
        )
        .is_none()
        {
            return false;
        }
    }
    true
}

/// Explain exceptional approval waits without adding noise to normal rounds.
fn approval_notice(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: &PullRequest,
    children: &[Item],
) {
    let coordinators = &t.config.review.coordinators;
    let fields = [("pr", pr.url.as_str()), ("head", pr.head_sha.as_str())];
    let outsiders: Vec<_> = review::approvals_at_head(&pr.reviews, &pr.head_sha)
        .into_iter()
        .filter(|login| {
            !coordinators
                .iter()
                .any(|c| crate::github::same_login(c, login))
        })
        .collect();
    if !outsiders.is_empty() {
        say_once(
            t,
            log,
            report,
            pr,
            "non-coordinator-approval",
            &fields,
            &format!(
                "Waiting for a coordinator approval at `{}`. The approvals from {} do not \
                 count: the configured coordinators are {} (`review.coordinators`).",
                pr.head_sha,
                outsiders.join(", "),
                coordinators.join(", ")
            ),
        );
    }
    let apps: Vec<_> = coordinators
        .iter()
        .filter(|c| crate::github::login_key(c).ends_with("[bot]"))
        .collect();
    if !apps.is_empty()
        && pr.author.as_ref().is_some_and(|author| {
            apps.iter()
                .all(|c| crate::github::same_login(c, &author.login))
        })
    {
        let people: Vec<_> = coordinators
            .iter()
            .filter(|c| !crate::github::login_key(c).ends_with("[bot]"))
            .cloned()
            .collect();
        let text = format!(
            "Every configured App coordinator is the PR's author, and GitHub refuses an author's own approval. \
             The owner is the fallback: a person coordinator or owner.github_login must approve the current head. \
             Configured coordinators: {}. Person coordinators: {}.",
            coordinators.join(", "),
            if people.is_empty() {
                "none configured".into()
            } else {
                people.join(", ")
            }
        );
        say_once(
            t,
            log,
            report,
            pr,
            "author-coordinator",
            &[("pr", pr.url.as_str())],
            &text,
        );
        for child in children.iter().filter(|c| {
            !c.state.is_resolved()
                && round_of(c, &pr.url)
                && matches!(
                    texts::bridge_item(&c.description, c.parent.as_deref()),
                    Some(BridgeItem::Consolidation { .. })
                )
        }) {
            say_once_on_item(
                t,
                log,
                report,
                &child.key,
                "author-coordinator",
                &[("pr", pr.url.as_str())],
                &text,
            );
        }
    }
}

/// Why a PR In Review waits on its approval (Missing or Stale).
fn approval_wait(pr: &PullRequest, approval: &Approval) -> String {
    let head = texts::short(&pr.head_sha);
    let from = review::approvals_at_head(&pr.reviews, &pr.head_sha);
    let from = if from.is_empty() {
        "no approval at this head".to_string()
    } else {
        format!("approvals from: {}", from.join(", "))
    };
    match approval {
        Approval::Stale { by, sha } => format!(
            "no coordinator approval at {head}: {by} approved {}, an older head ({from})",
            texts::short(sha)
        ),
        _ => format!("no coordinator approval at {head} ({from})"),
    }
}

// Consolidations first: canceling an angle must never make its stale
// consolidation available, even if a later write fails.
fn stale_round_items<'a>(children: &'a [Item], pr: &PullRequest) -> Vec<&'a Item> {
    let scope = texts::round_scope(&pr.url, &pr.head_sha);
    let prefix = format!("{}@", pr.url);
    let mut stale: Vec<_> = children
        .iter()
        .filter(|c| {
            matches!(texts::bridge_item(&c.description, c.parent.as_deref()),
            Some(BridgeItem::Angle { scope: s, .. } | BridgeItem::Consolidation { scope: s })
            if s.starts_with(&prefix) && s != scope)
        })
        .collect();
    stale.sort_by_key(|c| {
        !matches!(
            texts::bridge_item(&c.description, c.parent.as_deref()),
            Some(BridgeItem::Consolidation { .. })
        )
    });
    stale
}

fn supersede_rounds(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: &PullRequest,
    children: &[Item],
    replacements: &[String],
) -> bool {
    let marker = texts::marker(
        "superseded",
        &[("pr", &pr.url), ("head", texts::short(&pr.head_sha))],
    );
    for child in stale_round_items(children, pr)
        .into_iter()
        .filter(|c| !c.state.is_resolved())
    {
        match tracker_said(t, &child.key, &marker) {
            Ok(true) => {}
            Ok(false) => {
                let body = for_tracker(
                    t,
                    &format!(
                        "Superseded by the review round at `{}`: {}. The bridge cancels this earlier round item.\n\n{marker}",
                        texts::short(&pr.head_sha),
                        replacements.join(", ")
                    ),
                );
                if t.act(
                    log,
                    report,
                    &child.key,
                    "comment superseded",
                    json!({"pr": pr.url}),
                    || {
                        t.tracker
                            .comment(&child.key, &body)
                            .map(|_| ())
                            .map_err(|e| e.to_string())
                    },
                )
                .is_none()
                {
                    return false;
                }
            }
            Err(e) => {
                t.unreadable(report, &child.key, format!("its comments: {e}"));
                return false;
            }
        }
        if t.act(
            log,
            report,
            &child.key,
            "status Canceled (superseded)",
            json!({"pr": pr.url}),
            || {
                t.tracker
                    .set_status(&child.key, Status::Canceled, None)
                    .map_err(|e| e.to_string())
            },
        )
        .is_none()
        {
            return false;
        }
    }
    true
}

/// Open the review round once CI is green: the angle sub-items and the
/// consolidation item (each linked to the PR), the consolidation item
/// blocked by every angle sub-item (BR-ASDLC-018), the round comment, then
/// In Review last for a ticket not In Review yet (one sent back), so that a
/// tick cut short re-creates nothing (spec 04 §3). `status` is the ticket's
/// as this tick left it.
#[allow(clippy::too_many_arguments)]
fn enter_review(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: &PullRequest,
    ticket: &Item,
    status: Option<Status>,
    plan: &review::ReviewPlan,
) {
    let object = format!("pr#{} {}", pr.number, ticket.key);
    // Resolve the assignee before creating any angle: a missing mapping
    // must not leave a partial round that hides the configuration error.
    let coordinator_assignee = match consolidation_coordinator(t, pr) {
        Ok(user) => user,
        Err(e) => {
            t.unreadable(report, &object, e);
            return;
        }
    };
    let scope = texts::round_scope(&pr.url, &pr.head_sha);
    let children = match t.tracker.children(&ticket.key) {
        Ok(c) => c,
        Err(e) => {
            t.unreadable(report, &object, format!("the ticket's children: {e}"));
            return;
        }
    };
    // A child is found by its marker or by its exact title (REQ-REL-048), or
    // by its identity comment: a marker an agent edited does not make the
    // item invisible.
    let existing =
        |want: &BridgeItem, marker: &str, title: &str, log: &mut ActionLog, report: &mut Report| {
            identity::find(t, log, report, &children, marker, |c| {
                texts::bridge_item(&c.description, c.parent.as_deref()).as_ref() == Some(want)
                    || c.title == title
            })
            .map(|found| found.into_iter().next().map(|c| c.key))
        };
    // An item found by its marker whose link to the PR failed when it was
    // created is linked again.
    let linked = match t.tracker.items_linked_to_pr(&pr.url) {
        Ok(l) => l,
        Err(e) => {
            t.unreadable(report, &object, format!("the PR's linked items: {e}"));
            return;
        }
    };
    let relink = |key: &str, title: &str, log: &mut ActionLog, report: &mut Report| {
        if !linked.iter().any(|k| k == key) {
            t.act(
                log,
                report,
                key,
                &format!("link {}", pr.url),
                json!({}),
                || {
                    t.tracker
                        .link_pr(key, &pr.url, title)
                        .map_err(|e| e.to_string())
                },
            );
        }
    };
    let mut items: Vec<(String, String)> = Vec::new();
    for angle in &plan.angles {
        let want = BridgeItem::Angle {
            scope: scope.clone(),
            angle: angle.clone(),
        };
        let notes = t
            .config
            .review
            .angles
            .iter()
            .find(|a| a.key == *angle)
            .and_then(|a| a.notes.as_deref());
        let title = texts::review_angle_title(&ticket.key, &pr.head_sha, angle);
        let marker = texts::marker("angle", &[("scope", &scope), ("angle", angle)]);
        let found = match existing(&want, &marker, &title, log, report) {
            Ok(f) => f,
            Err(e) => {
                t.unreadable(report, &object, e);
                return;
            }
        };
        let key = match found {
            Some(k) => {
                relink(&k, &format!("{angle} review"), log, report);
                k
            }
            None => {
                // The texts of the version the project is pinned on, read
                // only for an item to create (BR-ASDLC-032).
                let pinned =
                    match method_texts::texts(t, &pr.base_ref, protocol::Job::PrAngle, Some(angle))
                    {
                        Ok(p) => p,
                        Err(e) => {
                            let what = format!("the review round of {}", pr.url);
                            method_texts::unreadable(
                                t,
                                log,
                                report,
                                &ticket.key,
                                &scope,
                                &what,
                                &e,
                            );
                            return;
                        }
                    };
                let (_, body) = texts::review_angle_item(
                    &ticket.key,
                    &pr.url,
                    &pr.head_sha,
                    angle,
                    notes,
                    &plan.reasons,
                    &pinned,
                );
                let assignee = hint(t, &t.config.review.angles, angle);
                match create(
                    t,
                    log,
                    report,
                    &object,
                    &title,
                    &body,
                    &ticket.key,
                    assignee,
                    &pr.url,
                ) {
                    Some(k) => k,
                    None => return,
                }
            }
        };
        items.push((angle.clone(), key));
    }
    let want = BridgeItem::Consolidation {
        scope: scope.clone(),
    };
    let title_of = format!("{} ({})", ticket.key, texts::short(&pr.head_sha));
    let title = texts::consolidation_title(&title_of);
    let marker = texts::marker("consolidation", &[("scope", &scope)]);
    let found = match existing(&want, &marker, &title, log, report) {
        Ok(f) => f,
        Err(e) => {
            t.unreadable(report, &object, e);
            return;
        }
    };
    let consolidation = match found {
        Some(k) => {
            relink(&k, "consolidation", log, report);
            k
        }
        None => {
            let of = texts::Consolidating::PullRequest;
            let pinned = match method_texts::texts(t, &pr.base_ref, of.job(), None) {
                Ok(p) => p,
                Err(e) => {
                    let what = format!("the review round of {}", pr.url);
                    method_texts::unreadable(t, log, report, &ticket.key, &scope, &what, &e);
                    return;
                }
            };
            let (_, body) = texts::consolidation_item(&scope, &title_of, of, &pinned);
            match create(
                t,
                log,
                report,
                &object,
                &title,
                &body,
                &ticket.key,
                coordinator_assignee,
                &pr.url,
            ) {
                Some(k) => k,
                None => return,
            }
        }
    };
    // The consolidation item waits on every angle of its round
    // (BR-ASDLC-018); a relation not written holds the round's opening, so
    // the next tick writes it again.
    let angle_keys: Vec<String> = items.iter().map(|(_, k)| k.clone()).collect();
    if !block_consolidation(t, log, report, &consolidation, &angle_keys) {
        return;
    }
    let mut replacements = angle_keys.clone();
    replacements.push(consolidation.clone());
    let supersedes = stale_round_items(&children, pr)
        .iter()
        .map(|c| c.key.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    if !supersede_rounds(t, log, report, pr, &children, &replacements) {
        return;
    }
    // The ticket waits for this round's angles, not for a superseded one's
    // (rule L3HU); a relation not written holds the round's opening, so the
    // next tick writes it again.
    let waits: Vec<String> = angle_keys
        .iter()
        .filter(|k| {
            !children
                .iter()
                .any(|c| c.key == **k && c.state.is_resolved())
        })
        .cloned()
        .collect();
    if !block_ticket(t, log, report, &ticket.key, pr, &waits) {
        return;
    }
    let mut round = texts::review_round_comment(
        &pr.url,
        &pr.head_sha,
        &items,
        &plan.reasons,
        texts::short(&pr.head_sha),
    );
    if !supersedes.is_empty() {
        round.push_str(&format!(
            "\n\nSupersedes earlier round items: {supersedes}."
        ));
    }
    let marker = texts::marker(
        "review-round",
        &[("pr", &pr.url), ("head", texts::short(&pr.head_sha))],
    );
    match tracker_said(t, &ticket.key, &marker) {
        Ok(true) => {}
        Ok(false) => {
            let body = for_tracker(t, &round);
            if t.act(
                log,
                report,
                &object,
                "comment review round",
                json!({"angles": plan.angles}),
                || {
                    t.tracker
                        .comment(&ticket.key, &body)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                },
            )
            .is_none()
            {
                return;
            }
        }
        Err(e) => {
            t.unreadable(report, &object, format!("the ticket's comments: {e}"));
            return;
        }
    }
    // A ticket In Review (its PR opened, or another of its PRs in review)
    // stays so.
    if status == Some(Status::InReview) {
        return;
    }
    t.act(
        log,
        report,
        &object,
        "status In Review",
        json!({"head": pr.head_sha, "angles": plan.angles, "reasons": plan.reasons}),
        || {
            t.tracker
                .set_status(&ticket.key, Status::InReview, None)
                .map_err(|e| e.to_string())
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn create(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    object: &str,
    title: &str,
    body: &str,
    parent: &str,
    assignee: Option<crate::tracker::User>,
    pr_url: &str,
) -> Option<String> {
    let item = identity::create(
        t,
        log,
        report,
        object,
        &format!("create \"{title}\""),
        json!({"parent": parent}),
        &NewItem {
            title: title.to_string(),
            description: for_tracker(t, body),
            labels: Vec::new(),
            status: Status::Ready,
            priority: Some(Priority::Urgent),
            assignee,
            parent: Some(parent.to_string()),
            // A step of the PR's review, not a piece of the product: no
            // release note, no refinement (ASDLC-TDXM).
            kind: ItemKind::Task,
        },
    )?;
    t.act(
        log,
        report,
        &item.key,
        &format!("link {pr_url}"),
        json!({}),
        || {
            t.tracker
                .link_pr(&item.key, pr_url, title)
                .map_err(|e| e.to_string())
        },
    );
    Some(item.key)
}

/// A PR of an App whose PRs need no ticket (`review.ticketless_authors`,
/// spec 04 §9): the bridge opens its ticket and links it; the next tick
/// takes the PR like any other. A ticket opened before whose link was lost
/// is linked again, never opened twice.
fn open_pr_ticket(t: &Tick, log: &mut ActionLog, report: &mut Report, pr: &PullRequest) {
    let object = format!("pr#{}", pr.number);
    let marker = texts::pr_ticket_marker(&pr.url);
    // Only an open ticket is the PR's: a resolved one keeps its link, so a
    // PR found here without a link has none open.
    let opened: Vec<Item> = match t
        .tracker
        .find_labelled_containing(TICKETLESS_LABEL, texts::token(&marker))
    {
        Ok(items) => items
            .into_iter()
            .filter(|i| {
                !i.archived && !i.state.is_resolved() && texts::has_marker(&i.description, &marker)
            })
            .collect(),
        Err(e) => {
            t.unreadable(
                report,
                &object,
                format!("the items labelled {TICKETLESS_LABEL}: {e}"),
            );
            return;
        }
    };
    // None found by its description: one whose description lost the marker
    // is found by its identity comment, among the open items of the label
    // whose description carries no marker of the bridge's.
    let opened = if opened.is_empty() {
        let open: Vec<Item> = match t.tracker.list_by_label(TICKETLESS_LABEL) {
            Ok(items) => items
                .into_iter()
                .filter(|i| !i.archived && !i.state.is_resolved())
                .collect(),
            Err(e) => {
                t.unreadable(
                    report,
                    &object,
                    format!("the items labelled {TICKETLESS_LABEL}: {e}"),
                );
                return;
            }
        };
        match identity::find(t, log, report, &open, &marker, |_| false) {
            Ok(found) => found,
            Err(e) => {
                t.unreadable(report, &object, e);
                return;
            }
        }
    } else {
        opened
    };
    if opened.len() > 1 {
        let keys: Vec<&str> = opened.iter().map(|i| i.key.as_str()).collect();
        t.unreadable(
            report,
            &object,
            format!(
                "several open tickets were opened for it: {}",
                keys.join(", ")
            ),
        );
        return;
    }
    let key = match opened.into_iter().next() {
        Some(item) => item.key,
        None => {
            let ensured = t.act(
                log,
                report,
                &object,
                &format!("ensure label {TICKETLESS_LABEL}"),
                json!({}),
                || {
                    t.tracker
                        .ensure_label(TICKETLESS_LABEL)
                        .map_err(|e| e.to_string())
                },
            );
            if ensured.is_none() {
                return;
            }
            let Some(assignee) = automation_assignee(t, report, pr) else {
                return;
            };
            // With its owner named, the ticket is In Review at once, as any
            // ticket whose PR is opened: never served as work while the
            // bridge may merge it on its own; a red head or a review's
            // request for changes brings it to its owner (ASDLC-385C).
            // Without, it is Ready and unassigned, taken by role.
            let status = if assignee.is_some() {
                Status::InReview
            } else {
                Status::Ready
            };
            let author = pr.author.as_ref().map(|a| a.login.as_str()).unwrap_or("");
            let (title, description) = texts::pr_ticket(pr.number, &pr.title, author, &pr.url);
            let created = identity::create(
                t,
                log,
                report,
                &object,
                "open ticket",
                json!({"pr": pr.url, "author": author, "assignee": assignee.as_ref().map(|u| u.name.as_str()), "status": status.name()}),
                &NewItem {
                    title,
                    description: for_tracker(t, &description),
                    labels: vec![TICKETLESS_LABEL.to_string()],
                    status,
                    priority: None,
                    assignee,
                    parent: None,
                    kind: ItemKind::Ticket,
                },
            );
            match created {
                Some(item) => item.key,
                None => return,
            }
        }
    };
    t.act(
        log,
        report,
        &key,
        &format!("link {}", pr.url),
        json!({}),
        || {
            t.tracker
                .link_pr(&key, &pr.url, &pr.title)
                .map_err(|e| e.to_string())
        },
    );
}

/// The participant who receives the ticket of an App's PR (ASDLC-385C):
/// `automation.workflow_assignee` when the PR changes a workflow file and
/// the key is set, `automation.assignee` otherwise; `Some(None)` when
/// neither is set or the tracker does not know the participant (`doctor`
/// reports it), so the ticket is unassigned as before. `None` when the PR's
/// files, needed to choose, cannot be read: reported, retried next tick.
fn automation_assignee(
    t: &Tick,
    report: &mut Report,
    pr: &PullRequest,
) -> Option<Option<crate::tracker::User>> {
    let automation = &t.config.automation;
    let files = if automation.workflow_assignee.is_some() {
        match t.github.pull_files(&t.repo, pr.number) {
            Ok(f) => f,
            Err(e) => {
                t.unreadable(
                    report,
                    &format!("pr#{}", pr.number),
                    format!("the PR's files: {e}"),
                );
                return None;
            }
        }
    } else {
        Vec::new()
    };
    Some(
        automation
            .assignee_for(&files)
            .and_then(|name| t.tracker.user(name).ok()),
    )
}

/// The assignee hint of an angle, when the tracker knows the person.
fn hint(t: &Tick, angles: &[crate::config::Angle], angle: &str) -> Option<crate::tracker::User> {
    let name = angles.iter().find(|a| a.key == angle)?.assignee.as_ref()?;
    t.tracker.user(name).ok()
}

/// The consolidation item of a round is blocked by every angle sub-item of
/// the round (BR-ASDLC-018; a release candidate's too, BR-ASDLC-020),
/// through the tracker's own `blocks` relation, which dispatchers respect;
/// it stops blocking when the angle item is resolved. A relation already there is not written again. `false` when a
/// relation could not be read or written: reported, retried at the next tick.
pub fn block_consolidation(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    consolidation: &str,
    angles: &[String],
) -> bool {
    if angles.is_empty() {
        return true;
    }
    let present: Vec<String> = match t.tracker.relations(consolidation) {
        Ok(r) if r.cut => {
            t.unreadable(
                report,
                consolidation,
                "the relation list is cut: whether its angles block it cannot be told",
            );
            return false;
        }
        Ok(r) => r.blocked_by.into_iter().map(|r| r.other).collect(),
        Err(e) => {
            t.unreadable(report, consolidation, format!("relations: {e}"));
            return false;
        }
    };
    let mut all = true;
    for angle in angles {
        if present.iter().any(|p| p.eq_ignore_ascii_case(angle)) {
            continue;
        }
        let mut blockers_of = |x: &str| -> Result<Vec<String>, String> {
            t.tracker
                .relations(x)
                .map(|r| r.blocked_by.into_iter().map(|r| r.other).collect())
                .map_err(|e| e.to_string())
        };
        if let Err(e) = findings::may_block(angle, consolidation, &mut blockers_of) {
            t.unreadable(
                report,
                angle,
                format!("{angle} cannot block {consolidation}: {e}"),
            );
            all = false;
            continue;
        }
        all &= t
            .act(
                log,
                report,
                angle,
                &format!("relate Blocks {consolidation}"),
                json!({"consolidation": consolidation}),
                || {
                    t.tracker
                        .relate(angle, consolidation, RelationKind::Blocks)
                        .map_err(|e| e.to_string())
                },
            )
            .is_some();
    }
    all
}

/// Every open round of this PR (its consolidation item not resolved) gets
/// the relations it lacks: a round opened before them, or one whose
/// relation failed, is repaired.
fn repair_rounds(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: &PullRequest,
    children: &[Item],
) {
    let prefix = format!("{}@", pr.url);
    for child in children {
        let Some(BridgeItem::Consolidation { scope }) =
            texts::bridge_item(&child.description, child.parent.as_deref())
        else {
            continue;
        };
        if !scope.starts_with(&prefix) || child.state.is_resolved() {
            continue;
        }
        let angles: Vec<String> = children
            .iter()
            .filter(|c| {
                matches!(
                    texts::bridge_item(&c.description, c.parent.as_deref()),
                    Some(BridgeItem::Angle { scope: s, .. }) if s == scope
                )
            })
            .map(|c| c.key.clone())
            .collect();
        block_consolidation(t, log, report, &child.key, &angles);
    }
}

/// The ticket of a PR waiting for its angle reviews is blocked by them
/// (rule L3HU): `want`, the open angle sub-items of the PR's current round,
/// block the ticket through their implementation, so that no agent is served
/// the ticket while the review is pending; the block frees itself once the
/// angle item is resolved. Every other block of the ticket by an angle
/// sub-item of this PR (a superseded round, an angle done, a ticket sent back
/// to its implementer with `want` empty) is removed, so that no relation is
/// left behind. A block already there, whatever its kind, is kept as it is.
/// Only on a tracker that keeps implementation blocks. `false` when a
/// relation could not be read or written: reported, retried at the next tick.
fn block_ticket(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    ticket: &str,
    pr: &PullRequest,
    want: &[String],
) -> bool {
    if !t.tracker.implementation_blocks() {
        return true;
    }
    let prefix = format!("{}@", pr.url);
    let angles: Vec<String> = match t.tracker.children(ticket) {
        Ok(children) => children
            .iter()
            .filter(|c| {
                matches!(
                    texts::bridge_item(&c.description, c.parent.as_deref()),
                    Some(BridgeItem::Angle { scope, .. }) if scope.starts_with(&prefix)
                )
            })
            .map(|c| c.key.clone())
            .collect(),
        Err(e) => {
            t.unreadable(report, ticket, format!("the ticket's children: {e}"));
            return false;
        }
    };
    let relations = match t.tracker.relations(ticket) {
        Ok(r) if r.cut => {
            t.unreadable(
                report,
                ticket,
                "the relation list is cut: whether its angle reviews block it cannot be told",
            );
            return false;
        }
        Ok(r) => r,
        Err(e) => {
            t.unreadable(report, ticket, format!("relations: {e}"));
            return false;
        }
    };
    let is = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let mut all = true;
    // A tracker may list an implementation block among `blocked_by` too
    // (Livela, ASDLC-QFSB): it is removed once, through its `blocked_by`
    // entry, the one such a tracker removes.
    let mut removed: Vec<&str> = Vec::new();
    for r in relations.blocked_by.iter().chain(
        relations
            .blocked_by_implementation
            .iter()
            .filter(|i| !relations.blocked_by.iter().any(|b| is(&b.other, &i.other))),
    ) {
        let stale = angles.iter().any(|a| is(a, &r.other)) && !want.iter().any(|w| is(w, &r.other));
        if !stale || removed.contains(&r.id.as_str()) {
            continue;
        }
        removed.push(&r.id);
        all &= t
            .act(
                log,
                report,
                ticket,
                &format!(
                    "remove the block of {} (its angle review no longer waits)",
                    r.other
                ),
                json!({"angle": r.other, "pr": pr.url}),
                || t.tracker.unrelate(&r.id).map_err(|e| e.to_string()),
            )
            .is_some();
    }
    for angle in want {
        if relations
            .blocked_by
            .iter()
            .chain(&relations.blocked_by_implementation)
            .any(|r| is(&r.other, angle))
        {
            continue;
        }
        let mut blockers_of = |x: &str| -> Result<Vec<String>, String> {
            t.tracker
                .relations(x)
                .map(|r| {
                    r.blocked_by
                        .into_iter()
                        .chain(r.blocked_by_implementation)
                        .map(|r| r.other)
                        .collect()
                })
                .map_err(|e| e.to_string())
        };
        if let Err(e) = findings::may_block(angle, ticket, &mut blockers_of) {
            t.unreadable(report, angle, format!("{angle} cannot block {ticket}: {e}"));
            all = false;
            continue;
        }
        all &= t
            .act(
                log,
                report,
                angle,
                &format!("relate BlocksImplementation {ticket}"),
                json!({"ticket": ticket, "pr": pr.url}),
                || {
                    t.tracker
                        .relate(angle, ticket, RelationKind::BlocksImplementation)
                        .map_err(|e| e.to_string())
                },
            )
            .is_some();
    }
    all
}

/// The angle sub-items of this PR's round still open (BR-ASDLC-018): the
/// round at the PR's head when there is one, otherwise every round of the
/// PR (fail closed). Each angle's agent closes its own once its review is
/// published (ASDLC-WMTX); the bridge never does before the PR resolves.
fn angles_open(children: &[Item], pr: &PullRequest) -> Vec<String> {
    let prefix = format!("{}@", pr.url);
    let head = texts::round_scope(&pr.url, &pr.head_sha);
    let angles: Vec<(&Item, String)> = children
        .iter()
        .filter_map(
            |c| match texts::bridge_item(&c.description, c.parent.as_deref()) {
                Some(BridgeItem::Angle { scope, .. }) if scope.starts_with(&prefix) => {
                    Some((c, scope))
                }
                _ => None,
            },
        )
        .collect();
    let at_head = angles.iter().any(|(_, s)| *s == head);
    angles
        .into_iter()
        .filter(|(_, s)| !at_head || *s == head)
        .filter(|(c, _)| !c.state.is_resolved())
        .map(|(c, _)| c.key.clone())
        .collect()
}

/// Of the PR's round `scopes`, the round opened last: its round comment is
/// the latest of the PR's the bridge wrote on the ticket.
fn latest_round<'a>(
    comments: &[Comment],
    pr: &PullRequest,
    scopes: impl Iterator<Item = &'a str>,
) -> Option<&'a str> {
    let prefix = format!("{}@", pr.url);
    scopes
        .filter_map(|scope| {
            let head = scope.strip_prefix(&prefix)?;
            let marker = texts::marker("review-round", &[("pr", &pr.url), ("head", head)]);
            comments
                .iter()
                .rposition(|x| x.by_bridge && texts::has_marker(&x.body, &marker))
                .map(|at| (at, scope))
        })
        .max_by_key(|(at, _)| *at)
        .map(|(_, scope)| scope)
}

/// The keys of the angle sub-items of the PR's current review round: the
/// round at its head when it has one, else the round opened last
/// ([`latest_round`]).
fn current_round_angles(
    t: &Tick,
    ticket: &str,
    children: &[Item],
    pr: &PullRequest,
) -> Result<Vec<String>, String> {
    let prefix = format!("{}@", pr.url);
    let angles: Vec<(&Item, String)> = children
        .iter()
        .filter_map(
            |c| match texts::bridge_item(&c.description, c.parent.as_deref()) {
                Some(BridgeItem::Angle { scope, .. }) if scope.starts_with(&prefix) => {
                    Some((c, scope))
                }
                _ => None,
            },
        )
        .collect();
    if angles.is_empty() {
        return Ok(Vec::new());
    }
    let at_head = texts::round_scope(&pr.url, &pr.head_sha);
    let scope = if angles.iter().any(|(_, s)| *s == at_head) {
        at_head
    } else {
        let comments = t
            .tracker
            .comments(ticket)
            .map_err(|e| format!("the ticket's comments: {e}"))?;
        match latest_round(&comments, pr, angles.iter().map(|(_, s)| s.as_str())) {
            Some(scope) => scope.to_string(),
            None => return Ok(Vec::new()),
        }
    };
    Ok(angles
        .into_iter()
        .filter(|(_, s)| *s == scope)
        .map(|(c, _)| c.key.clone())
        .collect())
}

/// The coordinators whose word counts on this PR In Review: all of them,
/// but a login whose request for changes on an older head its own angle
/// review of the current round withdrew since ([`review::withdrawn_requests`]).
/// That request is then judged as any reviewer's beside the coordinators
/// (spec 04 §6): an App's is dismissed under the approval at the head, a
/// person's holds the PR. `None` when the round could not be read.
fn counted_coordinators(
    t: &Tick,
    report: &mut Report,
    object: &str,
    pr: &PullRequest,
    ticket: &str,
    children: Option<&[Item]>,
) -> Option<Vec<String>> {
    let mut coordinators = t.config.review.coordinators.clone();
    // The owner is the last resort only when the PR author is the sole
    // agent coordinator; an independent agent keeps the normal approval set.
    let author_trap = pr.author.as_ref().is_some_and(|a| {
        coordinators.iter().any(|c| same_login(c, &a.login))
            && coordinators
                .iter()
                .filter(|c| crate::github::login_key(c).ends_with("[bot]"))
                .all(|c| same_login(c, &a.login))
    });
    if author_trap {
        if let Some(owner) = &t.config.owner.github_login {
            if !pr
                .author
                .as_ref()
                .is_some_and(|a| same_login(owner, &a.login))
                && !crate::github::login_key(owner).ends_with("[bot]")
                && !coordinators.iter().any(|c| same_login(c, owner))
            {
                coordinators.push(owner.clone());
            }
        }
    }
    let older = review::latest_stateful(&pr.reviews).into_iter().any(|r| {
        r.state.eq_ignore_ascii_case("CHANGES_REQUESTED")
            && r.commit_sha.as_deref() != Some(pr.head_sha.as_str())
            && r.author
                .as_deref()
                .is_some_and(|l| coordinators.iter().any(|c| same_login(c, l)))
    });
    let Some(children) = children.filter(|_| older) else {
        return Some(coordinators.clone());
    };
    let keys = match current_round_angles(t, ticket, children, pr) {
        Ok(keys) => keys,
        Err(e) => {
            t.unreadable(report, object, e);
            return None;
        }
    };
    let withdrawn = review::withdrawn_requests(&pr.reviews, &coordinators, &pr.head_sha, &keys);
    Some(
        coordinators
            .iter()
            .filter(|c| !withdrawn.iter().any(|w| same_login(c, w)))
            .cloned()
            .collect(),
    )
}

/// Whether a held PR has someone served to handle it.
enum Served {
    /// An item of the PR's rounds is open, or was served again now.
    Yes,
    /// Nobody can be served: why.
    No(String),
    /// A read or a write failed: reported, retried at the next tick.
    Unknown,
}

/// The PR's current round consolidation item served again (ASDLC-WMTX):
/// its coordinator closes it once its review is submitted, so a PR still
/// held at its head (no approval there, a request for changes from an
/// older head, a review thread left open) with no consolidation item of its
/// own open gets the latest round's back to Ready, once per head, with a
/// comment saying why (`held`). The latest round is the one whose round
/// comment the bridge wrote last on the ticket; a canceled item is never
/// reopened. When nobody can be served, the caller says so
/// ([`super::stranded_review`], ASDLC-7YSN).
fn serve_consolidation(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: &PullRequest,
    ticket: &str,
    children: &[Item],
    held: &str,
) -> Served {
    let prefix = format!("{}@", pr.url);
    let ours: Vec<(&Item, String)> = children
        .iter()
        .filter_map(
            |c| match texts::bridge_item(&c.description, c.parent.as_deref()) {
                Some(BridgeItem::Consolidation { scope }) if scope.starts_with(&prefix) => {
                    Some((c, scope))
                }
                _ => None,
            },
        )
        .collect();
    if ours.iter().any(|(c, _)| !c.state.is_resolved()) {
        return Served::Yes;
    }
    if ours.is_empty() {
        return Served::No("no review round of this PR has a consolidation item".to_string());
    }
    let comments = match t.tracker.comments(ticket) {
        Ok(c) => c,
        Err(e) => {
            t.unreadable(report, ticket, format!("the ticket's comments: {e}"));
            return Served::Unknown;
        }
    };
    let latest = latest_round(&comments, pr, ours.iter().map(|(_, s)| s.as_str()))
        .and_then(|scope| ours.iter().find(|(_, s)| s == scope).map(|(c, _)| *c));
    let Some(item) = latest else {
        return Served::No(
            "the latest review round of this PR could not be found on the ticket".to_string(),
        );
    };
    if item.state.status != Some(Status::Done) {
        return Served::No(format!(
            "its consolidation item {} is canceled, and a canceled item is never reopened",
            item.key
        ));
    }
    let head = texts::short(&pr.head_sha);
    let marker = texts::marker("consolidation-reopened", &[("pr", &pr.url), ("head", head)]);
    match tracker_said(t, &item.key, &marker) {
        Ok(true) => {
            return Served::No(format!(
                "its consolidation item {} was already served again at `{head}` and closed while the PR is still held",
                item.key
            ));
        }
        Ok(false) => {}
        Err(e) => {
            t.unreadable(report, &item.key, e);
            return Served::Unknown;
        }
    }
    let body = for_tracker(
        t,
        &format!(
            "{} is held at `{head}`: {held}. This item is closed: the bridge serves it again. Re-check \
             the open review threads at this head, resolve the ones the head fixes, then approve the \
             current head, or request changes (`docs/agents/consolidate.md`).\n\n{marker}",
            pr.url
        ),
    );
    let reopened = t.act(
        log,
        report,
        &item.key,
        "status Ready (held at the head)",
        json!({"pr": pr.url, "head": pr.head_sha}),
        || {
            t.tracker
                .set_status(&item.key, Status::Ready, None)
                .map_err(|e| e.to_string())
        },
    );
    if reopened.is_none() {
        return Served::Unknown;
    }
    t.act(
        log,
        report,
        &item.key,
        "comment consolidation reopened",
        json!({"pr": pr.url}),
        || {
            t.tracker
                .comment(&item.key, &body)
                .map(|_| ())
                .map_err(|e| e.to_string())
        },
    );
    Served::Yes
}

/// Serve the PR's consolidation again, or say that nobody can be
/// (ASDLC-7YSN): a held PR never waits in silence.
#[allow(clippy::too_many_arguments)]
fn serve_or_signal(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: &PullRequest,
    ticket: &str,
    children: Option<&[Item]>,
    held: &str,
) {
    let Some(children) = children else {
        return;
    };
    if let Served::No(why) = serve_consolidation(t, log, report, pr, ticket, children, held) {
        super::stranded_review::signal(t, log, report, pr, ticket, held, &why);
    }
}

/// Whether a text names an item key as a whole word.
pub fn names(text: &str, key: &str) -> bool {
    text.match_indices(key).any(|(i, _)| {
        let before = text[..i].chars().next_back();
        let after = text[i + key.len()..].chars().next();
        let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '-' || c == '_');
        !word(before) && !word(after)
    })
}

/// Refresh only a failed head which does not contain the current base.
/// The ancestry check is the retry boundary: after the refresh, another red
/// CI is returned rather than re-running unchanged code forever.
#[allow(clippy::too_many_arguments)]
fn refresh_or_return(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: &PullRequest,
    ticket: &Item,
    status: Option<Status>,
    open: &OpenPrs,
) {
    use crate::github::CompareStatus;
    let base = match t.github.commit(&t.repo, &pr.base_ref) {
        Ok(c) => c.sha,
        Err(e) => {
            t.unreadable(report, &pr.url, e);
            return;
        }
    };
    let comparison = match t.github.compare_status(&t.repo, &base, &pr.head_sha) {
        Ok(c) => c,
        Err(e) => {
            t.unreadable(report, &pr.url, e);
            return;
        }
    };
    if matches!(comparison, CompareStatus::Identical | CompareStatus::Ahead) {
        hand_back(
            t,
            log,
            report,
            pr,
            ticket,
            status,
            open,
            ReturnReason::Checks,
        );
        return;
    }
    let fields = [("head", pr.head_sha.as_str()), ("base", base.as_str())];
    let marker = texts::marker("ci-refresh", &fields);
    match pr_said(t, pr.number, &marker) {
        Ok(true) => {
            t.wait(
                report,
                pr,
                "base refresh accepted; waiting for GitHub to publish the new head and its CI",
            );
            return;
        }
        Err(e) => {
            t.unreadable(report, &pr.url, e);
            return;
        }
        Ok(false) => {}
    }
    // Bound automatic retries even when the base keeps moving underneath a
    // permanently broken PR. Only the bridge's own accepted-refresh markers count.
    let comments = match t.github.issue_comments(&t.repo, pr.number) {
        Ok(c) => c,
        Err(e) => {
            t.unreadable(report, &pr.url, e);
            return;
        }
    };
    let attempts = comments
        .iter()
        .filter(|c| {
            c.author
                .as_ref()
                .is_some_and(|a| a.login.eq_ignore_ascii_case(&t.github_login))
                && c.body.contains("<!-- spl-asdlc:ci-refresh ")
        })
        .count();
    if attempts >= 3 {
        hand_back(
            t,
            log,
            report,
            pr,
            ticket,
            status,
            open,
            ReturnReason::RefreshLimit,
        );
        return;
    }
    let object = format!("pr#{}", pr.number);
    if super::backoff::act(
        t,
        log,
        report,
        &object,
        "refresh failed CI",
        json!({"head": pr.head_sha, "base": base}),
        &super::backoff::Gate::pr("update branch", pr).of_ticket(&ticket.key),
        pr,
        || t.github.update_branch(&t.repo, pr.number, &pr.head_sha),
    )
    .is_some()
    {
        say_once(
            t,
            log,
            report,
            pr,
            "ci-refresh",
            &fields,
            &format!(
                "CI failed at `{}`. Merging `{}` (`{base}`) into this branch once; its push starts CI again. If the refreshed head still fails, the PR returns to draft for its implementer.",
                pr.head_sha, pr.base_ref
            ),
        );
        t.wait(
            report,
            pr,
            "failed CI: base refresh requested; waiting for the new head's CI",
        );
    }
}

/// Missing own boxes and lines linked to unfinished children. Only actual
/// markdown links count, so a mention of a child in prose is not work.
pub(super) fn ready_missing(t: &Tick, ticket: &Item) -> Result<Vec<String>, String> {
    use crate::method::markdown;
    let post = markdown::sections(&ticket.description, contract::is_post_deploy_heading);
    let children = t.tracker.children(&ticket.key).map_err(|e| e.to_string())?;
    let boxes = markdown::checkboxes(&ticket.description);
    let mut missing = Vec::new();
    for (n, line) in markdown::without_fences(&ticket.description)
        .iter()
        .enumerate()
    {
        if post.iter().any(|s| n >= s.start && n < s.end) {
            continue;
        }
        let unchecked = boxes.iter().any(|b| b.line_no == n && !b.checked);
        let unfinished_link = children.iter().any(|c| {
            !c.state.status.is_some_and(Status::is_resolved)
                && [c.url.as_str(), c.key.as_str(), c.id.as_str()]
                    .iter()
                    .any(|target| !target.is_empty() && line.contains(&format!("]({target})")))
        });
        if unchecked || unfinished_link {
            missing.push(line.clone());
        }
    }
    Ok(missing)
}

enum ReturnReason {
    Conflict,
    Checks,
    RefreshLimit,
    /// Ticket boxes left unchecked.
    Contract(String),
    /// The business-rule guard's refusal: a rule file to add or a cited id
    /// to fix (ASDLC-PPSS).
    BusinessRules(String),
}

impl ReturnReason {
    /// A return the ticket's own work explains: the ticket goes back In
    /// Progress whatever its other PRs, and the text says what is missing.
    fn ticket_work(&self) -> Option<(&str, &'static str)> {
        match self {
            ReturnReason::Contract(why) => Some((why, "unchecked ticket boxes")),
            ReturnReason::BusinessRules(why) => Some((why, "business-rule refusal")),
            _ => None,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn hand_back(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: &PullRequest,
    ticket: &Item,
    status: Option<Status>,
    open: &OpenPrs,
    reason: ReturnReason,
) {
    let why = if let Some((missing, _)) = reason.ticket_work() {
        missing.to_string()
    } else if matches!(reason, ReturnReason::Conflict) {
        let files = match t.github.conflict_files(&t.repo, pr) {
            Ok(f) if !f.is_empty() => f,
            Ok(_) => {
                t.wait(
                    report,
                    pr,
                    "mergeability changed during preview; waiting for fresh facts",
                );
                return;
            }
            Err(e) => {
                t.unreadable(report, &pr.url, e);
                return;
            }
        };
        format!(
            "Conflicts with `{}` in:\n\n{}\n\nMerge `{}` into this branch, resolve these files and push.",
            pr.base_ref,
            files
                .iter()
                .map(|f| format!("- `{f}`"))
                .collect::<Vec<_>>()
                .join("\n"),
            pr.base_ref
        )
    } else {
        let failures: Vec<String> = checks::failures(&pr.checks)
            .iter()
            .map(|c| match &c.details_url {
                Some(url) => format!("- [{}]({url})", c.name),
                None => format!("- `{}`", c.name),
            })
            .collect();
        format!(
            "{} Fix the failing checks:\n\n{}",
            if matches!(reason, ReturnReason::RefreshLimit) {
                "The automatic refresh limit (3) was reached. Merge the latest base locally while fixing this PR."
            } else {
                "CI is still red with the current base included."
            },
            failures.join("\n")
        )
    };
    let message = format!(
        "PR #{} returns to its implementer as a draft. {why}\n\nRun the local build, lint and unit tests, then mark the PR ready. CI and QA own the integration, UI and database tests.",
        pr.number
    );
    let digest = texts::digest(&why);
    let fields = [("head", pr.head_sha.as_str()), ("reason", digest.as_str())];
    let marker = texts::marker("implementation-failed", &fields);
    say_once_on_item(
        t,
        log,
        report,
        &ticket.key,
        "implementation-failed",
        &[("pr", &pr.url), ("head", &pr.head_sha), ("reason", &digest)],
        &message,
    );
    say_once(
        t,
        log,
        report,
        pr,
        "implementation-failed",
        &fields,
        &message,
    );
    // Do not hide the PR until both explanations are visible at source.
    let item_marker = texts::marker(
        "implementation-failed",
        &[("pr", &pr.url), ("head", &pr.head_sha), ("reason", &digest)],
    );
    if !t.dry_run
        && (!matches!(pr_said(t, pr.number, &marker), Ok(true))
            || !matches!(tracker_said(t, &ticket.key, &item_marker), Ok(true)))
    {
        return;
    }
    if let Some((_, label)) = reason.ticket_work() {
        if status != Some(Status::InProgress)
            && !set_state(
                t,
                log,
                report,
                &ticket.key,
                ticket,
                Status::InProgress,
                json!({"pr": pr.url, "reason": label}),
            )
        {
            return;
        }
        // Back to its implementer: no angle review holds it any more
        // (rule L3HU).
        if status == Some(Status::InReview) {
            block_ticket(t, log, report, &ticket.key, pr, &[]);
        }
    } else {
        send_back(
            t,
            log,
            report,
            pr,
            ticket,
            status,
            open,
            "implementation incomplete",
        );
    }
    if !t.dry_run
        && status == Some(Status::InReview)
        && !open_prs_of(open, &ticket.key, Some(pr.number))
            .iter()
            .any(OpenPr::in_review)
    {
        match t.tracker.get(&ticket.key) {
            Ok(i) if i.state.status == Some(Status::InProgress) => {}
            Ok(_) => return,
            Err(e) => {
                t.unreadable(report, &ticket.key, e);
                return;
            }
        }
    }
    t.act(
        log,
        report,
        &format!("pr#{}", pr.number),
        "return to draft",
        json!({"head": pr.head_sha}),
        || {
            t.github
                .draft_pull(&t.repo, pr.number)
                .map_err(|e| e.to_string())
        },
    );
    t.wait(report, pr, why);
}

/// Post `text` on the PR once per marker; returns whether it was posted now.
pub fn say_once(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: &PullRequest,
    kind: &str,
    fields: &[(&str, &str)],
    text: &str,
) -> bool {
    let object = format!("pr#{}", pr.number);
    let marker = texts::marker(kind, fields);
    match pr_said(t, pr.number, &marker) {
        Ok(true) => false,
        Ok(false) => {
            let body = format!("{text}\n\n{marker}");
            t.act(
                log,
                report,
                &object,
                &format!("comment {kind}"),
                json!({}),
                || {
                    t.github
                        .comment(&t.repo, pr.number, &body)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                },
            )
            .is_some()
        }
        Err(e) => {
            t.unreadable(report, &object, format!("the PR's comments: {e}"));
            false
        }
    }
}

/// Post `text` on the tracker item once per marker; returns whether it was
/// posted now.
pub fn say_once_on_item(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    key: &str,
    kind: &str,
    fields: &[(&str, &str)],
    text: &str,
) -> bool {
    let marker = texts::marker(kind, fields);
    match tracker_said(t, key, &marker) {
        Ok(true) => false,
        Ok(false) => {
            let body = for_tracker(t, &format!("{text}\n\n{marker}"));
            t.act(
                log,
                report,
                key,
                &format!("comment {kind}"),
                json!({}),
                || {
                    t.tracker
                        .comment(key, &body)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                },
            )
            .is_some()
        }
        Err(e) => {
            t.unreadable(report, key, format!("the item's comments: {e}"));
            false
        }
    }
}

/// Whether one of the bridge's own comments on the PR carries the marker.
pub(super) fn pr_said(t: &Tick, number: u64, marker: &str) -> Result<bool, String> {
    let comments = t
        .github
        .issue_comments(&t.repo, number)
        .map_err(|e| e.to_string())?;
    Ok(comments.iter().any(|c| {
        c.author
            .as_ref()
            .is_some_and(|a| a.login.eq_ignore_ascii_case(&t.github_login))
            && texts::has_marker(&c.body, marker)
    }))
}

/// Whether one of the bridge's own comments on the item carries the marker.
pub fn tracker_said(t: &Tick, key: &str, marker: &str) -> Result<bool, String> {
    Ok(t.tracker
        .comments(key)
        .map_err(|e| e.to_string())?
        .iter()
        .any(|c| c.by_bridge && texts::has_marker(&c.body, marker)))
}

/// A text as the tracker keeps it: markers visible where HTML comments
/// would be dropped.
pub fn for_tracker(t: &Tick, text: &str) -> String {
    if t.tracker.keeps_html_comments() {
        text.to_string()
    } else {
        texts::visible_markers(text)
    }
}

/// The item a PR names follows the ticket's cycle. A task (a step of work,
/// with no In Review nor To Deploy) is made a ticket first, its status kept,
/// so that no status write of the PR fails on it at every pass (ASDLC-JA74).
/// False while it is still a task: its type unreadable or the change
/// refused, said in the report; nothing else is written for the PR.
pub(super) fn make_ticket(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    object: &str,
    ticket: &Item,
) -> bool {
    match t.tracker.is_task(&ticket.key) {
        Ok(false) => true,
        Ok(true) => t
            .act(
                log,
                report,
                object,
                "type ticket",
                json!({"was": "task"}),
                || {
                    t.tracker
                        .make_ticket(&ticket.key)
                        .map_err(|e| e.to_string())
                },
            )
            .is_some(),
        Err(e) => {
            t.unreadable(report, &ticket.key, format!("its type: {e}"));
            false
        }
    }
}
