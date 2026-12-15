# L7BG — A break-glass patch carries only the named commits, all merged, leaves only on an explicit go, and publishes nothing unless every step before the release tag succeeded.

Status: Enforced

## Rule

When the bridge cannot ship its own fix, `spl-asdlc release patch --break-glass` prepares the patch in a checkout: a release branch from the tag in production, and on it only the commits the person named, cherry-picked with `-x` in the order the default branch took them, then the patch version, its notes and the project's tests. Each named commit must be on the remote's default branch and not already in production; any other commit refuses the whole patch before any branch is made. Without `--publish` the command pushes nothing and creates no tag: it stops before the tag and prints the exact commands of the go. `--publish` is the go, given by whoever runs the command (a person, or an agent the owner sent): the command then runs it in a fixed order, the rulesets of the release branch read first (a rule the identity cannot bypass refuses before any push), the release branch pushed, a candidate tagged and pushed on the release commit, its gate waited for green, and only then the release tag and the GitHub release. Any refusal stops before the release tag: nothing is ever half published.

## Evidence

ASDLC-KEUY: on 2026-11-26 the bridge (in the Livela runner) was down and its fix shipped by a break-glass done by hand in about forty minutes. Only the fix left, nothing unpublished from the default branch, and the tag waited for an explicit go from the owner. The command keeps both properties and does the rest.

ASDLC-9J6P: on 2026-12-15 the go of v2.2.1, replayed as printed shell commands, met a ruleset that refused the release branch; the next commands still tagged and published, the publication failed for want of the branch and then of a candidate, and the owner had to step in. The go is now the command's own, ordered so that a refusal publishes nothing, and it tags the candidate the publication requires.

## Test

`break_glass::tests::v0_28_1_replayed_a_patch_branch_ready_tests_green_and_no_tag`, `break_glass::tests::a_commit_not_merged_into_the_default_branch_is_refused_and_nothing_changes`, `break_glass::tests::a_commit_only_local_is_not_merged_and_is_refused`, `break_glass::tests::a_commit_already_in_production_is_refused`, `break_glass::tests::the_go_publishes_branch_candidate_then_release_once_the_gate_is_green`, `break_glass::tests::a_ruleset_the_launcher_cannot_bypass_refuses_the_go_before_any_push`, `break_glass::tests::a_release_branch_refused_by_the_remote_stops_before_any_tag`, `break_glass::tests::a_red_gate_stops_before_the_release_tag_and_says_how_to_finish` (unit test job).
