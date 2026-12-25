# SPL-ASDLC in ten minutes

SPL-ASDLC is a delivery method for software written by agents, with the tooling that applies it. This page is the method: what happens to a ticket, what the bridge does, how a release goes, which parts are optional and how a person takes any step over. The files in `docs/reference/` give the same rules with every detail, for whoever implements or operates the bridge; this page is authoritative when they differ.

## The idea

Agents write the code. A deterministic program, **the bridge**, keeps the tracker and GitHub in step. It reads GitHub facts (branches, PRs, checks, tags, releases) at a regular interval (Livela runs it on its own; with another tracker, a timer on a host the project chooses does), moves the tickets, merges what may be merged and drives the release. CI only produces facts and never writes to the tracker.

Everything the method needs in a repository lives in one folder, `.spl-asdlc/`:
- `config.toml`, the project's configuration;
- `business-rules/`, one file per rule;
- `qa/`, the reports of release QA;
- `process.md`, the procedure every agent follows, copied from the method at the version the project's workflows pin and never edited in the project (`docs/agents/process.md`).

The rest of the repository is organised as the project likes. Its agent file, `AGENTS.md`, points to `process.md` and adds the project's own instructions around it; on a conflict, the page wins.

There is one procedure. A project's configuration says which optional steps it has (PR review, release QA), never how a step works: an agent reads the configuration and skips the steps it leaves out.

## From ticket to To Deploy

```mermaid
flowchart LR
  B["Backlog<br/>(refined or not)"] -->|a person releases it to agents| R(Ready)
  R -->|"the implementer starts it<br/>(agent or person)"| P(In Progress)
  P -->|the PR is opened| V(In Review)
  V -->|"CI green, then the reviews<br/>if configured"| M{Merged by the bridge}
  M -->|something to deploy| TD(To Deploy)
  M -->|nothing to deploy| D(Done)
```

**Backlog.**
- A ticket starts in Backlog. Refinement turns it into a contract:
  - a `## Goal`;
  - `## Acceptance criteria` written as checkboxes;
  - a `## Business rules` section, which may say "None.".

  A `## Non-goals` and a `## Release note` paragraph are recommended.
- `spl-asdlc ticket check` judges the contract.
- A refined ticket stays in Backlog and is marked refined: a label in Linear, a `refined` field Livela computes from the description (a goal, at least one acceptance box, a `## Business rules` section with text, "None." when there is no new rule, and a release note: what `spl-asdlc ticket check` asks for), which nobody writes in Livela.

**Ready.** A person moves a refined ticket to Ready when it may be taken. Implementing agents take work from Ready only, so Ready is how a person controls what agents work on, and when.

**In Progress.** Whoever starts the ticket, agent or person, moves it to In Progress. With Livela, the agent's verb ("implement the next ticket") does it.

**Check as you go.** The implementer checks each box of the ticket as soon as it is done, acceptance criteria and business rules included, never at the merge: the ticket shows its real progress. A box that becomes moot is checked too, with a comment on the ticket saying why. A checked box is the implementer's declaration that the PR's code delivers the criterion, not that it is already in effect: a box is never left open until this PR, another PR or a release is merged or deployed. Every box checked is the signal that the PR is ready for review. What can only be observed in production is written under `## Post deploy`: those boxes are the exception, they stay open until they are verified in production.

**In Review.** The ticket moves to In Review as soon as its PR is opened.
- CI runs first: the project's own checks, plus the method's PR-title and guard checks, gathered in one `required-check`. The guards also refuse a PR whose `.spl-asdlc/process.md` is not the page of the pinned version.
- Once CI is green, the configured reviews start, if any (below).
- The review verifies every checked box against the diff: the code delivers the criterion. A box checked but not really done is unchecked, with a comment on the ticket saying what is missing; the bridge then sends the PR back to draft and the ticket to its implementer, In Progress.

**One ticket ships in one PR.** If a technical constraint requires splitting the work, use sibling tickets linked through `blocked by`, each with its own PR. Every box outside `## Post deploy` must be checked before ready; the bridge sends a PR with unfinished work back to draft and lists what is missing on the ticket. Every PR stands alone and starts from `main`.

**A draft PR is out of the flow.** The bridge ignores it entirely: it moves no ticket for it, opens no review for it, never merges it, does not read its CI, and counts it for nothing among the ticket's PRs. No CI runs on a draft, so a draft costs no runner minute; marking it ready starts its CI. When marking it ready ran nothing (GitHub may fold a push in draft and the ready event into one run with the draft's payload, every job skipped), the bridge sees a ready head with no real verification and nothing running, returns the PR to draft and marks it ready once for that head, with a comment, so that the CI runs (ASDLC-GSTY). A person takes a PR out of the flow by putting it in draft, and back in by marking it ready; a review already open stays as it is and goes on once the PR is ready again.

