# F7Q2 — Method updates are explicit pull requests

Status: Enforced

## Rule

Every method caller pins one immutable full release (`vX.Y.Z`) or full commit SHA. A PR guard refuses moving tags and branches. Dependabot's GitHub Actions updater proposes newer releases through the project's normal pull-request process; the bridge does not silently advance a caller or move a version tag. On a Dependabot PR that moves the pin, the bridge writes only what Dependabot cannot: the process page of the new version and the `spl-asdlc-version` input that named the old one. Its own pin PR remains only for a caller still on a moving minor line (`vX.Y`), which it moves to its exact release: Dependabot keeps a ref's precision and never makes it exact.

## Evidence

ASDLC-Z4RH: a bridge updated to a newer minor while its served repositories kept older workflow callers, so their release candidates ran a method incompatible with the bridge.

## Test

`workflows::pr_guards` and `workflows::own` (workflow test job), `setup::tests`, `tick::pin_update::tests::a_dependabot_method_update_is_completed_once`, `doctor::tests::a_partly_migrated_repository_is_reported_not_migrated` (unit test job).
