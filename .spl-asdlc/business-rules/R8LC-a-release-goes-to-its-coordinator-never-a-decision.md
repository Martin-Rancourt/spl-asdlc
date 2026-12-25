# R8LC — A release goes to its coordinator, and never asks the owner for a decision by default.

Status: Enforced

## Rule

Whoever leads a release is the participant `release.coordinator_assignee` names, or the owner when the project names none. They receive the release item when the bridge creates it (an item already open is never reassigned), the release item again when the candidates are exhausted, and the task of a publication that failed or never started.

- That task is one urgent item under the release item, on every tracker. The bridge raises no decision request for a publication, and withdraws the one an earlier version left open. The task closes once the release is delivered, at the latest with the closure.
- A publication whose merge back alone failed delivered the release: no task. A merge-back PR the publication opened that turns green after its close stopped waiting is merged by the bridge, as a merge commit, then replayed; a fix ticket is opened only for a conflict, a red required check or a merge GitHub refuses (M5E7).
- The configured owner may still force the GO, whoever holds the release item (HG23).

## Evidence

ASDLC-YHCF, the owner's request of 2026-12-25: a release fully published had its item in their name and a decision request open, for a merge back that waited on a busy CI. "I want no decision request, nor anything assigned to me, or it blocks the release."

## Test

`tick::release_tests::the_release_item_is_assigned_to_the_release_coordinator`, `tick::release_tests::without_a_release_coordinator_the_release_item_is_assigned_to_the_owner`, `tick::release_tests::an_escalation_creates_its_missing_label_before_adding_it`, `tick::release_tests::publication_alert::publication_alert_is_one_urgent_coordinator_task_then_done`, `tick::release_tests::publication_alert::publication_alert_a_red_merge_back_alone_is_no_publication_problem`, `tick::release_tests::publication_alert::publication_alert_an_earlier_bridges_decision_request_is_withdrawn`, `tick::release_tests::publication_alert::publication_alert_is_resolved_with_the_closure`, `tick::release_tests::merge_back::a_merge_back_that_turned_green_after_the_close_gave_up_is_merged_then_replayed`, `tick::release_tests::forced_go::the_owners_forced_go_publishes_the_candidate_with_its_trace` (unit test job).