**Merge.** When CI is green, the reviews are done and their fixes are in, the bridge merges the PR (squash, as the GitHub App) and says on the ticket which conditions held: green, approved when the PR had a review, up to date with `main` when the project requires it. The ticket moves to **To Deploy**: it is on `main`, waiting for the next release. A ticket with nothing to deploy, such as documentation, goes straight to **Done**; the closure of the release that ships its PR archives it with the release's tickets. A merge that leaves a box open sends the ticket back to **In Progress**; once that box is checked, with no PR of the ticket open, the next tick moves it on by itself: To Deploy, or Done (Post Deploy while its own `## Post deploy` boxes wait) when its merged work already shipped.

**Business rules.** A rule that holds for the whole product is one file in `.spl-asdlc/business-rules/`, with the name of the test that proves it. One file per rule means two PRs that touch different rules never conflict. A ticket that introduces a rule says so in its contract.

## A ticket that needs design

A ticket whose interface a person designs carries the label `angle/design`, set at refinement or later. Its design is a step inside the implementation, never a review at the end: no PR waits on a person while `main` moves.

1. **First draft.** The implementer does the back end and a first draft of the interface on a plain branch, with no PR, draft or ready: the bridge does not see it, so it opens no review and sends nothing back. The tracker shows the branch linked to the ticket.
2. **The design task.** The implementer pushes the branch, then creates a design task, a child of the ticket, assigned to the owner (the person who designs), naming the branch and what the draft covers. The ticket stays In Progress and is blocked by that task (`blocked by`), so the ticket shows that it waits for the person, and the task is in what waits for them.
3. **Design.** The person works on the design on the same branch, alone or in a design session with an agent, and closes the design task when it is done.
4. **Resume.** Closing the task unblocks the ticket, and it is served again to its implementer, who brings the branch up to date with `main`, finishes the work and opens the PR. The normal cycle follows: CI, then the review, where the `design` angle is reviewed by the designer agent like any angle. No design review task goes to a person on a PR.

## PR review (optional)

Review is configured by angle: security, maintainability, design, or any angle the project defines. Each angle is reviewed by an agent or a person.
- An angle runs on the PRs that touch its paths, or on every PR. For example, a security angle runs on the workflows and the authentication code.
- An angle can also be asked by hand, ticket by ticket: its label `angle/<key>` on the ticket (a design pass, a security check) adds it to every PR of that ticket, on top of the angles the paths bring. Removing the label removes an angle only the label asked for. An angle with no paths runs only so.
- A human review is an angle assigned to a person, who closes its sub-ticket when the pass is done.
- The `design` angle is reviewed by the designer agent: a person's design work is the design step, before the PR (above), never a review round on it.
- Each angle that applies gets a sub-ticket, served to its reviewer.
- A coordinator consolidates the findings and approves the PR. The bridge merges after that approval.

With no angle configured, a PR merges on green CI.

The method's angles are a library: a project activates the ones it wants, may add its own notes to them, and declares an angle of its own under another key. An angle's texts follow the version of spl-asdlc the project's workflows pin: one update of that version brings the new workflows and the new review texts together, and the project sees both in the same PR (`docs/reference/08-configuration.md`, "Angles").

## The release cycle

Every project has one. It takes the tickets in To Deploy, which are already on `main`, to production.

```mermaid
flowchart TD
  C["Cut: release branch from main,<br/>version and CHANGELOG prepared,<br/>first candidate tagged"] --> G{Release CI}
  G -->|red| F["Urgent fix ticket<br/>for whoever fixes release problems"] --> N[Next candidate] --> G
  G -->|green| Q{"QA angles<br/>(if configured, in parallel)"}
  Q -->|a blocking finding| F
  Q -.->|a non-blocking finding| L[Ready urgent/high or Triage normal]
  Q -->|"all done, or none configured"| GO{GO}
  GO --> P["Release tagged and published;<br/>the project's publication deploys;<br/>the branch merged back into main"]
  P --> CL["Closure: each ticket Done,<br/>Post Deploy, or back In Progress"]
```

1. **Cut.** A person dispatches the cut workflow on `main`, or runs `spl-asdlc release cut --open`. It:
   - creates `release/<date>-utc`;
   - computes the next version from the commits since the last release (Conventional Commits: `feat` gives a minor version, `fix` a patch);
   - writes the version files and the CHANGELOG;
   - tags the first candidate, for example `v1.4.0-rc.1`.

   At its next tick, the bridge opens the release issue, assigned to the release coordinator, or to the owner when the project names none, so that no agent that takes unassigned items takes it.
