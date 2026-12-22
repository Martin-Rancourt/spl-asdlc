# Livela contract

What the Livela tracker offers for its `Tracker` adapter and for hosting the bridge. First written on 2026-10-05 against the Livela core and **implemented in Livela the same day**; the conformance suite `crates/livela-core/tests/spl_asdlc_contract.rs` in the Livela repository is green. The decisions below override the first version where they differ. Livela is spelled "LiveLà" wherever it is displayed. The core crate is `livela-core` and the runner is `livela-runner` (formerly `todo-core` and `todo-runner`).

## 1. Status groups: `validation` is the fourth group

Groups are `preparation`, `active`, `validation`, `closed`. Statuses of `ticket` and `bug` (same list), in order:

| Group | Statuses |
|---|---|
| `preparation` | `backlog` (no `triage` since 2026-10-08, below) |
| `active` | `ready`, `in_progress` |
| `validation` | `in_review`, `to_deploy`, `post_deploy` |
| `closed` | `done`, `cancel` |

An item in `validation` stays **open**: it still blocks its dependants (`blocked_by`) until it is really done. But "what's next" **never serves it**: each status of this group has its own process (PR review, release cycle, post-release verification), not an implementer. "What's next" serves the `active` group only.

Consequences for the bridge and the coordinator:
- They are the ones who move an item through `in_review → to_deploy → post_deploy → done`; no implementing agent will ever receive it.
- The canonical names "To Deploy" and "Post Deploy" map to `to_deploy` and `post_deploy`; `set_status` accepts the id or the English name.
- There is no `post_release` status.
- There is no `triage` status on a ticket since triage became an item type of its own (2026-10-08). The canonical Triage, which the bridge writes for a non-blocking finding and a finding requalified as non-blocking, is the ticket's `backlog` on Livela. The adapter names Triage among its statuses, writes it as Backlog and reads Backlog as Backlog. A ticket type that still has a `triage` status keeps it.
- Refined is not a status: a refined ticket stays in Backlog, and Livela marks it with a `refined` field computed from the description (a goal, at least one acceptance box, a `## Business rules` section with text, "None." when there is no new rule, and a release note: what `spl-asdlc ticket check` asks for). No agent writes it, and the bridge does not read it.
- Ready and In Progress are as the method says them (`docs/method.md`): a person moves a refined ticket to Ready when agents may take it, implementing agents take work from Ready only, and the agent's verb ("implement the next ticket") moves the ticket it takes to In Progress. The bridge moves neither.
- The method reads every tracker the same way: only Done and Canceled are resolved (`ItemState::is_resolved`). A tracker that files To Deploy as a completed state, as a Linear team may, changes nothing.

## 2. No heartbeat in the data

- A daemon job that passes and does nothing **writes nothing**.
- A pass that works leaves only its writes on the items (transitions, comments, links), signed by the participant `spl-asdlc`: that is its report, in each item's activity.
- Only a **failed** pass (error, or time budget exceeded) leaves an entry, in the activity of the entity `job:<name>` (readable with `list_activity("job:spl-asdlc:<prefix>")` for the bridge of one project). The runner writes it (`run_jobs`), not the bridge.
- Agent heartbeats belong to the agent runtime, not to Livela. In Livela an agent that starts a piece of work takes a lock on the item, which appears in the activity; its actions, an error, or nothing if the lock expires, follow.
- The bridge **never rewrites an unchanged value**: no useless fact at every pass.

**How the adapter holds this:**
- Before each write it reads the status, description, tags, assignee, relations or links it would change, and writes nothing when the value is already there. Reads create nothing.
- It signs each write as `spl-asdlc` and gives the store back its previous author (`LivelaStore::swap_author`), so the runner's other writers keep their own signature.
- The conformance suite checks this with a counter of the facts the journal receives.

## 3. Hosting: the bridge is a `DaemonJob`

The `spl-asdlc` repository is public and its crate is published on crates.io from the version tags `v<X.Y.Z>`, by the publication workflow from 1.4.1 (`.spl-asdlc/development.md`, "Releases"; 1.3.2 was published by hand, 1.3.3 and 1.4.0 are not on crates.io): the Livela runner depends on the crate by version, from crates.io. No separate binary, no private dependency. The job contract is in the Livela core (`livela_core`, no platform dependency):

