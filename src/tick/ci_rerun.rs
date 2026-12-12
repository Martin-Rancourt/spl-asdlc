//! A ready PR whose head has no real verification (ASDLC-GSTY).
//!
//! No job of a PR workflow runs on a draft (the owner's decision,
//! 2026-10-15): the `ready_for_review` event is what runs the checks of a PR
//! that leaves its draft. GitHub may start a single run for a push made in
//! draft followed closely by the PR marked ready, with the draft's payload:
//! every job is skipped, `required-check` included, and the event that marks
//! the PR ready runs nothing. The PR then waits for a run that never comes.
//!
//! A re-run of that run replays the same draft payload, so it skips again.
//! The bridge sends the event again instead: once per head, when nothing has
//! run for a while, it returns the PR to draft and marks it ready, and says
//! so on the PR. The checks then run as for any PR marked ready.

use serde_json::json;

use crate::action_log::ActionLog;
use crate::github::{PullRequest, Timestamp};
use crate::method::checks::{self, CheckState};
use crate::method::texts;

use super::merge::{pr_said, say_once};
use super::{Report, Tick};

/// How long a head must have been quiet (no PR update, no check started)
/// before the bridge reads its missing checks as lost rather than late.
pub const QUIET_SECONDS: i64 = 300;

/// Why the head of a ready PR has no real verification, when nothing runs
/// on it and nothing happened to it for `QUIET_SECONDS`: its required check
/// was skipped, no check reported at all, or a required check never
/// reported. `None` when its checks are running, late, or not lost, and
/// when GitHub gave no time to judge the head quiet by.
pub fn lost(
    pr: &PullRequest,
    required: &std::collections::BTreeSet<String>,
    ci: &CheckState,
    now: Timestamp,
) -> Option<String> {
    if pr.draft || !checks::running(&pr.checks).is_empty() {
        return None;
    }
    let why = match ci {
        CheckState::None => "no check reported".to_string(),
        CheckState::Pending => {
            let missing = checks::missing_required(&pr.checks, required);
            if let Some(name) = checks::skipped_required(&pr.checks, required) {
                format!("the required check `{name}` was skipped")
            } else if !missing.is_empty() {
                format!("required checks have not reported: {}", missing.join(", "))
            } else {
                return None;
            }
        }
        _ => return None,
    };
    let last = pr
        .checks
        .iter()
        .filter_map(|c| c.started_at)
        .chain(pr.updated_at)
        .max();
    // No time at all says nothing about how long the head has been quiet.
    match last {
        Some(at) if (now.0 - at.0).whole_seconds() >= QUIET_SECONDS => Some(why),
        _ => None,
    }
}