2. **Release CI.** The candidate's tag runs the project's release test suites. When it is red, the bridge opens an urgent fix ticket for whoever fixes release problems. Each fix merged to the release branch makes a new candidate.
3. **QA** (optional). Once CI is green, QA starts: agents or people, several angles in parallel, each reviewing the candidate from its angle and classifying each finding as blocking or not. A blocking finding becomes an urgent fix ticket for whoever fixes release problems, as a red CI does; its fix merged to the release branch makes the next candidate. A finding blocks only for candidate-introduced or worsened user data loss or irreversible harm (H7QW). Other findings become urgent/high tickets in Ready for the release fixer when serious, or normal tickets in Triage; they never block the release. Production comparison evidence and priority are part of report schema 4. After a configured number of candidates, the release goes to its coordinator, or to the owner when the project names none.
4. **GO.** It is computed, never declared:
   - the latest candidate's CI is green;
   - every QA angle is done;
   - no blocking finding is open;
   - nothing but the candidate's own QA reports landed after it.

   On GO, the bridge writes the release note into the release issue, then tags the release (`v1.4.0` in this example) on the candidate and publishes the GitHub release with its CHANGELOG section. The release note announces every PR of the release: a ticket by its `## Release note` paragraph, a PR with no ticket by its own `## Release note` section, or its title; the release's own bookkeeping (merge backs, QA reports, a `chore(release)` PR no ticket describes) is left out. The bridge first writes it when the candidate's QA starts, so a GO given by hand finds it there too.
5. **Publication.** The release starts the project's publish workflow. It checks that the release is the candidate, builds and deploys every target the product has (desktop, mobile, web…), then merges the release branch back into `main`.
6. **Closure.** The bridge judges each ticket of the release:
   - every box ticked: **Done**;
   - only boxes under `## Post deploy` left, which can only be verified in production: **Post Deploy**, where the ticket itself is the validation: an agent checks the boxes it verifies in production, then hands the same ticket to the owner for the rest;
   - anything else open: back to **In Progress**.

   It closes the release issue, sends the release note and archives what the cycle resolved. From then on, `spl-asdlc release status` says that no cycle is in flight and which release closed the last one.

One product has one version: one tag and one CHANGELOG section per release, whatever the number of platforms. Work merged to `main` during a cycle goes into the next release.

## A person can take any step

The bridge automates; it never owns a step.

| Step | By hand |
|---|---|
| Move a ticket | Move it in the tracker. |
| Take a PR out of the flow | Put it in draft; mark it ready to bring it back. |
| Merge a PR | Merge it in GitHub. The bridge moves the ticket at its next pass. |
| Cut a release, cut the next candidate | Dispatch the cut workflow (`open` on `main`, `candidate` on the release branch). |
| Give the GO | Tag the candidate `vX.Y.Z` and publish the release with `gh release create`. The publication accepts it. |
| Publish when a build failed | Attach the built archives to the release, then rerun the merge back (`replay`). |
| Retract a release that deployed nothing | `spl-asdlc release retract vX.Y.Z` when the publication's verification refused it: the release and its tag are deleted, and the next candidate takes `vX.Y.Z`. The bridge does it at its next pass; the command refuses when a deploy or a merge back ran. |
| Fix a failing candidate (code, tests, CI) | Open a PR to the release branch, merge it, then cut the next candidate (`candidate` on the release branch). The merge back brings the fix to `main`. |
| Stop a cycle | `spl-asdlc release abandon`. |
| Pause the bridge for a project | Set the repository variable `SPL_ASDLC_PAUSED` to `true` in GitHub. The bridge writes nothing for the repository, but one comment on the release issue of a cycle in flight; unset or `false`, it acts again. |
| Hold a release's GO | Put the label `hold` (`release.hold_label`) on the release issue in the tracker. The bridge keeps merging PRs and moving tickets, but neither tags nor publishes the release, and `release status` says the GO is held. Remove the label to let the GO be computed again. |

Every command is in `docs/setup/manual-gestures.md`.

## Setting a project up

1. Install the GitHub App on the repository and set its two secrets.
2. Protect `main` with a ruleset that requires `required-check` and the title check, with the App allowed to bypass it.
3. Copy the example workflow callers from `docs/setup/examples/`, then copy `docs/agents/process.md` of the version they pin to `.spl-asdlc/process.md`, and the agent file template to `AGENTS.md`. Each update of the callers' version refreshes the page in the same PR.
4. Copy the configuration template to `.spl-asdlc/config.toml` and adapt it. The installation's identities (the repository, the tracker team, the people) go in it too, or, for a repository that must carry no names (a public one), in `.spl-asdlc/config.instance.toml` on the bridge's host only: list that file in `.gitignore`, so it is never committed.
5. Run the bridge, and check the setup with `spl-asdlc doctor`. With Livela as the tracker, Livela runs the bridge itself: there is nothing to schedule. With another tracker, run the bridge on a timer, at the interval the host chooses.

`docs/setup/README.md` has the details.

## Not there yet

- A GO given by a person's approval comment, and one more QA pass granted from the ticket. Today a person tags and publishes, or raises the configured number of candidates.
- Products whose parts are versioned separately.
- Trackers other than Linear and Livela.
