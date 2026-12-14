# H7VQ — An abandon request acts on its own release's cycle, never on another cycle in flight.

Status: Enforced

## Rule

`release abandon` abandons one cycle, the one its caller names: by its release branch (`--branch`) or by its version (`--version X.Y.Z`, the cycle whose candidate tags carry that version, among the newest cycle and the patches in flight beside it). With several cycles in flight and no cycle named, it is refused. A version that no cycle in flight carries, or that several carry, is refused before anything is written. Abandoning one cycle never deletes, merges or cancels anything of another cycle in flight.

## Evidence

ASDLC-XAU9: a tracker that knows the release to abandon but not its branch (branch names carry a stamp, not the version) could not abandon a cycle while a patch was in flight beside it; abandoning the wrong cycle is not undone.

## Test

`tick::release_tests::patch_cycle::abandoning_by_version_takes_the_patch_cycle_only`, `tick::release_tests::patch_cycle::abandoning_by_version_takes_the_open_cycle_only`, `tick::release_tests::patch_cycle::abandoning_a_version_with_no_cycle_in_flight_is_refused_and_writes_nothing`, `tick::release_tests::patch_cycle::a_single_cycle_is_abandoned_with_no_option_or_by_its_version` (unit test job).