```rust
pub trait DaemonJob {
    fn name(&self) -> &str;                       // the failure entity is `job:<name>`
    fn run(&mut self, store: &mut Store, ctx: &JobContext) -> JobOutcome;
}
pub struct JobContext { pub budget: Duration, pub config: Option<PathBuf> }
pub struct JobOutcome { pub ok: bool, pub message: String }  // JobOutcome::ok(..) / ::failed(..)
```

How the daemon runs the job:
- `livela-runner daemon` passes every N seconds (300 by default) and calls each job after the code tasks.
- The budget is `LIVELA_JOB_BUDGET_SECONDS` (60 s by default); exceeding it is a failure.
- The job reads no configuration path: the bridge reads the repository's `.spl-asdlc/config.toml` at its default branch, and the runner passes the instance overlay as a value ("A host with several projects" below). `LIVELA_SPL_ASDLC_CONFIG` is no longer needed.
- Secrets are read by the job itself, never stored in the facts.
- `livela-runner jobs` runs one pass by hand.
- The job may call `store.set_author(id_spl_asdlc)`; the previous author is restored afterwards.

**Decided by the owner (2026-10-07): the dependency arrow goes from Livela to ASDLC** (BR-ASDLC-010).
- `spl-asdlc` does not depend on `livela-core`. It names no private account, puts nothing of Livela in its `Cargo.lock`, and carries no second copy of the `DaemonJob` trait.
- The runner depends on the public `spl-asdlc` crate by version, from crates.io, and writes the wrapper on its side. `BridgeJob: livela_core::DaemonJob` lives in the runner's code, next to its other jobs, registered in one line in `registered()` of `crates/livela-runner/src/jobs.rs`. So does the store glue (`LivelaStore` for its `Store`), and `GithubSyncJob` ("GitHub → item sync" below).
- What `spl-asdlc` offers the wrapper: the pass (`spl_asdlc::job::pass_from_repository`, and `spl_asdlc::job::pass` for a configuration on disk), the adapter (`spl_asdlc::tracker::livela::Livela`), the slice of the store the adapter needs (`LivelaStore`), `doctor` and the gestures (`spl_asdlc::embed::Project`), and the files of a project's setup PR (`spl_asdlc::setup::files`). `docs/setup/tracker-livela.md` says what the wrapper does, so that another runtime can write its own.
- Why not a dependency on the core: the Livela repository is private and the crate's license is `UNLICENSED`; a Git dependency would name an account in `Cargo.lock` (BR-ASDLC-001); and it would give the runner two copies of the crate, so that `BridgeJob` would implement a trait the runner does not know.

### The program apart from the runner: the socket

The `spl-asdlc` program may also run on its own, beside the runner, instead of inside it. It then reaches the project's store through the runner's local socket ("Socket protocol" below), named by `[tracker] socket` (an instance key, `08-configuration.md`). The runner stays the store's only owner: the program never reads nor writes the store any other way (rule FDQ8). Without `socket`, a Livela tracker is refused with the key to add.

Every pass and verb the runner calls in process has its command, so that a host that runs the published program instead of linking the crate gets a fix as soon as it is published, with no release of its own (ASDLC-9TXU): `spl-asdlc runner` (the bridge's pass, `tick`, then the GitHub sync, `sync`, at each interval, over every listed configuration), `spl-asdlc doctor --json --host <name>` (the checks of `Project::doctor`, `embedded version` being the program's own), and the gestures (`spl-asdlc release status | cut | requalify | abandon | retract`). Each reads the configuration file and its instance overlay, whose `[tracker] socket` names the runner's socket (`docs/setup/bridge.md`, "Run").

### A host with several projects

