# H6WR — A PR opened by an App merges on its own when green with no review, and otherwise goes to the participant the project names, never to no one.

Status: Enforced

## Rule

For a PR of an App of `review.ticketless_authors` linked to no ticket, the bridge opens its ticket assigned to the participant `automation.workflow_assignee` names when the PR changes a file under `.github/workflows/` and that key is set, and to the participant `automation.assignee` names otherwise. With such a participant, the ticket is created In Review, as any ticket whose PR is opened: it is never served as work while the bridge may merge the PR. Green with no review angle, the PR is merged by the bridge, which records the merge on that ticket (To Deploy). Red, or under a review angle, the ticket stays with that participant: a red head brings it back to them In Progress, a review round opens on it. When the PR's files cannot be read and the workflow key needs them, no ticket is opened before they are read. Without `automation.assignee` (or with a participant the tracker does not know), the ticket is created Ready and unassigned as before, and `doctor` warns, never blocks. Nothing here holds a merge, a release or a patch: `automation.workflow_assignee` says who receives the ticket, never that this person reads the change before it merges.

## Evidence

Owner's decision of 2026-12-14 (ASDLC-385C): on the night of 2026-12-13 to 14, Dependabot PRs' tickets, opened unassigned, were served to agents who could not handle them, for four heartbeats before a developer took them over. Owner's decision of 2026-12-26 (ASDLC-ZKBG): a green App PR that changes a workflow still merges on its own; against a compromised third-party action, this repository relies on Dependabot's seven-day cooldown (ASDLC-952U), not on a review.

## Test

`tick::tests::a_green_app_pr_with_no_review_angle_merges_on_its_own`, `tick::tests::a_red_app_pr_goes_to_the_automation_owner`, `tick::tests::an_app_pr_that_needs_a_review_keeps_the_automation_owner`, `tick::tests::an_app_pr_that_changes_a_workflow_goes_to_the_workflow_owner`, `tick::tests::an_app_pr_whose_files_cannot_be_read_waits_for_them`, `tick::tests::without_the_setting_an_app_pr_ticket_stays_ready_and_unassigned`, `doctor::tests::a_missing_automation_owner_is_a_warning_never_a_block`, `config::tests::the_automation_owners_are_optional_instance_keys` (unit test job).
