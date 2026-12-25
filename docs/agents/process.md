# How to work in a project that runs SPL-ASDLC

This page is the procedure every agent follows in a project that runs SPL-ASDLC: how a ticket is refined and implemented, how a PR is titled, reviewed and merged, how the ticket moves, who closes it and when, and what you never do by hand. It is the same in every project.

SPL-ASDLC delivers this page into the project's repository at `.spl-asdlc/process.md`, at the version the project's workflows pin. Read it there, in your clone. Never edit it: a method check refuses every PR whose copy differs from the pinned version's. The project's own instructions (how to build and test, the folders that need care) are in its agent file, `AGENTS.md`, around this page. When they contradict this page, this page wins.

## One procedure: read the configuration first

There is one procedure. A project's configuration only says which optional steps are present; it never changes how a step works. Before you start, read `.spl-asdlc/config.toml` and skip the steps it leaves out:

| Step | Present when | Absent when |
|---|---|---|
| PR review | `[review]` has `[[review.angles]]` tables | `angles = []` under `[review]`: a PR merges on its CI |
| Release QA | `[release]` has `[[release.angles]]` tables | `angles = []` under `[release]`: a release's GO rests on its CI |
| The release cycle | always | never |

Some keys change a detail, never the procedure: `tracker.no_deploy_label` marks a ticket with nothing to deploy (Done at its merge); `review.require_up_to_date` asks a PR to be up to date with its base before it merges; `release.auto_candidate` lets the bridge cut the next candidate. Who is assigned what may live outside the repository, on the bridge's host: you do not need it, the tracker tells you what is yours.

## The ticket's statuses, and who moves them

The bridge is a deterministic program that reads GitHub and moves the tickets. You move a ticket once: to In Progress, as you start it.

| Status | Who moves the ticket there | When |
|---|---|---|
| Backlog | A person | A new ticket worth keeping. Refinement marks it refined and leaves it there. |
| Ready | A person | When agents may take it. Implementers take work from Ready only. |
| In Progress | You, the implementer | As you start it. The bridge moves it back there when changes are requested on its PR, or when a merged PR leaves boxes open. |
| In Review | The bridge | When its PR is opened (not a draft). |
| To Deploy | The bridge | At the merge, once every box is ticked and no other PR of the ticket is open, or at the next tick when the last box is ticked after the merge: the code is on the base branch and waits for the next release. |
| Done | The bridge | At the closure of the release that ships it. A ticket with nothing to deploy (the no-deploy label) is Done at its merge. |
| Post Deploy | The bridge | At the closure, when only the boxes under `## Post deploy` remain. The ticket itself is the validation, with no sub-task: an agent verifies what it can in production, then hands the same ticket to the owner for the rest (below, "Validate a ticket in Post Deploy"). |

**Who closes a ticket**: the bridge, at the closure of the release that ships it (at its merge when it has nothing to deploy). Never close a ticket yourself, never move it to In Review, To Deploy or Done, and never move a ticket to Ready.

## Refine a ticket

**Input**: a ticket in Backlog. **Output**: the same ticket, still in Backlog, with a complete contract and marked refined, or the owner's questions asked on it ("Ask the owner" below).