/// Run the checks of `pr` again by returning it to draft and marking it
/// ready, once per head; returns the reason the PR waits.
pub fn rerun(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    pr: &PullRequest,
    why: &str,
) -> String {
    let head = texts::short(&pr.head_sha);
    let object = format!("pr#{}", pr.number);
    let done = texts::marker("ci-rerun", &[("head", &pr.head_sha)]);
    match pr_said(t, pr.number, &done) {
        Ok(true) => {
            say_once(
                t,
                log,
                report,
                pr,
                "ci-rerun-stuck",
                &[("head", &pr.head_sha)],
                &format!(
                    "The bridge ran this PR's checks again once at {head}, by returning it to \
                     draft and marking it ready, and still finds that {why} with no check \
                     running. Check that the PR workflow runs on `ready_for_review` and that \
                     its runner is up, then push or mark the PR ready again."
                ),
            );
            return format!(
                "{why} at {head}, even after the bridge ran its checks again: a person checks the PR workflow"
            );
        }
        Ok(false) => {}
        Err(e) => {
            t.unreadable(report, &object, format!("the PR's comments: {e}"));
            return format!("{why} at {head}");
        }
    }
    let inputs = json!({"head": pr.head_sha, "why": why});
    if t.act(
        log,
        report,
        &object,
        "return to draft to run CI again",
        inputs.clone(),
        || {
            t.github
                .draft_pull(&t.repo, pr.number)
                .map_err(|e| e.to_string())
        },
    )
    .is_none()
    {
        return format!(
            "{why} at {head}: the bridge could not return it to draft to run its checks again"
        );
    }
    if t.act(
        log,
        report,
        &object,
        "mark ready to run CI again",
        inputs,
        || {
            t.github
                .ready_pull(&t.repo, pr.number)
                .map_err(|e| e.to_string())
        },
    )
    .is_none()
    {
        say_once(
            t,
            log,
            report,
            pr,
            "ci-rerun-failed",
            &[("head", &pr.head_sha)],
            &format!(
                "The bridge returned this PR to draft to run its checks again at {head}, \
                 because {why} with no check running, but it could not mark the PR ready. \
                 Mark it ready to bring it back into the flow."
            ),
        );
        return format!(
            "{why} at {head}: the bridge returned it to draft and could not mark it ready"
        );
    }
    say_once(
        t,
        log,
        report,
        pr,
        "ci-rerun",
        &[("head", &pr.head_sha)],
        &format!(
            "At {head}, {why}, and no check is running: the event that marked this PR ready \
             did not run its checks. The bridge returned the PR to draft and marked it ready \
             again, once at this head, so that GitHub runs its workflows."
        ),
    );
    format!("{why} at {head}: the bridge ran its checks again")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::{CheckEntry, CheckKind};
    use std::collections::BTreeSet;

    fn at(s: &str) -> Timestamp {
        Timestamp::parse(s).unwrap()
    }

    fn check(name: &str, status: &str, conclusion: &str, started: &str) -> CheckEntry {
        CheckEntry {
            kind: CheckKind::Run,
            name: name.into(),
            workflow: Some("PR check".into()),
            status: Some(status.into()),
            conclusion: Some(conclusion.into()),
            started_at: Some(at(started)),
            details_url: None,
        }
    }

    fn pr(checks: Vec<CheckEntry>, updated: &str) -> PullRequest {
        PullRequest {
            checks,
            updated_at: Some(at(updated)),
            ..crate::github::fake::pull_request(7)
        }
    }

    fn required() -> BTreeSet<String> {
        ["required-check".to_string()].into()
    }

    const T0: &str = "2026-12-11T13:15:53Z";
    const LATER: &str = "2026-12-11T16:40:00Z";
    const SOON: &str = "2026-12-11T13:17:00Z";

    #[test]
    fn a_required_check_skipped_long_ago_is_lost() {
        let p = pr(
            vec![
                check("guards", "COMPLETED", "SKIPPED", T0),
                check("required-check", "COMPLETED", "SKIPPED", T0),
            ],
            "2026-12-11T13:15:49Z",
        );
        let ci = checks::pr_state(&p, &required());
        assert_eq!(ci, CheckState::Pending);
        assert_eq!(
            lost(&p, &required(), &ci, at(LATER)).as_deref(),
            Some("the required check `required-check` was skipped")
        );
    }

    #[test]
    fn a_skip_that_just_happened_is_not_lost_yet() {
        let p = pr(
            vec![check("required-check", "COMPLETED", "SKIPPED", T0)],
            "2026-12-11T13:15:49Z",
        );
        let ci = checks::pr_state(&p, &required());
        assert_eq!(lost(&p, &required(), &ci, at(SOON)), None);
    }

    #[test]
    fn a_running_check_is_never_lost() {
        let p = pr(
            vec![
                check("required-check", "COMPLETED", "SKIPPED", T0),
                check("test", "IN_PROGRESS", "", T0),
            ],
            "2026-12-11T13:15:49Z",
        );
        let ci = checks::pr_state(&p, &required());
        assert_eq!(lost(&p, &required(), &ci, at(LATER)), None);
    }

    #[test]
    fn no_check_at_all_is_lost_once_quiet() {
        let p = pr(vec![], "2026-12-11T13:15:49Z");
        let ci = checks::pr_state(&p, &required());
        assert_eq!(ci, CheckState::None);
        assert_eq!(
            lost(&p, &required(), &ci, at(LATER)).as_deref(),
            Some("no check reported")
        );
    }

    #[test]
    fn a_missing_required_check_is_lost_once_quiet() {
        let p = pr(
            vec![check("title", "COMPLETED", "SUCCESS", T0)],
            "2026-12-11T13:15:49Z",
        );
        let ci = checks::pr_state(&p, &required());
        assert_eq!(
            lost(&p, &required(), &ci, at(LATER)).as_deref(),
            Some("required checks have not reported: required-check")
        );
    }

    #[test]
    fn a_green_or_red_head_and_a_draft_are_not_lost() {
        let green = pr(
            vec![check("required-check", "COMPLETED", "SUCCESS", T0)],
            "2026-12-11T13:15:49Z",
        );
        let ci = checks::pr_state(&green, &required());
        assert_eq!(lost(&green, &required(), &ci, at(LATER)), None);
        let red = pr(
            vec![check("required-check", "COMPLETED", "FAILURE", T0)],
            "2026-12-11T13:15:49Z",
        );
        let ci = checks::pr_state(&red, &required());
        assert_eq!(lost(&red, &required(), &ci, at(LATER)), None);
        let mut draft = pr(
            vec![check("required-check", "COMPLETED", "SKIPPED", T0)],
            "2026-12-11T13:15:49Z",
        );
        draft.draft = true;
        let ci = checks::pr_state(&draft, &required());
        assert_eq!(lost(&draft, &required(), &ci, at(LATER)), None);
    }
}