A Livela workspace holds several projects; each that runs the method has its own repository, its own configuration and its own bridge.
- **One bridge job per project**, named `spl-asdlc:<prefix>` after the project's prefix, so that a failed pass is recorded per project, under `job:spl-asdlc:<prefix>`. Each job builds the adapter for its project (`Livela::new(store, prefix, ..)`, point 4), so its items land in that project and its searches see only them.
- **The configuration is read from the repository**: `.spl-asdlc/config.toml` at the default branch, through the App (`spl_asdlc::embed::read_config`), at each pass. A file that is missing, unreadable or invalid fails the pass, which writes nothing.
- **The identities are values**: the runner keeps each project's instance overlay (spec 08, "The instance overlay") in the project's settings and passes its text. The merge follows the rules of the files on disk: a key set in both is an error naming both, an instance key in the repository's file is refused. Nothing is read from the runner's disk.
- **`doctor` is callable by the runner** with its adapter (`spl_asdlc::embed::Project::doctor`): each check carries its state, its explanation and the gesture that fixes it, serialisable, and `embedded version` says whether the project's workflow callers name the minor line the runner embeds (`v1.N` for a crate pinned `~1.N`).
- **The gestures are functions** (`Project::release_status`, `cut`, `requalify`, `abandon`, `retract`): the CLI calls the same ones.

## 4. The core API the adapter uses (delivered)

- `Store::ensure_participant(ParticipantType::Agent, "spl-asdlc")`: creates the participant once.
- `Store::create_item_with(ItemType::Ticket, BaseFields { title, parent, tags, priority, .. })`: the release item and its angle children, the gate-fix tickets. The store has a priority field, so the bridge's canonical priority is set at creation: the adapter passes its level, 1 urgent … 4 low (`create_ticket`'s `priority`), and the wrapper maps it to the store's `Priority` (`docs/setup/tracker-livela.md`). A gate-fix ticket (BR-ASDLC-016) is created at 1, urgent; an item created without one keeps the store's default.
- `Store::add_web_link(id, url, title)` then `Store::find_by_web_link(url)` → ids, oldest first. A trailing slash and the case of the scheme and host are ignored.
- `Store::set_status(id, "to_deploy")` or `set_status(id, "To Deploy")`: canonical name (id or English name). An `InvalidStatus` error (code `invalid_status`) when the type has no such status.
- `Filter { tag: Some(..) }` and `Filter { parent: Some(..) }` with `list_items_filtered`: by tag, and the children of an item. With neither (`items(project, None, None)`), every item of the project: the post-deploy pass keeps those in Post Deploy (`05-release-cycle.md` §11).
- One project (`[tracker] project`). The adapter is built for one item of type `project`, named by its `prefix`, its title or its id (`LivelaStore::project`); ambiguous is an error, never a guess.
  - It creates every item in that project (`BaseFields { projects }`), a sub-item too, and lists with `Filter { project: Some(..) }`.
  - It keeps only that project's items from the store-wide searches (`find_by_web_link`, the duplicates), and a key whose item is in another project is not found.
  - The team key is the project's `prefix`, which its items' short ids carry.
- `Store::add_relation(b, RelationKind::BlockedBy, a)` → `a.relations.blocks` contains b.
- `Store::comment(id, author, text)`; `Store::list_activity(id)`: every fact carries its author.
- `Store::set_author` and `Store::current_author`.
- `Store::find_by_short_id`. It resolves by the code alone, because the human prefix may change (contract v4, decision 14). The code also matches by prefix, so the adapter refuses a code shorter than four characters.
  - A code lengthens when another item comes to share it, so a key the bridge noted earlier can come to match two items.
  - That is unreadable, and the bridge waits rather than guessing.
- MCP (for agents, not for the adapter): 21 tools, among them `set_status`, `find_by_web_link`, `search`, `name_session`, `whats_next`, `release`.

## 5. Still to come

