# Migrating a repository to SPL-ASDLC 2

SPL-ASDLC 2 runs the release cycle from the tracker: the QA angles, the coordinator's verdict and the release note are steps of the release item, with their results in the tracker (ASDLC-RM8S). At the GO the bridge commits the approved release note on the release branch, then tags that commit and publishes the release (ASDLC-7RBK). No branch, PR or committed file carries a step any more: no angle PR, no verdict file, no release-note PR.

A repository moves to version 2 all at once. A repository whose workflows name an older major, or that still holds a step PR or a committed verdict file of a running cycle, is **not migrated**: `spl-asdlc doctor` reports it (`embedded version` or `release migration`), and the bridge refuses to cut a cycle there and says why. The refusal is the one the bridge already gives while a repository's pin lags its minor line (ASDLC-Z4RH): one refusal, whatever the reason.

## What changes

- **The release note.** The writer writes the note in the result of the step « Write the release note of <product> <version> » (one per release, opened with the first candidate's angles), as `{"en": "…", "fr": "…"}`, both texts non-empty; the reviewer, when one is configured, approves it in the review step. At the GO the bridge replaces the version's section of the CHANGELOG, and the version's file under `release.changelog_dir` when it is set, by the approved note under the same heading, in **one commit** on the release branch (`chore(release): the release note of vX.Y.Z`), then tags that commit. A pass that finds the note already committed tags it without a second commit. A release branch that moved since the candidate by anything else is never tagged on its tip: the next candidate is.
- **The QA angles and the verdict.** Each angle writes its report, and the coordinator its verdict, in the result of its step. No `qa/<candidate>/<angle>` branch, no PR, no file under `release.record`. A verdict counts only when written after every angle report it judged: a report written again after it holds the GO until the coordinator writes the verdict again, and the consolidation step says so once and goes back to In Progress (ASDLC-JJZR).
- **No automatic pin update across majors.** Within a major, updates of an exact pin arrive by Dependabot, and the bridge's pin-update PR only moves callers still on a moving minor line to its exact release. From one major to the next it opens none: the migration is a deliberate change.

## How to migrate

1. Finish the cycle in flight on the old process, or abandon it (`spl-asdlc release abandon`): no step PR stays open, no verdict file of a running cycle stays on a release branch.
2. In one PR of the project, move every workflow caller of the method to `@v2.0` (the `uses:` lines and their `spl-asdlc-version:` inputs), with `.spl-asdlc/process.md` of version 2.
3. Update the bridge's host to a version 2 of the bridge.
4. Run `spl-asdlc doctor`: `embedded version` and `release migration` are `ok`. The next cut is accepted.