1. Read the ticket and everything it links. Identify the one outcome it asks for.
2. Write or fix the **Goal**: one paragraph, what is true when the ticket is done. Not a task list.
3. Write the **Non-goals** (recommended): what a reader could expect and will not get, so that the implementer does not wander.
4. Write the **Acceptance criteria** as checkboxes. Each is verifiable by reading the code, running a command, or looking at a screen, before the merge: it states what the PR's code delivers, not what is in effect once it is merged or released. Each names its proof when it is not obvious. No box for a note; a note is a bullet. A `## Post deploy` checkbox is the exception: use one only for what cannot be checked before the merge (an outside account or console, a migration of real data, a behaviour the simulator cannot reproduce, or an action to do after deployment). Do not add one for a look check, a small fix, or a repeat per surface (Mac, iPhone, Windows). The implementer checks the UI before the PR; a defect found later becomes a new ticket.
5. Write the **Business rules** section: the new global invariants this ticket introduces, each as a bullet that will become a file of `.spl-asdlc/business-rules/` with a test, or "None.".
6. Write the **Release note** snippet (recommended): one paragraph for the person who uses the product; empty only for an internal change.
7. Run `spl-asdlc ticket check <item>` (or apply its rules by hand: a goal, at least one acceptance box, a business-rules section). Fix what it reports.
8. If a decision belongs to the owner, do not guess: ask it on the ticket as "Ask the owner" below says, and stop. Otherwise mark the ticket refined and leave it in Backlog: in Linear, add the `Refined` label; in Livela, nothing to write, its `refined` field is computed from the description and asks for the sections `spl-asdlc ticket check` asks for: a goal, at least one acceptance box, a `## Business rules` section with text ("None." when there is no new rule) and a release note.

Never write an acceptance criterion the implementer cannot prove, and never split a ticket to make it look complete.

## Ask the owner

A question only the owner can answer (a product choice, a trade-off, an unclear requirement) goes through the tracker's decision feature when it has one, so that it reaches the owner's queue of decisions; a comment alone is never seen there.

- **On a tracker with decision requests (Livela)**: raise one decision request per question on the item (`request_decision`, with the item and the question; each question says what must be decided, the options and your recommendation, so that it reads on its own). While a request is open the item waits in the owner's Decisions queue and is in no one's `whats_next`; once it is answered, it comes back to you: read the answer on the item before you go on. Keep the ticket assigned to yourself: raising a decision request never changes its assignee nor its executor, or no one takes it up again after the answer. Never ask only in a comment that lists the questions, and do not add the escalation label: the request is the escalation. A comment may give longer context; the request carries the question.
- **On a tracker without decision requests (Linear)**: write a comment that lists the questions, assign the ticket to the owner (`owner.tracker_user`) with the escalation label (`release.escalation_label`, default `blocked-by-human`).

Then stop the work that depends on the answer; go on with the rest of the ticket where you can, and never write an uncertain product choice into the code or the acceptance criteria. An action you cannot take yourself (a console, a secret, an account) is not a decision: say what is expected in a comment and assign the item to the person who can act. This applies only to such an action, never to a question or a decision, which follow the bullets above.

## Implement a ticket

**Input**: a Ready ticket with a contract. **Output**: a pull request linked to the ticket, with the ticket's boxes ticked as they are met.

