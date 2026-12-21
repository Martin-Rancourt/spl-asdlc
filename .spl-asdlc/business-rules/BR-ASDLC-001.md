# BR-ASDLC-001 — The repository carries no instance data.

Status: Enforced

## Rule

A release-step result names only its tracker item and candidate; author identity stays in the tracker's write metadata and never enters the repository.

No name of a product, agent, person, organisation member or installation that uses the method appears anywhere in the repository (code, docs, tests, workflows, fixtures), and no identifier of an installation does either: e-mail addresses, `/home/<user>` or `/Users/<user>` paths, 9+-digit account or chat ids, hexadecimal uids, GitHub App bot logins. Allowed: product values that hold for every install (this product's repository slug and crate name), and the names of the integrations the method supports as adapters or hosts (trackers such as Linear, Jira or Livela; runtimes such as AgentForge, Claude Code or Codex; hosts such as GitHub). The line is: an integration is named, an installation is not.

## Evidence

The method must be reusable by anyone, and publishable, without a scrub.

## Test

`scripts/check-no-instance-names.sh`: scans every tracked file for the identifier forms above, and for the words listed in the environment variable `SPL_ASDLC_FORBIDDEN_WORDS` (comma-separated; kept outside the repository, in a CI secret or a local untracked file, precisely so that the list itself never enters the repository). The product's own slug, read from `GITHUB_REPOSITORY` or the `origin` remote's GitHub URL, is removed from a hit line before the word is looked for again: the allowed slug passes, the owner name on its own does not (`tests/rule_zero.rs`). It runs in CI on every pull request (`.github/workflows/pr.yml`, job `rule-zero`). A pull request from a fork gets no secret, so no word list: the identifier forms are still checked, the words are skipped, and the skip is reported as a warning annotation and in the job summary rather than failing every outside contribution (`tests/rule_zero.rs`). Zero hits, no baseline, no exemption list.

A release note never goes through a pull request: the GO commits it straight to the release branch, so this script never reads it. The bridge checks it itself before committing (`src/tick/release_note.rs`, `Approved::parse`, ASDLC-8D5N): the same identifier forms, and the same forbidden words, read from its own host's `SPL_ASDLC_FORBIDDEN_WORDS` (`docs/setup/bridge.md`) rather than a CI secret. A note that carries either is refused, named once on the note step, never quoted.
