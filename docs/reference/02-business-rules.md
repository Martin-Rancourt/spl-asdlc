# 02 — Business rules

## Invariants

1. **A business rule is a global, permanent invariant of the project.** Unlike an acceptance criterion, which lives and dies with its ticket, a rule applies to the whole current state of the application. If the existing code violates a new rule, fixing it is in scope of the ticket that introduces the rule.
2. **Rules live in the repository**, in the registry `.spl-asdlc/business-rules/`, one file per rule named `<ID>-<short-slug>.md`, such as `K7QF-green-prs-first.md`. The id is four random characters of the short-id alphabet (capital letters and the digits 2 to 9), at least one letter and one digit, so that no word written in capitals reads as an id; an id is never reused or allocated sequentially. References use the id alone; an id right after a hyphen is the end of a ticket id (`ABC-K7QF`), never a rule's. Existing `BR-<PRODUCT>-<NNN>.md` files stay readable during migration. A legacy rule renamed to a random id keeps its old id as an alias at the start of its slug, `K7QF-br-acme-073-signed-exports.md`: the registry then holds both `K7QF` and `BR-ACME-073`, so a ticket that still cites the old id finds its rule. The title names the new id only; the alias lives in the name because the guard reads only the directory's listing. The place is fixed by the method, never configured. One file per rule means two PRs that touch different rules never conflict.
3. **A rule is enforced only by a named test that runs in CI.** The rule's file names the test. A rule without a test is `Proposed`; only `Enforced` rules block. `spl-asdlc rules check` checks that each test an `Enforced` rule cites exists in the repository ("The rule file" below says how it reads them). It does not run them: that is CI's.
4. **A rule born in a ticket is promoted to the registry in the same PR.** The bridge refuses to merge a PR whose ticket states a new rule when the PR adds or changes no rule file (`.spl-asdlc/business-rules/<ID>-<slug>.md`; any other file of the directory does not count). Such a refusal, as a cited id missing from the registry, is the implementer's to fix: the PR returns to draft and the ticket to In Progress, with the refusal on both, as for an unchecked box (rule 7E4K).
5. **A rule cited by id must exist** in the registry of the product it names (a random id names none: it is the project's own registry's), read at the ref being judged: the PR head at merge time, the release tag at closure. The registry is read through the Git host, never from a working tree: the guard reads the directory's listing, and an id is registered when its file `<ID>-<slug>.md` (or a legacy `BR-<PRODUCT>-<NNN>.md`) is there. A directory absent at a ref that exists is a registry with no rule.
6. **The guard fails closed.** An unreadable registry keeps the PR waiting and, at closure, leaves the ticket in its state and reports the rule as unverified. A ticket that neither cites nor states a rule is judged without reading the registry.

   At merge time the bridge explains a refusal on both the PR and its linked ticket, identifying each PR and how to address the diagnostic. The ticket records a changed diagnostic or a cleared block once per transition; a later recurrence is reported again. A notification failure is reported without changing the merge decision; a blocked PR is retried on the next tick.
7. **Declaring the absence of a rule is explicit**: the Business rules section contains a sentence that says there is none (`None.`, `No new rule.`, `N/A`), alone or followed by a colon or a dash and the reason (`None: the layout is display only.`, `No new rule — a refactor.`, `Aucune : l'ordre reste celui du cœur.`). What follows that colon or dash is the author's reason, never read as a rule; a rule id it cites is still checked against the registry. An empty section is not a declaration. A sentence that merely begins with "No" or "None" and goes on without that colon or dash to state something is a rule (`None of the redirects may leave the public origin.`, `None but the owner may publish.`).

## The rule file

`.spl-asdlc/business-rules/<ID>-<slug>.md`, one per rule; `docs/setup/templates/business-rule.md` is an example to copy.

```markdown
# K7QF — Every exported file carries its signature.

Status: Enforced

## Rule

The detail of the invariant.

## Evidence

Why it exists; the incident or decision that created it.

## Test

The test name(s) that enforce it, as CI reports them.
```

| Part | Content |
|---|---|
| Title, the first line | `# <ID> — <the rule in one sentence>`; the id is the file's name |
| `Status:` line | `Proposed` or `Enforced` |
| `## Rule` | The invariant in detail |
| `## Evidence` | Why it exists; the incident or decision that created it |
| `## Test` (or `## Tests`) | The test name(s) that enforce it, as CI reports them |