1. Read the contract. Then read every item marked as a duplicate of this ticket, including closed items: their description, acceptance criteria and business rules remain part of the contract you implement. If those contracts are incomplete or contradictory, stop and send the main ticket back to refinement with a comment; do not discard a duplicate's requirements or implement guesses. Otherwise move the ticket to In Progress as you start (with Livela, "implement the next ticket" does it when it serves you the ticket). The bridge never does it for you: a branch or a draft PR leaves the ticket where it is.
2. Create a branch from the base the ticket targets: the default branch, or the release branch for a fix during a release cycle (a gate-fix ticket or a blocking finding's fix ticket names it, and its PR's base is that branch). Name the branch `<type>/<ticket-id>-<description>`, all in lowercase: `<type>` is the Conventional Commit type your PR's title will carry (`feat`, `fix`, `docs`, `refactor`, `test`, `chore`, `ci`…), `<ticket-id>` the ticket's id, and `<description>` a few words joined by single hyphens. For the ticket ABC-123, a fix: `fix/abc-123-login-timeout`. The PR guards warn on a branch named otherwise (the method's own branches, such as `release/…`, keep their names). Never stack it on another PR's branch: with a squash merge, a stacked PR carries the other PR's diff into the base under its own merge, and the bridge never sees that other PR, nor its ticket, merged.
3. Work in small commits with Conventional Commit messages. Work in a branch without a PR, or in a draft PR, until the implementation is finished; ongoing work never has a ready PR and never runs CI. Never merge the base into your branch by reflex: a green PR merges as it is. Never write the changelog or a file that tracks progress (`PROGRESS.md` or the like) in a PR: the release note lives in the ticket's `## Release note` and the cut writes the changelog at release; your progress lives in the ticket's comments. Merge the base only when resolving a conflict, when the bridge explicitly hands the PR back for it, or when you resume after the design step (below). Add the tests the acceptance criteria imply. A business rule the ticket introduces gets its file in `.spl-asdlc/business-rules/` and its test in the same branch (a random four-character id of capital letters and the digits 2 to 9, at least one of each, followed by a short lowercase slug, such as `K7QF-green-prs-first.md`; references use the id alone; never allocate sequential ids or maintain a committed index): the bridge does not merge a PR whose ticket states a new rule without a rule file.
   - A decision that belongs to the owner, met while you implement: ask it as "Ask the owner" says (in Livela, a decision request on the ticket; in Linear, a comment, the owner assigned and the escalation label), stop the work that depends on it, and never guess it in the code.
   - A ticket labelled `angle/design` needs design: stop at the first draft and follow "The design step" below before you open any PR.
   - Never add a key to `.spl-asdlc/config.toml` that the bridge installed for the project does not know: it refuses the whole file and stops serving the repository. A new key enters that file once a release that knows it is installed.
4. Tick each box of the ticket, acceptance criteria and business rules included, as soon as it is met: not before, not at the end, never left open until the merge. A box that becomes moot is ticked too, with a comment on the ticket saying why. A ticked box is your declaration that the PR's code delivers the criterion, not that it is already in effect: tick it once the code that delivers it is on your branch, never wait for this PR, another PR or a release to be merged or deployed. Only a criterion that cannot be checked before the merge belongs under `## Post deploy` (« Refine a ticket », step 4): if the contract has one elsewhere, move its line there and say why in a comment on the ticket. A box under `## Post deploy` that you can check before the merge (a look at a screen, say) is checked on your branch like any other: move its line out of that section, tick it, and say why in a comment on the ticket. The review verifies each ticked box against the diff: a box ticked but not really done is unchecked and the ticket comes back to you. The boxes under `## Post deploy` stay open until they are verified in production. Tick a box by changing its `[ ]` to `[x]` and nothing else. Never remove or rewrite a marker line the bridge put in a ticket (`<!-- spl-asdlc:… -->`, or `spl-asdlc:…` as inline code): the bridge finds the ticket by it.
5. Every box ticked is the signal that the PR is ready for review. Before opening a ready PR or marking a draft ready, check that every ticket box outside `## Post deploy` is ticked; a line linked to an unfinished task child counts as unchecked. The bridge lists missing lines, returns the PR to draft and the ticket to In Progress. Complete the work and mark ready again to retry, even on the same head. Run the local build, lint and unit tests only. Integration tests, visual/UI tests, tests touching data or a database, and specialist reviews belong in PR CI or QA. Open the PR when the work is ready, never earlier. Before you open it, run `spl-asdlc ticket check <item>` (or apply its rules: a goal, at least one acceptance box, a business-rules section): the bridge holds a PR whose ticket's contract is incomplete, and says so on the PR and on the ticket. **Title**: a Conventional Commit with the ticket id at the end, such as `fix(scope): summary (ABC-123)`; the PR-title check refuses a title that is not a Conventional Commit. **Body**: the acceptance criteria covered, how to verify, anything the reviewers must know. The ticket id in the branch (step 2) or at the end of the title links the PR to its ticket, whatever the tracker; the bridge compares ids without regard to case, and an id no ticket of the project has links nothing. The tracker's own link works too: in Linear, its attachment or the item URL in the body; in Livela, the item's address `livela://item/<id>` in the body (`tracker.link_fallback = "body-url"`). Opening the PR puts the ticket In Review.
6. Keep CI green. The bridge merges all green PRs first, then refreshes a red PR from its base only when that base is missing from the failing head. A still-red head goes back to draft and to its implementer with the failing checks. A conflict goes back to draft with the exact conflicting files: merge the base, resolve them and push, run the local build/lint/unit tests, then mark ready again. Never refresh a green PR by reflex.
7. With PR review present, the review starts once CI is green: angle reviewers post findings on the PR, and a coordinator answers them, applies the retained fixes on your branch and approves. When the coordinator requests changes, the ticket comes back to you: fix on the same branch, answer the threads, push. With no PR review, the PR merges on its CI.
8. The bridge merges the PR (squash, unless the configuration says otherwise) once CI is green, the review is done and approved when the PR has one, and the branch is up to date when the project requires it. You never merge it.
9. One ticket ships in one PR, with as many commits as needed. If a technical constraint requires a split, create sibling tickets linked through `blocked by`, each with its own PR. Every PR must be deployable on its own and starts from the base (step 2).
10. If a historical merge or a later contract edit leaves boxes open, finish the missing work and tick its criteria. With no PR open, the bridge moves the ticket on at its next tick, To Deploy, or Done or Post Deploy when its work already shipped. Never move it yourself.


## The design step

**Input**: an In Progress ticket labelled `angle/design`, which a person designs. **Output**: first, a branch with the back end and a first draft of the interface, and a design task that blocks the ticket; once that task is closed, the PR, as for any ticket.

1. Implement the back end and a first draft of the interface on your branch (step 2 above), with no PR, draft or ready: the bridge does not see a branch, so it opens no review and sends nothing back while the person works. Tick the boxes the draft meets, as always. Push the branch.
2. Create the design task: a task, child of the ticket, assigned to the owner (`owner.tracker_user`, the person who designs), titled `Design: <ticket title>`. Its description names the branch, what the first draft covers, what is left to design, and how to run it. Then mark the ticket blocked by that task (`blocked by`: in Livela, `add_relation` with `blocked_by`; in Linear, the issue relation). The ticket stays In Progress: never move it, and do not add the escalation label (a design step is work, not a decision). Comment on the ticket that it waits for the design task, and stop.
3. The person designs on the same branch, alone or with an agent in a design session, and closes the design task when the design is done. The closed task unblocks the ticket, which is served to you again.
4. Resume: read the commits the person pushed and the design task's comments, merge the base into the branch (or rebase it), finish what the design leaves to implement, run the local build, lint and unit tests, then open the PR (step 5 above). On the PR, the `design` angle is reviewed by the designer agent like any angle; never ask the person for a design review on the PR, and never open a second design task for the same work unless the person asks for one.

## Validate a ticket in Post Deploy

**Input**: a ticket in Post Deploy: its release is deployed, and only the boxes under `## Post deploy` remain. **Output**: the same ticket, each box you verified in production checked, and assigned to the owner when boxes remain that need a human.

1. Work on the ticket itself. The bridge creates no other item for its validation, and the ticket keeps its assignee: an agent takes it first, the one assigned to it or one asked to validate the project's tickets in Post Deploy. Never move its status.
2. For each box under `## Post deploy`, verify in production what you can verify yourself: a command, a request, a page, a log. Check a box once its check passed in production, never before, and write the proof in a comment on the ticket.
3. When boxes remain that need a human (an account or a device you do not have, a judgment that is the owner's), assign this same ticket to the owner (`owner.tracker_user`), with a comment that names each remaining box and what to check. Do not add the escalation label nor raise a decision request: a validation is an action, not a decision. A real question about what the product should do, found while validating, is asked as "Ask the owner" says.
4. The bridge moves the ticket to Done at the tick that finds every box of its `## Post deploy` section checked; until then the ticket stays in Post Deploy.

## Review, consolidate, release QA

These jobs come as items the bridge creates and serves to their reviewer or coordinator: an angle sub-item of a PR or of a release candidate, a consolidation item. Each item carries its whole protocol under its `## Protocol` section, at the version that created it. Follow that protocol; it says what to leave behind (a review on the PR, a report file, an approval) and what closes the item. Move the item to In Progress as you start it, as any work item, so the tracker shows the review under way. An item that opens its own PR (a release angle's report, a candidate's verdict) is a ticket: move it to In Review once its PR is opened, before you give it back; the bridge closes it, or moves it back to In Progress when something is missing. An item with no PR of its own (a PR review from an angle, a PR's consolidation) is a task: close it yourself once your review is submitted. Never move such an item's status otherwise: the bridge does the rest, from what you leave on GitHub.

## The release cycle

Every project has one. It takes the tickets in To Deploy, already on the default branch, to production.

1. **Cut.** A person dispatches the cut workflow on the default branch: it creates the release branch, writes the version and the CHANGELOG, and tags the first candidate. The bridge opens the release issue, assigned to the release coordinator (`release.coordinator_assignee`), or to the owner when the project names none.
2. **Release CI.** The candidate's tag runs the project's release suites. When it is red, the bridge opens an urgent gate-fix ticket in Ready: implement it as any ticket, with the release branch as the base.
3. **QA**, when present. Angles review the candidate, each on its own angle branch with a report, which the bridge merges with no approval; once every report is merged, the coordinator judges each finding in a committed verdict, `go` or `hold`. An accepted blocking finding becomes an urgent fix ticket on the release branch, an accepted non-blocking one a ticket for later; a rejected one, with its reason, none.
4. **GO.** It is computed by the bridge from the facts, never declared: the latest candidate's CI green, every QA angle report merged, the coordinator's verdict `go`, no blocking finding open. The bridge then commits the release note approved in its step on the release branch, in one commit, tags that commit and publishes the release; no PR carries the note.
5. **Publication.** The project's publish workflow deploys the release and merges the release branch back into the default branch.
6. **Closure.** The bridge judges each ticket of the release: every box ticked, Done; only `## Post deploy` boxes left, Post Deploy, where the ticket is validated in production ("Validate a ticket in Post Deploy"); anything else open, back to In Progress.

Each fix merged to the release branch makes the next candidate: the coordinator cuts it as its protocol says, a person does, or the bridge does with `release.auto_candidate = true`. Work merged to the default branch during a cycle goes into the next release.

## Drafts are out of the flow

The bridge ignores a draft PR entirely: it moves no ticket for it, opens no review for it, never merges it, does not read its CI. No CI runs on a draft. A person takes a PR out of the flow by putting it in draft, and back in by marking it ready. When a ready PR's head has no real verification and nothing runs on it for a while (its `required-check` skipped, or no required check reported), the event that marked it ready ran nothing: the bridge returns the PR to draft and marks it ready once for that head, with a comment, so that its CI runs; if nothing runs after that either, it says so on the PR for a person to check the PR workflow. That round trip is the bridge's: it moves no ticket.

## What you never do by hand

Never, in any project:

- edit `.spl-asdlc/process.md`: the method changes it, through an update of the version the project pins;
- stack a branch on another PR's branch, or open a PR before the work is ready;
- remove or rewrite a marker line the bridge put in an item;
- write a review's findings in the tracker instead of on the PR, unless your item's protocol says so.

A person may take any step of the flow by hand, in GitHub or in the tracker, and the bridge takes the result as done. These steps are the bridge's or a person's, never yours unless the owner gives you an explicit go for that one step:

- merge a PR, or push to the default branch or a release branch;
- move a ticket to Ready, In Review, To Deploy, Post Deploy or Done, or close it;
- move the status of an item the bridge created (angle sub-item, consolidation item, release issue), but the one move its protocol asks of you (In Review for an item with its own PR, Done for a review task);
- cut a release, cut a candidate (but the one your consolidation protocol asks of you), tag or publish a release, or declare the GO.
