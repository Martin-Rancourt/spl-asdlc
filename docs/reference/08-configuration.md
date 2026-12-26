# 08 — Configuration

One file per repository, `.spl-asdlc/config.toml` (the method's folder at the root, `docs/method.md`), read by the bridge and validated by `spl-asdlc config check`. Everything the method leaves to the project is here; nothing here is read by CI workflows (they take explicit inputs) but by the cut: its `spl-asdlc release prepare` reads the release's shape from the checked-out file (the product's name, the release tag pattern, `release.version_files`, `release.changelog_sections`), never an identity nor an instance overlay: it accepts a file whose instance keys an overlay carries, and refuses an unknown key as always; and its release class reads the `paths` of `[[review.angles]]` at the candidate (`05-release-cycle.md`, "The range and the first release"). Every command that takes `--file` defaults it to `.spl-asdlc/config.toml`, and the cut's `config-file` input too; any other path may be given. The identities of the installation (who and where) may instead come from an instance overlay kept on the host that runs the bridge, outside the repository, so that the repository's file stays neutral (see "The instance overlay"). An invalid file, or an invalid merge of the two, stops the bridge for that repository; nothing falls back to a default shape.

## Example

The repository's file, then its instance overlay. Both are valid as written: the crate's test suite parses them and merges them. The example leaves out some optional keys; the tables under "Keys" list every key with its default. A project that keeps everything in one file writes the overlay's keys in its `.spl-asdlc/config.toml`, each in its table, and an angle's `assignee` in that angle's entry.

```toml
schema = 1

[product]
name = "acme"                          # used in tags, labels and release issue titles

[tracker]
kind = "linear"                        # "linear" | "livela"
link_fallback = "none"                 # "none" | "body-url"
no_deploy_label = "no-deploy"          # a ticket with nothing to deploy: Done at its merge

[release]
candidate_tag = "acme-v{version}-rc.{rc}"
release_tag = "acme-v{version}"
branch_prefix = "release/"
max_rc_passes = 2
later_passes = "full"                  # "full" | "gate-and-coordinator"
go_policy = "computed"                 # "computed" | "human"
record = ".spl-asdlc/qa/{candidate}/"  # where angle reports live
bookkeeping_paths = []                  # files allowed to change after the candidate
stagnation_hours = 2
escalation_label = "blocked-by-human"
hold_label = "hold"                    # a person's label on the release issue: no GO while it is there
auto_candidate = false
cut_workflow = "release-cut.yml"
gate_workflow = "release-gate.yml"
gate_rerun_workflow = "release-gate-auto-rerun.yml"
gate_rerun_wait_minutes = 30
publish_workflow = "release-publish.yml"
# binaries_workflow = "binaries.yml"    # optional: builds and attests the binaries from the tag, `-f tag=<tag>`
build_jobs = ["binaries / build"]      # publication jobs that deploy nothing: a red one retracts the release
# changelog_sections: the defaults, one section per Conventional Commit type

[[release.version_files]]               # Cargo.toml and Cargo.lock need no entry
path = "web/package.json"
pattern = '"version": "{version}"'

[[release.version_files]]
path = "docs/version.txt"
pattern = "acme {version}"

[[release.angles]]
key = "security"
notes = ".spl-asdlc/angles/security.md" # optional project notes; the assignee is in the overlay

[[release.angles]]
key = "product"

[review]
merge_method = "squash"                # "squash" | "merge"
require_up_to_date = true
diff_size_extra_angle = 1500            # off (0) by default; above 0 it names the angle it adds
diff_size_angle = "maintainability"
ticketless_authors = ["dependabot"]    # Apps whose PRs need no ticket: the bridge opens one (spec 04 §9)
# No PR review instead (spec 04 §11): `angles = []` here and no size
# threshold; review.coordinators is then optional.

[[review.angles]]                      # "*" crosses "/": on every PR
key = "maintainability"
notes = ".spl-asdlc/angles/maintainability.md" # optional project notes, linked from the angle's sub-items
paths = ["*"]

[[review.angles]]                      # paths: on a PR that touches one, or whose ticket carries angle/security
key = "security"
paths = [".github/workflows/**", "**/auth/**", "**/migrations/**"]

[[review.angles]]                      # no paths: only on the PRs of a ticket labelled angle/design
key = "design"

[bridge]
poll_minutes = 5                       # a hint for the host: the interval is the host's
github_identity = "app"                # "app" | "token"
sweep_hours = 24
```

The instance overlay, `.spl-asdlc/config.instance.toml` on the host:

```toml
schema = 1

[product]
repository = "example-org/acme"        # <owner>/<repo> on GitHub

[owner]                                # the human of the method: escalations, human GO
tracker_user = "owner-handle"          # the owner as the tracker knows them
github_login = "owner-login"           # required when go_policy = "human"

[tracker]
team = "ABC"                           # team key (Linear) or project prefix (Livela)
service_identity = "spl-asdlc"         # the service account that writes
team_keys = ["ABC"]                    # identifier prefixes of the team's items

[release]
coordinators = ["coordinator-login"]
coordinator_assignee = "coordinator-handle" # optional: leads the releases (the release issue, its alerts) and receives each candidate's consolidation item, which commits the verdict
fix_assignee = "fixer-handle"          # optional: receives the urgent fix tickets of a red gate and of a blocking finding
# note_writer = "writer-handle"        # optional: writes each release's unified release note
# note_reviewer = "reviewer-handle"    # optional, with a writer: approves the unified release note before publication

[[release.angles]]
key = "security"                       # an angle the repository's file declares
assignee = "reviewer-handle"           # participant hint, optional

[review]
coordinators = ["coordinator-login"]
coordinator_assignee = "coordinator-handle" # optional: receives each PR round's consolidation item

[escalation]
assignee = "triage-handle"             # optional: receives a ticket the bridge cannot move on (ASDLC-W4GR)

[automation]
assignee = "developer-handle"          # optional: receives the ticket of an App's PR that is red or needs a review (ASDLC-385C)
# workflow_assignee = "workflows-handle" # optional: instead, when the PR changes a file under .github/workflows/

[[notify]]
kind = "telegram"
target = "env:SPL_ASDLC_TELEGRAM_CHAT" # a secret reference, never a value
token = "env:SPL_ASDLC_TELEGRAM_TOKEN"
events = ["release-note", "escalation", "stagnation", "stuck-pr", "blind-pass"]
```

## Rules

1. Secrets are never in the file. A channel's `target` and `token` are references `env:<VARIABLE>` (`VARIABLE`: capital letters, digits and `_`, not starting with a digit) resolved from the environment of the host that runs the bridge; a literal value there is an error. Identities (`service_identity`, logins, `github_identity`) are names, never credentials: the credentials themselves come from the host (`docs/setup/bridge.md`).
2. Tag patterns must contain `{version}` exactly once and `{rc}` exactly once for the candidate; the release tag contains `{version}` exactly once and no `{rc}`; `record` contains `{candidate}` exactly once and a version file's `pattern` `{version}` exactly once; no other placeholder is accepted. A multi-component product (a non-empty `release.components`, a `release.version_component` or a `release.gate_record`) is refused: the release cycle prepares one version per product (`05-release-cycle.md` §1, §9), and a product whose components ship their own versions is not supported yet.
3. Angle keys name branches (`qa/<candidate>/<angle>`) and files (`<angle>.json`): lower-case letters, digits and hyphens, not starting with a hyphen, unique per list. Product names follow the same shape (they appear in tags and labels). The bridge embeds in each angle sub-item the method's file of that key under `docs/agents/angles/`, at the version of spl-asdlc the project is pinned on ("Angles" below), or a line saying the method has no notes for an angle of the project's own; the project's notes (`notes`) are linked from the item, never embedded (BR-ASDLC-015).
4. `go_policy = "human"` adds the owner's approval on the release issue to the computed conditions; it never replaces them. That approval is **not implemented**: the bridge does not read it (`.spl-asdlc/open-points.md` #3), so under `human` it never reaches a GO, and a person tags and publishes the release instead (`09-requalification-and-human-gestures.md`).
5. A review angle's `paths` are globs (`*` crosses `/`, and a directory's glob covers what lies under it): the angle applies to a PR that touches one of them, and a PR whose diff cannot be read gets every angle that has paths, with a hold, until it is read (`04-pr-review.md` §3). An angle also applies to every PR of a ticket that carries its label `angle/<key>` (`04-pr-review.md` §3), whatever the PR touches; without `paths` an angle applies only so, by hand, and `paths = ["*"]` puts it on every PR. The union of the angles' `paths` is also what the cut's release class calls the reviewed paths. `review.sensitive_paths`, `review.sensitive_angle` and `[[review.path_angles]]` are no longer read: the keys are unknown keys (rule 6), and no `.github/review-paths.json` is read. `review.human_approval` and `review.human_reviewer` are retired: a human review is a review angle assigned to a person (its `assignee`, rule 12).
6. Unknown keys are errors (a misspelt key is never a silently ignored setting). `config check` lists every problem of a well-formed file; a file that is not valid TOML, carries an unknown key or a value of the wrong type (a string where a number is expected) is reported by its first such error, with its line.
7. Every default below is what the bridge uses when the key is absent; a present key with an invalid value is an error, never replaced by its default.
8. A list never names the same entry twice (paths, logins, version files, CHANGELOG types, events): a repeated entry is an error, not a harmless duplicate, because it usually hides a typo next to it.
9. Write a GitHub App as `<slug>[bot]` or `app/<slug>` (the one alias, read as `<slug>[bot]`); a bare login is a person (or a user account), never an App. The bridge reads every review and PR author in the REST spelling: GitHub's GraphQL API names an App by its bare slug, and the bridge normalises it to `<slug>[bot]` when it reads it. It then compares a configured login with an author exactly, ignoring case only. In `release.coordinators` and `review.coordinators`, `<slug>[bot]` matches only the App, and a person who registered the login `<slug>` never approves in its name; a bare `<slug>` matches only the account `<slug>`, never the App (fail closed). `review.ticketless_authors` names only Apps (a human author never qualifies), so there a bare `<slug>` means the App too.
10. No PR review is an explicit choice (`04-pr-review.md` §11): `angles = []` under `[review]` means no review angle, while a file that writes neither `angles = []` nor a `[[review.angles]]` table is invalid, never read as "no angle". A PR can get an angle when the project has a review angle (asked by its ticket label, or brought by its paths) or a `diff_size_extra_angle` above 0 (the size trigger is off by default); `review.coordinators` is required whenever one can, and optional when none can (the project then has no PR review: a PR merges on its CI and the other merge conditions, with no round and no approval).
11. Every project has the release cycle (`05-release-cycle.md`): a file without a `[release]` section is invalid. A project with no release QA writes `[release]` with `angles = []`, a cycle with no QA angle whose GO rests on the release CI.
12. A human review is a review angle whose `assignee` is a person: an angle's assignee, like a coordinator assignee or the fix assignee, is any participant the tracker knows, an agent it serves or a person. A person closes the angle sub-item in the tracker (Done, or Canceled) when the review is done (`04-pr-review.md` §4). The `design` angle's `assignee` is the designer agent, not a person: a person's design work is the ticket's design step, before the PR (`04-pr-review.md` §4). There is no separate human-approval setting: `review.human_approval = "never"` and `review.human_reviewer` are still accepted, read nowhere, and `doctor` reports each as retired (`invalid`, with the gesture: remove it); any other value of `review.human_approval` (`always` included) makes the file invalid, so that a project that asked for a human approval is never read as asking none.

## Angles

An angle is one point of view of a review: of a PR (`[[review.angles]]`) or of a release candidate (`[[release.angles]]`). The method's angles are an optional library, written once in the method so that projects reuse them; a project activates the ones it wants by key. The method checks are not optional: the PR title check, the guards and `required-check` run on every PR whatever angles a project activates, and no key of this file turns them off (BR-ASDLC-024, BR-ASDLC-029).

**What an angle delivers.** An angle of the method delivers LLM instructions, a reusable workflow, or both (BR-ASDLC-030):
- **LLM instructions**: `docs/agents/angles/<key>.md` in the method's repository. The bridge copies the file into each item of the angle, under its `## Protocol`, after the protocol of the job (`docs/agents/review-pr.md` or `docs/agents/review-release.md`). The file starts with `# Angle: <key>` and a line naming its parts, then says what the angle looks for (`## Looks for`), how it grades a finding (`## Grading`) and what a finding shows (`## Evidence`).
- **A workflow**: `.github/workflows/asdlc-angle-<key>.yml` in the method's repository, a reusable workflow (`on: workflow_call`), such as a scanner. Nothing runs it for a project: the project calls it from its own CI, as a job of its `pr.yml` (or of its release gate), `uses: <owner>/spl-asdlc/.github/workflows/asdlc-angle-<key>.yml@<ref>` on the same ref as its other callers, and adds that job to `required-check` when it must hold the merge. No key of this file and no switch puts it in a project's CI: the project wires it, in a PR of its own.
- **Both**: the instructions then carry a `## Workflow results` section that tells the agent where the workflow's results are (its check run on the PR's head or on the candidate's gate run, the artifact it uploads, the file inside) and how to read them. A result the agent cannot find is a finding, never a pass.

`docs/agents/angles/README.md` lists the library: each angle, what it reviews and its parts, and the angles the method retired. Its four angles, `security`, `maintainability`, `product` and `design`, are LLM instructions only; an angle with a workflow is added when a project needs one.

**A project adds to an angle, never replaces it** (BR-ASDLC-031). Its notes of an angle (`notes`, by convention `.spl-asdlc/angles/<key>.md`) complement the method's text: the item links them, and the agent reads both. A project that wants a different angle declares it under a key of its own, one the method does not have: its items carry the job's protocol and a line saying the method has no text for it. When an angle runs (its `paths`, `review.diff_size_extra_angle` and `review.diff_size_angle`) and who does it (its `assignee`) stay in the project's configuration; the method's angle carries only its content (BR-ASDLC-033).

**Versioned with the workflows** (BR-ASDLC-032). The texts an item carries, the protocol of its job and the angle's instructions, are those of the version of spl-asdlc the project is pinned on: the ref its workflow callers name, `uses: <owner>/<repo>/.github/workflows/asdlc-<unit>.yml@<ref>` (the moving major tag `v1`, the moving minor line `vX.Y`, which each release `vX.Y.Z` of the line moves to itself, an exact tag `vX.Y.Z`, or a commit). The bridge reads the callers under `.github/workflows/` at the revision the work is on (a PR's base branch, a candidate's tag): every job that calls an `asdlc-*.yml` of another repository must name the same `<owner>/<repo>@<ref>`. It reads the texts in that repository at that ref, with the token it holds for the project, once per tick and only when it creates an item. The schema and rules of a release angle's report stay the bridge's own, the ones it checks a report against. So:
- a project on `v1` gets new texts when the owner of spl-asdlc moves `v1`, together with the new workflows;
- a project on `vX.Y` gets new texts when a patch of its line is released, together with the new workflows;
- a project on an exact tag gets new texts only when it changes the ref of its callers: one PR of the project brings the new workflows and the new texts, and accepting or refusing that PR accepts or refuses both; what changed in the texts is `git diff <old>..<new> -- docs/agents/` in the method's repository;
- an item keeps the texts it was created with while it is open.

Fail closed: no caller of the method, callers on two refs, or texts that cannot be read (a ref the method's repository lacks, a private method repository the token cannot see, GitHub failing) create no item. The tick reports it, says it once on the ticket or the release item the items belong to, and tries again at every tick; it never copies the binary's own texts instead.

**Adding or retiring an angle** is a normal change of the method, a ticket and a PR on spl-asdlc (BR-ASDLC-034). A new angle is available to a project once its pin reaches the version that adds it, and active once the project names it. A retired angle's file is removed, and its key is listed in the library's `## Retired angles` with the version that retired it. A project pinned on an older version keeps the angle. Once its pin reaches that version, `spl-asdlc doctor` reports the angle `invalid` and its items say that the method retired it; the configuration stays valid, so the bridge keeps serving the project while it drops the angle or keeps it as its own, under another key with its notes.

A retired angle still named is reported by `doctor`, never by `config check`, which runs offline and reads no pin. `spl-asdlc doctor` reports `method version` (the pin and where it was read; `missing` without a caller of the method, `invalid` with callers on two refs), `method texts` (whether the texts can be read at the pin with the project's token) and `angle <key>` for each angle the configuration names: the method's angle at the pin, the project's own, or retired.

**Independent PR consolidation.** An installation with two agent coordinators can set `review.coordinator_assignees = { "app/first-agent" = "first-handle", "app/second-agent" = "second-handle" }`, with both logins also listed in `review.coordinators`. Keep this mapping in the instance overlay when the repository carries no identities. Install a bridge version that knows the key before adding it to a live configuration.

## The instance overlay

The repository's file carries the method's shape (tags, angles, review rules, workflows); a repository that must carry no instance data (a public one, or one that serves several installations) leaves the identities of its installation to an overlay file on the host that runs the bridge. The overlay is optional: a private project may keep everything in `.spl-asdlc/config.toml`.

**Instance keys**, the only keys an overlay may carry:

| Key | Why it is instance data |
|---|---|
| `schema` | The overlay's format; `1`, as the repository's file. Required in the overlay. |
| `product.repository` | Where the product lives. |
| `owner.tracker_user`, `owner.github_login` | Who the owner is. |
| `tracker.team`, `tracker.service_identity`, `tracker.team_keys`, `tracker.project` | Which team and project, under which account. |
| `tracker.socket` | Where the Livela runner's socket is on the host. |
| `release.coordinators` | Logins. |
| `review.coordinators` | Logins. |
| `review.coordinator_assignees` | GitHub login to tracker participant map. |
| `release.coordinator_assignee`, `release.fix_assignee`, `release.note_writer`, `release.note_reviewer`, `review.coordinator_assignee`, `escalation.assignee`, `automation.assignee`, `automation.workflow_assignee` | Participants. |
| the `assignee` of a `[[release.angles]]` or `[[review.angles]]` entry | A participant. Given as an entry with `key` and `assignee` only; `key` must name an angle the repository's file declares, never declare one. |
| `[[notify]]` | Destinations (as references, rule 1). The channels are one key: all in one file. |

Every other key is the method's shape and stays in the repository's file, where it is reviewed: `tracker.kind`, `review.ticketless_authors` and `bridge.github_identity` included.

**Merge.** The bridge reads the repository's file ∪ the overlay, fail-closed:
1. Each file is first read alone: not valid TOML, an unknown key, a value of the wrong type is an error with its line (rule 6). In the overlay, a key that is not an instance key is an error ("not an instance key"), with its line.
2. A key set in both files is an error, never an override, whatever the two values are: a silent override would let a file outside review hide a reviewed setting (BR-ASDLC-014). So is an angle's `assignee` set in both, and `[[notify]]` tables in both.
3. Required keys and every rule above are checked on the merged result; each error names the file its value comes from.
4. The overlay never creates the `[release]` section, which the repository's file must carry (rule 11): without it the merged file is refused for its missing section, and the overlay's release keys complete nothing.

**Where it is found.** Every command that takes `--file` takes `--instance <path>`. Without `--instance`, the overlay is the sibling of the `--file` when there is one, and there is none otherwise: `<stem>.instance.toml` beside it, so `config.instance.toml` beside `config.toml` (`acme.toml` → `acme.instance.toml`), and two configurations in one directory never share an overlay. A named `--instance` that does not exist is an error; nothing at the sibling's path only means no overlay, while something there that is not a readable file (a directory, a dangling link) is an error. `tick`, which takes several `--file`, accepts `--instance` only with a single `--file` and refuses it otherwise: each configuration's overlay is then its sibling. A host that hands the bridge a configuration path (the Livela runner) gets the sibling the same way. `doctor` reports `instance overlay` (the path read, or `none`) and judges the repository's `.spl-asdlc/config.toml` at the default branch merged with that overlay. The overlay is never committed: a project that keeps an overlay beside a checkout lists `.spl-asdlc/config.instance.toml` in its `.gitignore`.

## Keys

"Required" keys have no default: their absence makes the file invalid. "Fail-closed" says what the bridge does when the value is wrong or what it names cannot be read at run time.

### Top level and `[product]`

| Key | Default | Meaning | Fail-closed |
|---|---|---|---|
| `schema` | required | Version of this format; `1`. | Another version: file invalid. |
| `product.name` | required | Product name in tags, labels (`release/<product>-v<version>`) and release issue titles; lower-case letters, digits and hyphens. | Invalid: file invalid. |
| `product.repository` | required | `<owner>/<repo>` on GitHub. | Unreadable through the bridge's identity: the repository is skipped for the tick, `doctor` reports it. |

### `[owner]`

| Key | Default | Meaning | Fail-closed |
|---|---|---|---|
| `owner.tracker_user` | required | The owner as the tracker knows them; the release issue, its escalations (`05-release-cycle.md` §10) and its publication alerts are assigned to them when the project names no `release.coordinator_assignee`, and an agent validating a ticket in Post Deploy hands that ticket to them for a check it cannot verify (§11). | Unknown to the tracker: the escalation is reported as failed and retried; `doctor` reports it. |
| `owner.github_login` | none; required when `go_policy = "human"` | The login whose `/go` on the release issue is meant to count as the human GO; not read yet (rule 4): a person tags and publishes the release instead (spec 09). | Absent under a human policy: file invalid. |

### `[tracker]`

| Key | Default | Meaning | Fail-closed |
|---|---|---|---|
| `tracker.kind` | required | `linear` or `livela`. | Other value: file invalid. |
| `tracker.team` | required | Team key (Linear) where release items and finding tickets are created. Livela has no team: its items are placed by `tracker.project`, whose prefix is their key prefix, and the bridge reads no other value; write the project's prefix there. | Unknown team: no release item is created, the candidate waits ("no team"). |
| `tracker.service_identity` | required | Name of the service account the bridge writes as; printed by the binary. | A token for another identity: `doctor` reports the mismatch. |
| `tracker.team_keys` | `[]` (ask the tracker) | Identifier prefixes (`ABC`; capital letters and digits, starting with a letter) of the team's items; only those count as embarked tickets of a release. | Empty and the tracker cannot say: the embarked list is unreadable, the brief is not posted. |
| `tracker.project` | none | The tracker project (its name, or its id) every item the bridge creates lands in: the release issue, ticketless-PR tickets, gate-fix tickets, finding tickets (blocking and not), angle sub-items and consolidation items. A sub-item gets it explicitly: the tracker does not give a child its parent's project. Linear looks the project up among the team's, by id or else by name without case, once per tick. Livela: the project (an item of type `project`) by its prefix, its title or its id; the adapter is built for it, so its items land there, its searches see only that project's items, and the key prefix of its items (`tracker.team_keys` when empty) is the project's prefix; a host with several projects runs one bridge per project (`docs/setup/tracker-livela.md`). Absent: items are created in the team, in no project (Linear); a Livela host names the project the adapter is built for. | Unknown to the tracker, or a project of another team: every creation is refused before any write, never made outside the project, and retried at a later tick; `doctor` reports it `invalid`. A name two of the team's projects share, or a project list that cannot be read: refused the same way; `doctor` reports it `missing` (name it by its id). |
| `tracker.socket` | none | Livela only: the path of the Livela runner's local socket on the host (an instance key). The `spl-asdlc` program, run apart from the runner, reaches the Livela store through it and never opens the store itself (`livela-contract.md`, "Socket protocol"). Inside the runner, the bridge job is given the store and reads no socket. | Absent with `kind = "livela"`: `tick` and `doctor` refuse to open the tracker and name the key to add. A socket nobody serves, or a runner of another SPL-ASDLC major: refused at connection, nothing written. |
| `tracker.link_fallback` | `"none"` | How a PR names its ticket when the tracker holds no link for the PR: `none` (only the tracker's own link), `body-url` (the tracker item URL in the PR body). Whatever the key, the ticket id in the PR's branch or at the end of its title names the ticket (BR-ASDLC-036); bare identifiers elsewhere are never read. | No link: the PR is not reviewed nor merged; a green PR raises one human notice. |
| `tracker.no_deploy_label` | `"no-deploy"` | The tracker label of a ticket with nothing to deploy (documentation, say). Its merge delivers it: the ticket the state rules would put To Deploy goes Done instead (Post Deploy while its own `## Post deploy` boxes wait, In Progress while a box of a duplicate is open), and no release embarks it (`04-pr-review.md` §10). A person or refinement puts it on the ticket; the bridge only reads it and never creates it. `doctor` says whether the tracker has it. | Absent from a ticket: To Deploy at the merge, as any. Absent from the tracker: nothing changes until a ticket carries it. |

The configuration maps no status: the tracker names each canonical status (`03-vocabulary.md`) exactly so, and the bridge reads and writes them by that name. A `[tracker.statuses]` table is an unknown key (rule 6). A canonical status the team lacks: the write fails and is retried; `doctor` names it. An adapter whose tracker keys statuses by its own ids maps them in its code.

### `[release]`

The section is required: every project has the release cycle (rule 11). One of its keys serves the PR review as well: the PR pass leaves alone a PR whose head branch starts with `release.branch_prefix`, so that a merge back is never squashed. The business-rule guard needs no key: the registry is always `.spl-asdlc/business-rules/` (`02-business-rules.md`).

| Key | Default | Meaning | Fail-closed |
|---|---|---|---|
| `release.candidate_tag` | `<product>-v{version}-rc.{rc}` | RC tag pattern. | Placeholders wrong: file invalid. |
| `release.release_tag` | `<product>-v{version}` | Final tag pattern. | Placeholders wrong: file invalid. |
| `release.branch_prefix` | `release/` | Prefix of release branches; the rest is `<YYYY-MM-DD-HH-MM>-utc`. | Not a path ending in `/`: file invalid. |
| `release.max_rc_passes` | `2` | Pass of the cycle (its first candidate is pass 1, also after an abandoned cycle of the same version, `05-release-cycle.md` §13) at which unresolved blockers or release-branch movement escalate to the owner; it never caps QA rounds. | Not a positive integer: file invalid. |
| `release.later_passes` | `"full"` | Whether passes after the first run every angle (`full`) or only the gate and the coordinator. | Other value: file invalid. |
| `release.go_policy` | `"computed"` | `human` adds the owner's approval to the computed GO; that approval is not read yet, so under `human` the bridge never reaches a GO (rule 4). | Other value: file invalid. |
| `release.record` | `.spl-asdlc/qa/{candidate}/` | Directory of the angle reports (`06-qa-report.md`). | Without `{candidate}`: file invalid. |
| `release.bookkeeping_paths` | `[]` | Files allowed to differ between the latest RC and the release branch tip (a file the project's own tooling writes on the branch after the candidate), as exact paths. The reports of the latest RC's own angles (`record` rendered for that RC) are always allowed and need no entry (`05-release-cycle.md` §8). The release itself is tagged on the RC's commit, so none of these files reaches it. | Empty: the RC must equal the tip, but for those; anything else is a tip gap and the GO is false. |
| `release.stagnation_hours` | `2` | A GO false for longer than this is reported once. | Not a positive integer: file invalid. |
| `release.coordinators` | required while there is a release angle; optional with `angles = []` | GitHub logins of the release coordinators: a verdict PR (`06-qa-report.md`, "The verdict") one of them authored, or one of them approved at its head, may be merged; a request for changes one of them makes at an angle PR's head holds it and sends it back to its angle. An angle PR needs no approval. A coordinator App is written `<slug>[bot]` or `app/<slug>`, a bare login being a person (rule 9). | Neither author nor approval of one of them: the verdict PR is not merged, and the PR is told so once per head. Absent or empty while a release angle is configured: file invalid. |
| `release.coordinator_assignee` | none | The tracker participant (an agent the tracker serves, like an angle's `assignee`) who leads the releases: they receive the release issue, its escalations and its publication alerts (rule R8LC), and the consolidation item of each candidate, assigned when the bridge creates it (`05-release-cycle.md` §3), to commit the candidate's verdict (BR-ASDLC-020); an existing consolidation item is never reassigned, and an angle sub-item never goes to it: In Review is the bridge's step. | Absent, or unknown to the tracker: the consolidation item is created unassigned; `doctor` reports an unknown participant. |
| `release.fix_assignee` | none | The tracker participant who fixes release problems (an agent the tracker serves, like an angle's `assignee`): the gate-fix ticket of a red gate (`05-release-cycle.md` §3, BR-ASDLC-016) and the urgent fix ticket of a blocking QA finding (§5, BR-ASDLC-022) are created assigned to it, as is a finding requalified as blocking (`09-requalification-and-human-gestures.md`). | Absent, or unknown to the tracker: those tickets are created unassigned, taken by role; `doctor` reports an unknown participant. |
| `release.note_writer` | none | The tracker participant, agent or person, who writes each release's unified release note: at the release's first candidate the bridge creates the task « Write the unified release note » assigned to it, which holds the GO while open (`05-release-cycle.md` §12). Unset, no task is created and the release notes stay the tickets' notes. | `doctor` says whether the tracker knows it |
| `release.note_reviewer` | none | The tracker participant who reviews the unified release note before publication, read only with `release.note_writer`: its review task is blocked by the writing task and holds the GO as well (`05-release-cycle.md` §12). | `doctor` says whether the tracker knows it |
| `release.escalation_label` | `blocked-by-human` | Label added to the release issue when it waits for whoever leads the release; the bridge creates it at the first escalation when the tracker lacks it. | — (`doctor` says whether it exists yet) |
| `release.hold_label` | `hold` | Label a person puts on the release issue to hold its GO: while it is there (in any case) the bridge neither tags nor publishes the release, and `release status` says the GO is held by it; merges and ticket moves go on (`05-release-cycle.md` §8). The bridge only reads it, and never creates it. | Empty, or the same name as `release.escalation_label`: file invalid. |
| `release.auto_candidate` | `false` | When true the bridge cuts the next RC itself (rule C8WN, `05-release-cycle.md` §7): it dispatches `cut_workflow` with `action=candidate` on the release branch, once per branch head, when the branch moved past the latest RC with a file that is not bookkeeping, no gate-fix ticket and no blocking finding's fix ticket of the release is still before To Deploy (one whose fix PR is merged into the release branch, none of its PRs into that branch open and its boxes checked, counts as merged at that tick), the RC is not already reaching its GO, and it is not the last allowed pass (`max_rc_passes`). A failed dispatch is retried at the next tick. When false the bridge dispatches nothing: `release status` says a cut of the next RC is due, and the coordinator or a person cuts it. | — |
| `release.cut_workflow` | `release-cut.yml` | Workflow the bridge dispatches for `release cut`. | Not a file name: file invalid; absent on GitHub: the dispatch fails and says so. |
| `release.gate_workflow` | `release-gate.yml` | Workflow whose run on the RC tag is the gate. The bridge reads it here; the publication (`asdlc-release-publish.yml`) reads it from this file (its `config-file` input) at the release's commit, and the cut's summary at the cut's commit, unless the caller passes `gate-workflow`, which wins; a file the workflow cannot read leaves the default, with a warning. | No run on the tag: the gate is not green. A caller that passes a `gate-workflow` other than this value: `doctor` reports it invalid. |
| `release.gate_rerun_workflow` | `release-gate-auto-rerun.yml` | Workflow whose `workflow_run` of a red gate reruns it once (a runner abort, known flakes); the bridge opens a red gate's gate-fix ticket once this run of the gate's first attempt completed, or once `gate_rerun_wait_minutes` passed with no such run (`05-release-cycle.md` §3). | Not a file name: file invalid; its runs unreadable: no gate-fix ticket yet, said at each tick; absent on GitHub: said at each tick, and read as no run, so the bounded wait opens the ticket; never run for the gate run: the bounded wait opens the ticket. |
| `release.gate_rerun_wait_minutes` | `30` | How long after a red gate run completed the bridge waits for a run of `gate_rerun_workflow` to show up; past it with none visible, it opens the gate-fix ticket anyway, saying no rerun was seen (the rerun workflow may be absent or broken). A rerun run that showed up and is still running keeps the wait (`05-release-cycle.md` §3). | Not a positive integer: file invalid. |
| `release.publish_workflow` | `release-publish.yml` | The project's publication workflow, the caller of `asdlc-release-publish.yml` run on the published release: while the closure waits for the merge back, the bridge reads its run on the release tag's commit, and retracts a release whose verification refused it, or whose build job (`release.build_jobs`) failed, before any deploy (`05-release-cycle.md` §9). | Not a file name: file invalid; absent on GitHub: read as no run, nothing retracted; its runs or their jobs unreadable: nothing retracted, said at each tick. `doctor` reports a missing workflow file. |
| `release.binaries_workflow` | none | The workflow that builds the release's binaries and attests them from the tag, dispatched on the tag with a `tag` input. A publication resumed from the default branch attests its binaries from that branch: its alert then recommends `gh workflow run <binaries_workflow> --ref <tag> -f tag=<tag>` and clears only once such a run succeeded after it (`05-release-cycle.md` §9). None: the alert names no binaries workflow and waits for none. | Not a file name: file invalid; its runs unreadable: the alert is kept, said at each tick. |
| `release.build_jobs` | `[]` | The jobs of `publish_workflow` that build and test and deploy nothing (the build of the binaries, say), by the name GitHub shows them under: `<caller job> / <called job name>` for a job of a called workflow, without the ` (…)` a matrix adds, which is matched too (`binaries / build` is `binaries / build (x86_64-apple-darwin)`). Such a job deploys nothing whatever it concluded, and a red one (`failure`, `cancelled`, `timed_out`), every job but the verification, `closing-guard` and the build jobs skipped, retracts the release as a refused verification does (`05-release-cycle.md` §9). List only a job that writes nothing outside its run, and that every publishing job `needs`: a job listed here that deployed something would have its release retracted all the same. | An entry empty or listed twice: file invalid. A name no job of the run has: read as no build job. |
| `[[release.version_files]]` | none | The files besides Rust's own that `release prepare` writes the version into, each a `path` inside the repository and a `pattern` holding `{version}` once (literal text around it, such as `"version": "{version}"`); every match of the pattern, its `{version}` any semantic version, gets the new one. `Cargo.toml` (`[package]` or `[workspace.package]`) and `Cargo.lock` (the local packages at the old version) need no entry: `release prepare` writes them natively, with no network. | A pattern without `{version}` once, or a path outside the repository: file invalid. A file absent, or one nothing matches, at the cut: `release prepare` refuses and the cut creates nothing; `doctor` reports a missing file. |
| `[[release.changelog_sections]]` | one section per type `asdlc-pr-title.yml` allows by default: `feat` Features, `fix` Bug Fixes, `perf` Performance, `revert` Reverts, `docs` Documentation, `style` Style, `chore` Chores, `refactor` Refactoring, `test` Tests, `build` Build, `ci` Continuous Integration | The CHANGELOG sections of the release notes, in order: a Conventional Commit `type` (lower-case letters) and its `section` title. A type no section lists is left out of the notes and bumps nothing; a breaking change is always listed, first, under `⚠ BREAKING CHANGES`. Keep it equal to the types the PR title check allows (REQ-CI-016). | A type twice, not lower-case, or `[]`: file invalid. |
| `release.changelog_dir` | none (no file per version) | A folder inside the repository where `release prepare` also writes the version's notes as their own file, `<dir>/<X.Y.Z>.md`, beside the CHANGELOG: one file per version, written once by its release and touched by no PR but the unified release note's (`release.note_writer`, `05-release-cycle.md` §12), so a project that shows its release notes (an app's « what's new ») assembles the folder's files at build time instead of editing a shared file in every PR. | A path outside the repository: file invalid. A version whose file already exists at the cut: `release prepare` refuses and the cut creates nothing. |
| `[[release.angles]]` | required: at least one entry, or `angles = []` written under `[release]` | `key` (required; `consolidation` is reserved for the verdict), `title` (default `<Key> review`), `assignee` (participant hint: the angle item is created assigned to it, and is assigned to it again when a coordinator sends its angle PR back, `05-release-cycle.md` §4), `notes` (path). `angles = []` is a release with no QA angle: the bridge opens no angle sub-item and no consolidation item, the brief says no QA angle is configured, and the GO rests on the gate and the conditions that involve no angle (`05-release-cycle.md` §3, §8). Angles configured later apply from the next candidate: a candidate recorded with none keeps none. | No angle written at all, or an angle keyed `consolidation`: file invalid — the file forgot them, it never means none. An `assignee` unknown to the tracker: the angle item is created unassigned, and unassigned when sent back; `doctor` reports it. |

`release.release_pr_label` and the `release.release_please_*` keys are unknown keys, refused (rule 6).

### `[review]`

| Key | Default | Meaning | Fail-closed |
|---|---|---|---|
| `review.merge_method` | `"squash"` | Merge method of ordinary PRs. | Other value: file invalid. |
| `review.require_up_to_date` | `false` | Opt in to bringing a green behind PR up to date before merging it, so one PR merges per base and tick; by default a green PR merges unchanged and every green PR merges in the same tick. | — |
| `review.diff_size_extra_angle` | `0` (no size trigger) | Changed lines (additions + deletions) above which `diff_size_angle` is added; `0` adds no angle by size. A project that wants the size trigger sets both this threshold and `diff_size_angle`. | Negative: file invalid. |
| `review.diff_size_angle` | none; required while the threshold is above 0 | The angle the size trigger adds. | Missing with a threshold: file invalid. |
| `review.human_approval` | retired (rule 12) | Read nowhere: a human review is a review angle assigned to a person. | `"never"`: accepted, `doctor` reports it retired. Another value (`always` included): file invalid. |
| `review.coordinators` | required while a PR can get an angle (rule 10); otherwise none | GitHub logins whose approval at the head SHA lets the bridge merge a PR that has a review round; a coordinator App is written `<slug>[bot]` or `app/<slug>`, a bare login being a person (rule 9); a PR with no angle needs none. A later `COMMENTED` review never cancels an approval; a standing `CHANGES_REQUESTED` from any configured login blocks. | No approval at the head SHA: a PR with a round is not merged, and the tick's report says so with the approvals it did find (spec 07). Absent or empty while a PR can get an angle: file invalid. |
| `review.coordinator_assignee` | none | The tracker participant (an agent the tracker serves or a person, like an angle's `assignee`, rule 12) who receives the consolidation item of each PR round, assigned when the bridge creates it (`04-pr-review.md` §3); an existing consolidation item keeps its assignee except when the explicit map identifies it as the PR author (below). | Absent, or unknown to the tracker: the item is created unassigned; `doctor` reports an unknown participant. |
| `review.coordinator_assignees` | empty | Map of configured GitHub coordinator logins to tracker participants (names or IDs); App aliases and case are normalized as in rule 9. When the PR author is a coordinator, consolidation goes to another mapped agent in `review.coordinators` order. For other authors, `coordinator_assignee` keeps its usual behavior; without it, the map selects a coordinator. An existing open consolidation assigned to the mapped author is reassigned once; other taken items retain their assignee. | Unknown logins, duplicate normalized logins or empty participants: invalid configuration. An independent agent without a participant mapping: reported as unreadable, never escalated to the owner. With no independent agent, a mapped person or the owner receives consolidation and the PR explains the author's inability to approve once across heads. In this fallback only, `owner.github_login`, when configured as a person distinct from the author, may approve at the head. `doctor` flags a single agent coordinator, even when a person is listed. |
| `review.ticketless_authors` | `[]` | Apps whose PRs need no ticket (`<slug>`, `<slug>[bot]` or `app/<slug>`, rule 9): for such a PR linked to no ticket, the bridge opens one labelled `ticketless-pr` with a complete contract, and the PR takes the usual path (spec 04 §9). | A human account whose login matches never qualifies; any other PR without a ticket waits. |
| `review.human_reviewer` | retired (rule 12) | Read nowhere, in the repository's file or the instance overlay. | Given: accepted, `doctor` reports it retired. |
| `[[review.angles]]` | required: one table per angle, or `angles = []` under `[review]` for none | The PR review angles: `key` (required), `assignee` (participant hint: an agent the tracker serves or a person, rule 12), `notes` (path, linked from the angle's sub-items), `paths` (globs, rule 5: the angle applies to a PR that touches one; left out, it applies only to the PRs of a ticket labelled `angle/<key>`; `["*"]` for every PR). Each angle has its ticket label `angle/<key>`, which the bridge creates in the tracker when the tracker lacks it (`04-pr-review.md` §3). `angles = []` is no review angle: with no size threshold, no PR review (rule 10, `04-pr-review.md` §11). | Neither written: file invalid — no PR review is said, never assumed. `paths = []`, or a glob listed twice: file invalid. An `assignee` unknown to the tracker: the angle item is created unassigned; `doctor` reports it. |

### `[bridge]`

| Key | Default | Meaning | Fail-closed |
|---|---|---|---|
| `bridge.poll_minutes` | `5` | A hint for the host: the interval between ticks is the host's choice (Livela runs the bridge on its own; with another tracker, a timer on the host does, `docs/setup/bridge.md`), `watch` uses this interval; single-pass ticks do not schedule themselves. | Not a positive integer: file invalid. |
| `bridge.github_identity` | `"app"` | Write as the GitHub App, or as a personal token where an App is not allowed. | Credentials missing on the host: the bridge refuses to start and names them. |
| `bridge.sweep_hours` | `24` | Window of the sweep of PRs merged outside the bridge. | Not a positive integer: file invalid. |

### `[escalation]`

The general net (`07-the-bridge.md`, step 5; rule Q7ZN): what the bridge cannot move on is handed to a named participant, never left waiting in silence.

| Key | Default | Meaning | Fail-closed |
|---|---|---|---|
| `escalation.assignee` | none | The tracker participant who receives a ticket the bridge cannot move on: its PR held for the same reason at the same head for `escalation.after_hours`, with no open decision request and no open item of the bridge served for it. The bridge assigns it that same ticket, in Ready (In Progress stays In Progress), with one comment per PR and head. An instance key. | Absent, or unknown to the tracker: the comment alone says the stall, once, and the ticket keeps its assignee; `doctor` warns (`escalation.assignee: ok — warning: not set …`), never blocks, and reports an unknown participant. |
| `escalation.after_hours` | `2` | How long a PR is held, for the same reason at the same head, before its ticket is escalated. The method's shape: never in the overlay. | Not a positive integer: file invalid. |

### `[automation]`

Who receives the PRs an App opens (`review.ticketless_authors`, `04-pr-review.md` §9; rule H6WR): a green one with no review angle merges on its own, any other goes to a named participant, never to no one.

| Key | Default | Meaning | Fail-closed |
|---|---|---|---|
| `automation.assignee` | none | The tracker participant assigned the ticket the bridge opens for an App's PR. With it, that ticket is created In Review (its PR is opened), so it is never served as work while the bridge may merge the PR: green with no review angle, the bridge merges it and records the merge on the ticket; red, the ticket comes back to this participant In Progress; under a review angle, the round opens on it. An instance key. | Absent, or unknown to the tracker: the ticket is created Ready and unassigned, taken by role, as before; while `review.ticketless_authors` lists an App, `doctor` warns (`automation.assignee: ok — warning: not set …`), never blocks, and reports an unknown participant. |
| `automation.workflow_assignee` | none | The participant assigned instead when the PR changes a file under `.github/workflows/` (a change only an identity with the Workflows permission can push to). It routes the ticket and holds no merge: green with no review angle, the PR merges without being read, so give Dependabot a `cooldown` for third-party actions. An instance key. | Absent: `automation.assignee` receives those PRs too. Unknown to the tracker: the ticket is unassigned; `doctor` reports it. The PR's files unread while this key needs them: no ticket yet, retried at the next tick. |

### `[[notify]]`

| Key | Default | Meaning | Fail-closed |
|---|---|---|---|
| `notify.kind` | required | The channel; this build ships `telegram`. | A channel the build does not ship: file invalid. |
| `notify.target` | required | Reference to the destination (chat id, address, webhook). | Not a reference: file invalid; unset on the host: the notice is not sent, logged as an error, retried. |
| `notify.token` | required for `telegram` | Reference to the channel's credential. | As `target`. |
| `notify.events` | required | Any of `release-note`, `escalation`, `stagnation`, `stuck-pr`, `blind-pass`. An event no channel takes has nothing to send: its comment is the notice, never a failure (spec 07, "What it sends"). | Unknown event: file invalid. |

Optional bridge keys (normally in the instance overlay): `queue_url`, the relay's
HTTPS origin without path, credentials, query or fragment, and `queue_token`, an
`env:<VARIABLE>` secret reference. Both must be present together. They are absent
by default. Only an opted-in continuous host consumes them; see
`docs/setup/webhook-relay.md`.
