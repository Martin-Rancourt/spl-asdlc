# F7Q2 — Method updates are explicit pull requests

Status: Enforced

## Rule

Every method caller pins one immutable full release (`vX.Y.Z`) or full commit SHA. A PR guard refuses moving tags and branches. Dependabot's GitHub Actions updater proposes newer releases through the project's normal pull-request process; the bridge does not silently advance a caller or move a version tag.

## Evidence

ASDLC-Z4RH: a bridge updated to a newer minor while its served repositories kept older workflow callers, so their release candidates ran a method incompatible with the bridge.

## Test

`workflows::pr_guards` and `workflows::own` (workflow test job), `setup::tests` (unit test job).