Only the file's name registers an id; an id mentioned in another file vouches for nothing. A file may carry more sections (domain, owner decision); the parts above are the contract, and none is empty. `spl-asdlc rules check` reads every file of the directory and names each one that breaks the format by its path. There is no committed index: the directory is the register; generate a full view on demand. The reader still ignores a legacy README during migration.

`spl-asdlc rules check` reads the backticked names of each `Enforced` rule's Test section, in any language:

- A repository path (`tests/export.rs`, `apps/web/__tests__/export.test.ts`, `scripts/check.sh`) is a file: it must exist.
- A test name (`a_snake_case_name`, or a nested name `export > signs the file`) is looked for in the file named beside it, in the same paragraph or list item; a list item that names no file takes the file of the paragraph before it.
- A Rust module path (`export::tests::signs_the_file`) is looked for in the file its modules lead to (`src/export/tests.rs`, `src/export/tests/mod.rs`, `src/export.rs`, then the same under `tests/`). A `*` last segment (`export::tests::*`) only needs the file.
- A name is found when its last part (after the last `::` or ` > `) appears as written in the file.

It reports an error when a cited file is absent or a name is not in its file, and names each rule and what is absent. A name whose file cannot be located is counted as `not located`, never a failure, and any other token (a job, a task, a word) is ignored. A file that cannot be read concludes nothing: the check fails with exit code 2.

### Where the registry is checked

The registry is the CI's, never the setup's: `spl-asdlc doctor` checks the installation (configuration, workflows, rulesets, the method's version), not the rules (ASDLC-YX9K). `spl-asdlc rules check` reads the registry and every cited file at a commit of a checkout, through `git`:

- **On a PR**, the guards (`asdlc-pr-checks.yml`, `asdlc-pr-guards.yml`) run it at the head with `--base` the PR's base: the PR fails only on the errors it brings, a new rule file whose format is wrong, a cited test it removes or never adds. An error already on the base never blocks a PR, so the PR that breaks a rule is refused and its author fixes it on the spot.
- **At the release gate**, `asdlc-release-gate.yml` runs it at the candidate with no base, as its suite `business_rules`: any error, however old, blocks the release. A suite that never ran is not green.

Both read the published binary of the version the callers pin (`spl-asdlc-repository` and `spl-asdlc-version`, by default those a caller of the workflow names), its checksum verified. A pinned version that has no `rules check` only warns.

## Transverse rules of the method

The method has its own rules, which hold for every project that uses it. They are numbered `SR-<NNN>` and live in `docs/reference/02-business-rules.md` of this repository, under this heading, in the table below. The first ones, carried over from the previous implementation:

| ID | Rule |
|---|---|
| SR-001 | No secret and no personal data in code, fixtures or packaged templates. |
| SR-002 | A PR is linked to exactly one ticket; a PR without a linked ticket is never merged automatically. |
| SR-003 | PR titles follow Conventional Commits; the PR ↔ ticket link is carried by a dedicated mechanism, never by the title. |
| SR-004 | No merge bypasses the required checks. |
| SR-005 | A merged PR's branch is deleted; a release branch merged back into `main` is deleted after the merge. |
| SR-006 | A release-candidate tag is immutable once pushed: the gate judges a frozen ref. |
| SR-007 | The GO of a release is computed, never declared (or taken on themselves by a person who tags and publishes the release, spec 09). |
| SR-008 | The angles of a release QA are configured per project, never a shared constant. |
| SR-009 | A release QA has a configurable number of RC passes; when they are exhausted with blockers left, a human decides. |
| SR-010 | Every `Enforced` rule names a test that runs in CI; `spl-asdlc rules check` checks, in CI, that each test it names exists. |
| SR-011 | A skipped CI step is never read as a success, except a job the caller lists in `required-check`'s `may-skip`; the method's guards may never be listed there. |
| SR-012 | Every actor that writes to the Git host does so under its own traceable identity. |
| SR-013 | The contract of a ticket is every checkbox of its description and of its duplicates. |
| SR-014 | A ticket that can only move forward through a human is assigned to that human, with the escalation label (`release.escalation_label`) and a comment that says what is expected and to whom it returns. A question that is the owner's decision goes through the tracker's decision requests when it has them (Livela: a decision request on the item, which waits in the owner's decisions queue and out of `whats_next`, with no escalation label); a comment alone is never the question there. |
| SR-015 | A post-deploy validation is an action, not a PM decision: it happens on the ticket in Post Deploy itself, with no sub-task, and the ticket never receives an escalation label for it. |
