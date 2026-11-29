# M3RB — A merge counts toward its ticket only when it lands in the default branch or a release branch, and its record says which.

Status: Enforced

## Rule

The bridge records a PR's merge on its ticket, moves the ticket by the state rules and closes the PR's round only when the PR's base is the repository's default branch or a branch under `release.branch_prefix`. A PR merged into any other branch is left alone, whoever merged it: no `merged_pr:` record, no state written, no round closed. The record it writes carries a line `merged_into: <base>` beside `merged_pr: <url>`. A record without `merged_into:` was written by a bridge older than this rule, which did not check the base; a tracker that acts on the record may refuse it.

## Evidence

ASDLC-H3MY. A blocking security finding of a tracker release (its flag removal trusted the bridge's merge record): an agent with push could open a PR named after a ticket into a branch it created, merge it itself with no review and no check, and the bridge recorded the merge and moved the ticket on. The owner chose on 2026-11-29 to fix it in the bridge.

## Test

`tick::tests::a_pr_merged_into_a_branch_no_review_guards_moves_no_ticket_and_leaves_no_merge_record`, `tick::tests::the_merge_record_names_the_default_or_release_branch_the_pr_was_merged_into`, `method::review::tests::only_a_merge_into_the_default_or_a_release_branch_counts`, `method::texts::tests::a_merge_is_said_once_with_its_machine_fields`.