- **A milestone under a release item, and the reviews of a PR** (BR-ASDLC-038, LVL-TCAY). The core already accepts any item as a milestone's parent (`Store::create_item_with(ItemType::Milestone, BaseFields { parent, .. })`); the store's slice has default methods that say what is not provided yet, so a runner that does not implement them builds unchanged and keeps today's layout:
  - `LivelaStore::creates_milestones` (default `false`) and `LivelaStore::create_milestone(project, title, description, parent)`: a `milestone` in the project, under the release item, its description as given (it carries the bridge's marker `spl-asdlc:milestone scope=<tag>`), signed by the current author. The bridge never sets its status, and reads it back with `item`, `items(project, None, Some(parent))` and its children like any item; its status label (`Open`, `Delivered`) is none of the method's. While `creates_milestones` is `false`, a candidate's QA items stay directly under the release item.
  - `LivelaStore::holds_pr_reviews` (default `false`), `LivelaStore::pr_reviews(id, url)` and `LivelaStore::set_pr_reviews(id, url, code)`: the reviews of the PR an item's web link names, as `PrReviews::code` writes them (`<login>:<verdict>` pairs separated by a space, a verdict being `approved`, `changes_requested`, `commented` or `dismissed`; empty for none), kept beside the PR's status and shown read-only. The sync writes a value only when it differs from the one recorded.

- **Removing a link the bridge laid** (ASDLC-85SU). A PR renamed so that it no longer names a ticket keeps the link the bridge laid from its old title, and the bridge then holds it as linked to several tickets. The GitHub sync drops such a link; the store's slice has default methods that say it is not provided, so a runner that does not implement them builds unchanged and keeps every link, as today:
  - `LivelaStore::removes_web_links` (default `false`) and `LivelaStore::remove_web_link(id, url)`: the web link `url` removed from the item, signed by the current author (`spl-asdlc`). The adapter calls it only for a link the item has, so a link already gone records no fact.
  - The conformance suite links a second PR, removes its link twice and finds the first one kept, on a store that removes links.

- **A task for a step of review** (ASDLC-TDXM). The review angle and consolidation sub-items of a PR are steps of work, not pieces of the product: no release note, no refinement, so they belong in Livela's `task` type, not in its Refinement queue. The bridge asks for them as `ItemKind::Task`; the store's slice says whether it can create them, with default methods, so a runner that does not implement them builds unchanged and keeps creating tickets:
  - `LivelaStore::creates_tasks` (default `false`) and `LivelaStore::create_task(project, title, description, tags, assignee, parent, priority, status)`: `create_ticket`'s arguments, for a `task` (`Store::create_item_with(ItemType::Task, ..)`), its status one of the task type's (`Ready`, `In Progress`, `Done`, `Canceled`), signed by the current author. The bridge only sets those statuses on it, and reads it back like any item; its relations and its closure are a ticket's.
  - A candidate's QA items stay tickets: a release angle item goes In Review and back In Progress with its PR, statuses a task does not have.
  - Items created as tickets before stay tickets, and close as before.

- **The item a PR names is a ticket** (ASDLC-JA74). A PR follows the ticket's cycle (In Review, To Deploy); a `task` has none of those statuses, and the core refuses them. When a PR names a task (a person created it as one, or turned it into one), the bridge makes it a ticket before any status write of the PR, its status kept (every status of a task is a ticket's), and then follows it as any ticket; the item's history records the change, with no comment. The store's slice has default methods that say nothing, so a runner that does not implement them builds unchanged and keeps every item as it is:
  - `LivelaStore::is_task(id)` (default `Ok(false)`): whether the item's type is `task`.
  - `LivelaStore::make_ticket(id)`: `Store::change_type(id, ItemType::Ticket)`, signed by the current author (`spl-asdlc`). The adapter calls it only on a task, so a ticket records no fact. A change the core refuses (a task under a ticket, which a ticket never contains, LVL-UD3G) is a failure of the pass for that PR, and nothing else is written for it.
  - The conformance suite creates a task, makes it a ticket, reads its status back, repeats the change with no fact and moves it In Review, on a store that tells tasks from tickets.

- **A decision request on a held ticket** (ASDLC-G8M2). When the bridge holds a PR because its ticket's contract is incomplete, it asks the owner in the decisions queue rather than in a comment nobody waits for (`01-ticket-contract.md`). The core already has them (`Store::request_decision`, SID-1087: a comment of kind `decision_request`, answered by a human's comment that `resolves` it, or `withdrawn` by its author). The store's slice has default methods that say they are not provided, so a runner that does not implement them builds unchanged and the bridge keeps commenting on the ticket:
  - `LivelaStore::holds_decisions` (default `false`).
  - `LivelaStore::decisions(id)` → `LivelaDecision { id, author, question, answer, withdrawn }`, oldest first, answered and withdrawn ones included: the item's `decision_request` comments, each with the text of the comment that resolves it.
  - `LivelaStore::request_decision(id, author, question)` → the request's id: `Store::request_decision(id, author, question)`, `author` being the `spl-asdlc` participant.
  - `LivelaStore::withdraw_decision(request, by)`: `Store::withdraw_decision(request, by)`, `by` being the `spl-asdlc` participant; the core refuses a request someone else raised, or one already answered or withdrawn.
  - Every write is signed by `spl-asdlc`, the store's author restored (point 2); the adapter withdraws nothing already answered or withdrawn, so a repeated withdrawal records no fact. The conformance suite raises, reads back and withdraws a request on a store that holds them.

