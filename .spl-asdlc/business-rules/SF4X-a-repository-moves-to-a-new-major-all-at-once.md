# SF4X — A repository moves to a new major of the release process all at once.

Status: Enforced

## Rule

The bridge refuses to cut a cycle in a repository that is only partly migrated to its major: workflow callers that name an older major, or, on a tracker that holds release steps, a step PR (`qa/<candidate>/<angle>`) still open or a verdict file committed on a release branch in flight. The refusal says why, and `doctor` reports the repository as not migrated. It is the one refusal of a cut, the same as for callers still on a moving minor line (ASDLC-Z4RH, ASDLC-G5QB). From one major to the next the bridge opens no pin-update PR: the migration is the project's deliberate change (`docs/setup/migrating-to-2.md`).

## Evidence

ASDLC-7RBK, after a repository half on the old release process and half on the new refused two publications (LVL-3YH4).

## Test

`tick::release_tests::release_scenarios::a_partly_migrated_repository_is_refused_a_cut`, `doctor::tests::a_partly_migrated_repository_is_reported_not_migrated`, `tick::pin_update::tests::an_older_major_pin_refuses_the_cut_and_says_to_migrate` (unit test job).
