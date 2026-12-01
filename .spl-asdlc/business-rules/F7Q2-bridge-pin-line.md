# F7Q2 — Bridge and workflow pin share a minor line

Status: Enforced

## Rule

The workflow callers of every repository served by a bridge pin the bridge's minor line. The bridge opens the normal pin-update ticket and pull request when they lag, and no release cycle is cut until that pull request is merged.

## Evidence

ASDLC-Z4RH: a bridge updated to a newer minor while its served repositories kept older workflow callers, so their release candidates ran a method incompatible with the bridge.

## Test

`tick::pin_update::tests::a_lagging_method_pin_is_rewritten_and_holds_release_cuts` (unit test job).