- **A verdict given in the tracker** (ASDLC-RS9P, rule 2W8R). Once every angle PR of a candidate is merged, the bridge posts on the candidate's coordination item, once, a comment opening with `<!-- spl-asdlc:verdict-request candidate=<tag> -->` that carries the findings to judge in a fenced `json` block (`spl-asdlc/verdict-request/1`); Livela's release screen may render it as a form. The person's answer is a comment on the same item opening with `<!-- spl-asdlc:verdict candidate=<tag> -->` and carrying the verdict (`spl-asdlc/qa-verdict/1`) in a fenced `json` block, posted with `Store::comment(id, author, text)` and signed by that person (`docs/reference/06-qa-report.md`, "The verdict given in the tracker"). The bridge takes it only from a person, so it must know the author's kind; the store's slice has a default method that says nothing, so a runner that does not implement it builds unchanged and no verdict comment counts until it does (each is told once why it is ignored):
  - `LivelaStore::participant_is_human(id)` → `Some(true)` for a participant of type `Human`, `Some(false)` for an agent or a service, `None` (the default) when the store does not say. The adapter reads it for every comment not its own (`Comment::by_person`).

- **A release's steps** (ASDLC-RM8S, delivered in Livela by LVL-P4WD). Each QA angle, the review, the consolidation and the release note of a candidate is a child item of the release, of the `release_step` type, created by the bridge with its description `StepSpec { kind, angle, candidate }` (`kind` one of `angle`, `review`, `consolidation`, `release_note`; `angle` only for the first two). Its result is the item's `result` field, checked by the core against the schema of its kind on write, and every write is kept with its author and the author's kind. The store's slice has default methods that say they are not provided, so a runner that does not implement them builds unchanged:
  - `LivelaStore::holds_release_steps` (default `false`); on the wire `holds_release_steps`, a query of what the store offers.
  - `LivelaStore::create_release_step(release, step, title, description, assignee)` → the step's id: `Store::create_release_step` under the release item `release`, unassigned for any agent when `assignee` is `None`, signed by `spl-asdlc`.
  - `LivelaStore::creates_blocked_steps` (default `false`); on the wire `creates_blocked_steps`, a query of what the store offers (ASDLC-AW5J): the store creates a step with its blockers in one write, and a step has the status To Deploy, which frees an implementation block.
  - `LivelaStore::create_blocked_release_step(release, step, title, description, assignee, blockers)` → the step's id: as `create_release_step`, the step blocked by the steps `blockers` (ids) through their implementation in the very write that creates it, so that « what's next » never serves it without its blocks. Called only once the store offers it; an unknown blocker is refused, nothing written. Until then the bridge lays each block with `add_relation` right after the creation, and removes it when it takes the report.
  - `LivelaStore::release_steps(release)` → `LivelaStep { id, short_id, step, writes }`, in creation order; `writes` are `LivelaStepWrite { value, author, author_kind, at }`, newest first (`StepResultWrite`), `author_kind` being `human`, `agent`, `service` or absent. The bridge applies who may give a result (rule 2W8R) from the author and its kind: the participant its configuration gives the step to, whatever its kind, or a person who is the step's assignee, the coordinator or the release's owner. A step's assignee is a field any participant can write, so it never lets an agent's result count (ASDLC-K4WG).

- **Editing a comment.** The bridge would keep one status row per PR on a ticket and rewrite it in place (REQ-MERGE-069), so that informational facts never pile up as comments. The core has no comment edit. Until it does:
  - the adapter declares it (`can_edit_comments` is false);
  - the bridge writes no rewritten row on Livela;
  - informational facts stay in its action log, and messages that ask someone to act are comments, as everywhere.

## GitHub → item sync

