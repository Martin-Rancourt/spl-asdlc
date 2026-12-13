# T9BX — A published patch remains on a guarded branch and enters the next release.

Status: Enforced

## Rule

The publication of a patch (its release tag carries `Release-Patch-From:`) merges the patch as a merge commit, never a cherry-pick. When one other release branch is in flight, it receives the patch; several possible open cycles are refused rather than guessed. With no other cycle, the default branch receives the patch. The patch closes only once its branch is gone and its tag is on that target, so its source commit remains reachable from a guarded branch and runners can install it. An open cycle's branch moves past its candidate: that candidate gets no GO, and the next candidate is cut on the open branch (by the bridge with `auto_candidate`).

## Evidence

ASDLC-MG26: a fix in production missing from the next release would regress it at its publication. ASDLC-GYJQ: deleting the only branch that held a published patch made its attested source commit fail the runner's guarded-branch check.

## Test

`a_patch_targets_the_other_release_branch_and_never_main`, `a_patch_with_no_other_cycle_merges_to_main_and_stays_installable` (workflow tests, `tests/workflows/release_publish.rs`), `tick::release_tests::patch_cycle::a_published_patch_closes_once_merged_into_the_open_cycle_never_main`, `tick::release_tests::patch_cycle::the_patch_merged_into_the_open_cycle_cancels_its_candidate_and_cuts_the_next` (unit test job).
