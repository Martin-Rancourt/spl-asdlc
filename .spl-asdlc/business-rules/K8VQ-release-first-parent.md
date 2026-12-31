# K8VQ — A release embarks the PRs on its own line

Status: Enforced

## Rule

From the candidate back to the previous release (or the root for a first
release), only first-parent commits identify PRs for the release's tickets.
A merge importing another history contributes its own PR. No commit reachable
only through a secondary parent costs a PR lookup. Patch cherry-picks retain
the default-branch and full-range checks on their source (ASDLC-SK34).

## Evidence

ASDLC-VXD7: importing 2,000 commits would spend 2,000 extra GitHub requests
each time the bridge identified the tickets of a candidate.

## Test

`tick::release_tests::a_merge_importing_two_thousand_commits_costs_one_pull_lookup`,
`tick::release_tests::a_merge_back_keeps_the_earlier_squash_and_the_later_cut_in_order`
(unit test job).