A ticket shows where each of its PRs stands, kept current by the runner even when no surface is open and no device is connected to GitHub. The pass is in this crate, `spl_asdlc::sync::pass_from_repository`, so that it serves any tracker; the runner hosts it as a second `DaemonJob` per project, `GithubSyncJob`, in its own code (BR-ASDLC-010; `docs/setup/tracker-livela.md`, "The GitHub sync job"), or runs the program's `spl-asdlc sync`, the same pass through the runner's socket. The method does not require it.
- **What it writes**, through the `Tracker` trait only: the link of a PR that names a ticket of the project (SID-1219's rules: the id in the branch or the title, or on purpose in the body; a link a person removed is never laid again); the removal of a link the bridge laid once the open PR no longer names its ticket (`Tracker::unlink_pr`, point 5: a link is the bridge's when the sync's memory holds it, or when the tick's action log beside it says the tick laid it; a link a person laid, or a link of a merged or closed PR, is never removed); and the status of each PR linked to an open ticket (`Tracker::record_pr_status`: draft, open with its checks, held by its ticket's contract with the verdict's missing parts (4HQX), merged, released in `<tag>`, closed). On Livela the status goes through `LivelaStore::set_pr_status`, on the web link of the PR; on Linear it is the subtitle of the PR's attachment. On a tracker that keeps them, it also mirrors each PR's GitHub reviews on the open tickets linked to it (`Tracker::record_pr_reviews`: each reviewer's latest verdict; a review list GitHub cut is never mirrored), read-only: GitHub is the source (BR-ASDLC-038); on Livela through `LivelaStore::set_pr_reviews`, point 5.
- **What it never writes**: a status, an assignee, a label, a description, a comment, a review comment; nothing on GitHub.
- **No heartbeat**: a value already recorded is never written again, and each write is signed by `spl-asdlc`, the store's author restored (point 2). The conformance suite checks it with its fact counter.
- **What it reads**: through the App's installation token, the PRs updated after its checkpoint (a bounded number per pass, oldest first) and the PRs linked to tickets still open, in small batches; no person's token and no search API.
- Each surface still asks GitHub when an item is opened (SID-1219, SID-1218): the recorded status is what it shows first.

## 6. Locks and agent sessions (for the coordinator)

- A lock is a fresh token per lock, discreetly visible in the item's activity (a 4-character short code) with the session's name. It lasts 30 minutes for an agent and until the end of the day for a human.
- An MCP session is named after its client at connection, or with the `name_session` tool. A session releases its own locks; another client may release one with the token.
- Locks are advisory: the core's writes do not check them.
- **Decided by the owner (2026-10-07): the bridge writes its transitions whoever holds the lock** (BR-ASDLC-011).
  - It is the only automated writer of state transitions; a person may still move an item in the tracker (spec 09).
  - A lock protects an agent's work on the item's **content**, never its **status**.
  - The bridge neither waits for a lock to be released nor notifies its holder of a transition; the adapter does not read locks.

## 7. No open-item limit: nothing is archived

- At the closure of a cycle the bridge archives what the cycle resolved, on a tracker that counts its open items against a limit (BR-ASDLC-019, spec 05 §11).
- Livela has no such limit. The adapter says so: `archives` is false, and `archive` is a no-op that writes nothing.
- The bridge therefore asks Livela for no archive, and a closed cycle leaves no fact on Livela beyond its transitions and comments.
- The core needs no archive API for the method. An item Livela reports deleted reads as archived, and the bridge never writes to it.

## Socket protocol

How the `spl-asdlc` program, run apart from the Livela runner, reaches the runner's store. The module is `spl_asdlc::tracker::livela::socket` (Unix only); the runner serves the same protocol with it and copies none of it.

- **Transport**: a Unix socket the runner serves on the host. One JSON request per line, one JSON response per line, in order, on a connection the program keeps for its pass.
- **Access**: the socket is its user's alone. The runner creates it with mode `0600` (`socket::bind` does), in a directory only its user may write (`0700`), and the program runs as that user. The server also asks the system who the peer is (`SO_PEERCRED` on Linux, `getpeereid` on macOS and the BSDs) and answers a peer of another user with one error, before it reads a line, then closes the connection (`socket::peer_refusal`); where the system does not say, the socket's mode alone keeps the others out.
- **Line size**: a request line is at most `socket::MAX_LINE` bytes (4 MiB), its newline excluded. The server reads no further: a longer line is answered with an error and the connection is closed, the rest never read nor run. The program refuses to send a longer request, with the same error, and the connection goes on. A line that is not UTF-8 is refused, and the connection goes on.
- **Exactly the slice**: the calls are the methods of `LivelaStore` (point 4), named in snake case (`item`, `create_ticket`, `set_pr_status`…), with their arguments by name, plus `hello`, which answers the server's major. Nothing else: no query, no raw access to the store.
- **Request**: `{"major": <M>, "author": "<participant id>", "call": {"op": "<method>", "args": {..}}}`. `args` is absent for a method with none; `author` is optional, and only the `spl-asdlc` participant's id is accepted there (below).
- **Response**: `{"major": <M>, "ok": <value>}` (the method's value, `null` included) or `{"major": <M>, "error": "<message>"}` (the method's error, or a refusal).
- **Identity**: `swap_author` is not on the wire. The server signs every write with `spl-asdlc` (`bridge_participant`), whoever opened the socket, and gives the store back its previous author after the write itself. The `author` of the request, and the author a write names in its arguments (`author` of `comment`, `log` and `request_decision`, `by` of `withdraw_decision`), may be absent or empty, or `spl-asdlc`'s id; any other participant, a person or another agent, is refused with an error that starts `this socket signs every write as the spl-asdlc participant` and names both, nothing written. A process that reaches the socket therefore never writes as a person: no comment the bridge would read as a person's verdict, no decision request in a person's name. The program's adapter signs every write as `spl-asdlc` (point 2), so it never meets the refusal. A read ignores `author`.
- **Versioning**: every request and response carries `major`, the SPL-ASDLC major of its sender (`socket::MAJOR`, the crate's major). The server reads `major` first: a request of another major, or with none, is refused with an error that names both majors, and its call is never parsed nor run (rule K3TZ). The program refuses a response of another major the same way, and checks the runner's major with `hello` when it connects.
- **The server**: `socket::bind(path)` creates the socket with mode `0600`, an old socket file at `path` replaced; `socket::handle(store, line)` answers one line from any `LivelaStore`, its identity rule included; `socket::serve_stream` and `socket::serve` serve a connection or a listener; `socket::serve_stream_with(stream, answer)` lets a runner that shares its store take its lock per request, and applies the peer check and the line cap whatever `answer` does.
- **The client**: `socket::SocketStore::connect(path)` is a `LivelaStore`; the program builds `Livela::new(store, project, ..)` on it (`spl_asdlc::host::tracker`). A broken socket is the error of a method that returns one; a method that cannot (a list, a capability) stops the pass instead of reading an empty answer.
- **Compatibility within a major**: the program updates itself within its major, while the runner's socket may be older and not know a method added since. A query of what the store offers (`creates_tasks`, `creates_milestones`, `holds_pr_reviews`, `holds_implementation_blocks`, `holds_decisions`, `holds_release_steps`, `creates_blocked_steps`, `removes_web_links`, and `participant_is_human`) that the server refuses as a request it does not understand (an unknown method, `socket::unknown_method`) reads as not offered, the store slice's default (`false`; `None` for `participant_is_human`), and the pass goes on as with a runner that does not implement it: a link the bridge laid stays, as before ASDLC-85SU. A broken socket, or any other refusal, still stops the pass. A method the program calls only once the store offers it (`remove_web_link`, `create_blocked_release_step`) is never sent to such a runner.
- The conformance suite below runs through a real socket, on the in-memory store, as it runs on the store directly.

## Conformance

The adapter's suite (`spl_asdlc::tracker::conformance::run_with`) runs the following steps:

- create a release item with two angle children;
- link a PR URL and find the item back by that URL, and only that item;
- on a store that removes links, link a second PR URL, remove that link twice, and find the first one kept;
- move a child through `in_review → to_deploy → post_deploy → done`;
- set a status and an assignee in one write;
- lay a `blocks` relation and read it from both ends, only in its direction;
- comment twice as `spl-asdlc` and read the thread oldest first;
- describe, label, unlabel, assign and unassign, each read back;
- repeat every write unchanged and check that no fact is recorded and nothing is doubled;
- list by tag;
- cancel what it created, also when a step fails.

The glue passes it on `livela-core`; in this crate, it also passes through the socket protocol, on a real Unix socket served from the in-memory store. Every write is attributed to the `spl-asdlc` participant and visible in the activity log, and the store's previous author is restored after it.

Livela's own replay on its core (`spl_asdlc_contract.rs`) also checks that an item in `validation` still blocks its dependants and is not served by "what's next".
