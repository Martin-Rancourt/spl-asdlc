# Manual gestures

The bridge automates every step of the flow, and is never the only actor able to perform one (BR-ASDLC-021). This page gives, for each step, the exact command or GitHub click to do it by hand, and what the bridge does at its next tick. The normative list of gestures, and what a step done by hand implies, is spec 09's audit (`docs/reference/09-requalification-and-human-gestures.md`, "Every step can be done by a human in GitHub"); this page is its runbook: it adds the commands and clicks, and the gestures a step done by hand needs on the way (rerun the gate, publish when the publication's build failed, dismiss a review, hold a PR back).

Conventions:

- `OWNER/REPO` is the repository; every `gh` command takes `--repo OWNER/REPO`, or runs from a checkout of it.
- `<release branch>` is the cycle's release branch, `release/<stamp>-utc`; `<rc tag>` and `<release tag>` follow the patterns of `[release]` in `.spl-asdlc/config.toml`.
- The workflow file names are the defaults of `[release]` (`cut_workflow = "release-cut.yml"`, `gate_workflow = "release-gate.yml"`) and of the example callers (`docs/setup/examples/`): use the project's own names when they differ.
- The bridge's verbs (`spl-asdlc release ...`, `spl-asdlc tick`) run where the bridge runs (`bridge.md`), with its configuration, its instance overlay and its credentials.
- Who may merge or push where is the rulesets' decision (`repository.md`). A gesture the ruleset refuses is not worked around: the ruleset is changed, or the step is left to the bridge.

Before a gesture, see what the bridge sees: `spl-asdlc tick --dry-run` prints what the next tick would do, each held PR on a line `waiting: pr#<n> <reason>`, and `spl-asdlc release status` prints the GO decision and its inputs (exit 1 when there is no GO).

## Merge a PR

When the bridge holds a delivery PR (the `waiting:` line says why) and a person decides to merge it anyway:

```sh
gh pr view <n> --repo OWNER/REPO --json headRefOid --jq .headRefOid
gh pr merge <n> --repo OWNER/REPO --squash --delete-branch --match-head-commit <head sha>
```

Or in GitHub: the PR, **Squash and merge**. Use the merge method `[review]` configures (squash by default). An angle PR into the release branch is merged as a merge commit (`--merge`), as the bridge merges it.

**The bridge, next tick**: the sweep sees the PR merged and gives the ticket the same transition the bridge's own merge would have (`docs/reference/04-pr-review.md` §7, §10), once, with a comment that names who merged; the PR's review round closes. The ticket goes To Deploy when every box is ticked and no other PR of it is open, or Done when it has nothing to deploy. For an angle PR, the release pass reads it from the PRs merged into the release branch: its sub-item Done, the findings of its report filed, once each.

## Open a release cycle

```sh
gh workflow run release-cut.yml --repo OWNER/REPO --ref main -f action=open
```

Or, on the bridge's host, `spl-asdlc release cut --open`, which dispatches the same workflow. In GitHub: **Actions**, the cut workflow, **Run workflow** on `main`, action `open`. Add `-f dry_run=true` to print the plan and push nothing.

**What follows**: the cut prepares the release on the new branch (`spl-asdlc release prepare`: the version from the commits since the last release, the version files, the CHANGELOG section that is the release notes, all in the run's log), commits `chore(release): v<X.Y.Z>` and pushes the branch with its first candidate; the tag push starts the gate. A range with nothing to release refuses the run and creates nothing. **The bridge, next tick**: it creates the release issue, the candidate record and the labels.

To see the version and the notes before opening, in a checkout of `main`: `spl-asdlc release prepare --repository OWNER/REPO --dry-run --notes notes.md` (or the dispatch with `-f dry_run=true`). To force a version, add `-f version=<X.Y.Z>` to the `open` dispatch: the cut passes it to `release prepare --version`, which refuses a version that is not above the last release (the example caller declares the input; a caller without it cannot force one).

## Cut a candidate

```sh
gh workflow run release-cut.yml --repo OWNER/REPO --ref <release branch> -f action=candidate
```

Always on the release branch, never `--ref main`. Or `spl-asdlc release cut` on the bridge's host. Never push an RC tag by hand: a hand-pushed tag skips the cut's checks (one cycle at a time, the release class in the annotation).

**What follows**: the tag push starts the gate. **The bridge, next tick**: the candidate record, its labels, the previous candidate's consolidation item Done; once the gate is green, the angle sub-items and the brief.

## Rerun the gate

The gate auto-rerun caller (`release-gate-auto-rerun.yml`) reruns a red gate run once by itself, when its suites never reported or every failed suite is an unexpired known flake. Any other rerun is by hand, on the gate's run for the RC tag:

```sh
gh run list --repo OWNER/REPO --workflow release-gate.yml --branch <rc tag> --limit 1
gh run rerun <run id> --repo OWNER/REPO --failed
```

Or in GitHub: the run, **Re-run jobs**, **Re-run failed jobs**. Never dispatch the gate workflow to rerun it: a dispatch is for diagnostics and certifies nothing.

**The bridge, next tick**: it reads the run on the tag. Green: the angle sub-items, the brief, and the gate-fix tickets the green run made moot closed. Red once the rerun settled: one urgent gate-fix ticket under the release issue, if there is none yet.

## Tag and publish the release by hand

A person the tag rulesets let tag may give the GO instead of the bridge, and takes it on themselves: the computed conditions (angles merged, no blocker, no resolved blocker's fix missing from the candidate, the candidate the branch's tip) are the bridge's, and only the publication's own checks still hold (the candidate's gate green, the release tag on the candidate's commit, or on a commit that adds nothing but its own QA reports).

```sh
git fetch origin --tags
git tag -a <release tag> <latest candidate tag>^{commit} -m "Release <release tag>"
git push origin <release tag>
git show <latest candidate tag>:CHANGELOG.md | awk '/^## \[?<X.Y.Z>[] ]/ {on=1; print; next} /^## / {on=0} on' > notes.md
gh release create <release tag> --repo OWNER/REPO --title "<product> <X.Y.Z>" --notes-file notes.md
```

The notes are the version's section of the CHANGELOG the cut committed: copy it whole. The release issue already carries the release note: the bridge wrote it at the candidate's brief (`docs/reference/05-release-cycle.md` §12).

**What follows**: the publication runs on the published release; it accepts a release published by the App or by a human account, refuses any other bot, and says which (`go-published-by-kind`, its summary). **The bridge, next tick**: a tag a person pushed on the candidate is taken as done, the bridge then only publishes the release; once the release is published it tags and publishes nothing more and posts no GO of its own; it closes the cycle from the published release, and its closure comment records who published it.

## Patch when the bridge is down (break-glass)

When the bridge itself is broken and cannot ship its own fix (it stopped, it cannot dispatch the cut, its tick fails), the fix is first merged into the default branch by hand ("Merge a PR"). Then one command, in a clean checkout of the repository, prepares the patch without the bridge and without any workflow:

```sh
spl-asdlc release patch --break-glass --commit <merge commit sha> [--commit <sha>…] \
  --test '<the project's tests>' [--test '<more>'] [--from <release tag in production>] [--repository OWNER/REPO]
```

It fetches the remote, then refuses the whole patch, before any branch is made, when a commit is not on the remote's default branch (never merged, or only local) or is already in production: nothing unpublished leaves by the side door (business rule L7BG). Otherwise it opens the release branch `<branch_prefix><stamp>-utc` from the release tag in production (`--from`, by default the highest release tag), cherry-picks the commits with `-x` in the order the default branch took them, prepares the patch version (`release prepare`: the version files, the CHANGELOG, the notes written in the git directory), commits `chore(release): v<X.Y.Z>`, and runs each `--test` in the checkout. A commit that does not apply removes the branch; red tests leave it for inspection; neither pushes anything.

It **stops before the tag**: it pushes nothing and creates no tag, and prints what the patch carries, the tests that passed, and the exact commands of the go. A person reads them and, on their go, runs them: push the branch, tag and push a candidate on the release commit and wait for its gate to be green (the publication deploys only such a candidate), then tag the release commit (the annotation carries `Release-Patch-From:` so that the publication treats it as a patch), push the tag, publish the GitHub release with the notes file. Run them one at a time, never chained with `;`: a refused push must stop the rest.

**The go in one command, `--publish`.** Add `--publish` and the command gives the go itself, once the tests passed, with the identity `gh` is logged in as (`GH_TOKEN`), in this order:

1. it reads the rules on the release branch (`GET /repos/OWNER/REPO/rules/branches/<branch>`, then each ruleset's `current_user_can_bypass`): a rule that would refuse the push (required status checks, creation…) and that this identity cannot bypass refuses the go before anything is pushed, and names the ruleset; rules it cannot read are left to the push;
2. it pushes the release branch;
3. it tags the first free candidate of the version (`release.candidate_tag`, `rc.1` usually) on the release commit, with `Release-Patch-From:`, and pushes it: the gate (`release.gate_workflow`) runs on it;
4. it waits for the gate's newest push run on that candidate to be green (up to 90 minutes; a red run is watched five minutes more, for the gate's auto-rerun);
5. only then it tags and pushes the release, and publishes the GitHub release.

Any refusal stops before the release tag, and says what is already pushed and the commands that finish the go once the cause is fixed: nothing is ever half published. Set up once, so that no person is needed:
- the identity that runs the patch (an agent's App, or the bridge's) is in the **bypass list** of every ruleset that covers the release branches and the release tags (Settings → Rules → Rulesets → Bypass list, "Always allow");
- the publication accepts the release as a GO: published by the bridge's App, a human account, or an App the owner names after the bridge's in the publish caller's `go-publisher-login`, comma-separated (`<bridge app>,<break-glass app>`); such an App's release is a GO only when its tag annotation carries `Release-Patch-From:`, as the patch writes it, so it can ship a break-glass patch and never another release.

Record the go on the fix's ticket.

**What follows**: the publication runs on the published release as for "Tag and publish the release by hand", and merges the patch's branch back. **The bridge, once repaired**: the version is published, so it tags and publishes nothing more for it. The patch had no candidate nor release issue: read the fix's ticket after the next tick, and move it as "Move a ticket by hand" says when the bridge left it behind.

## Publish by hand when the publication's build failed

When the build jobs of the publication run produced their artifacts and only the attach to the release failed. A transient failure needs no gesture: `gh run rerun <run id> --failed` reruns the failed jobs and the stages after them, the merge back included. A build job that failed left no artifact: rerun it first.

1. Download the run's build artifacts; each lands in a folder of its own, gathered into one:

   ```sh
   gh run download <run id> --repo OWNER/REPO --dir artifacts
   mkdir dist && find artifacts -type f -exec mv {} dist/ \;
   ```

2. Write the checksums, from inside `dist`:

   ```sh
   cd dist && sha256sum * > SHA256SUMS      # macOS: shasum -a 256 * > SHA256SUMS
   ```

3. Attach the files to the release:

   ```sh
   gh release upload <release tag> * --repo OWNER/REPO --clobber
   ```

4. Merge the release branch back, publishing nothing:

   ```sh
   gh workflow run release-publish.yml --repo OWNER/REPO --ref <release branch> -f replay=true
   ```

**The bridge, next tick**: the release is published; once the replay merged the branch back, the closure runs (see Close).

## Retract a release whose publication deployed nothing

When the publication's verification refused the release (a wiring error, a release published on the wrong commit, by the wrong bot), nothing was deployed: the project's publication job needs the verification and was skipped. The release is not delivered, and its tag must not keep the version from the next candidate. The bridge retracts it by itself at its next tick; to do it at once, on the bridge's host:

```sh
spl-asdlc release retract <release tag> --file <checkout>/.spl-asdlc/config.toml --product <p>
```

It reads the release's publication run (`[release] publish_workflow`, `release-publish.yml` by default, its newest run on the `release` event at the tag's commit) and refuses when the run is still running, succeeded, ran a job past the verification (the project's publication or deployment, the merge back; a build job `[release] build_jobs` lists deploys nothing, and a red one is retracted as a red verification is), was followed by a dispatch (a resume or a replay), or cannot be read or found: nothing then tells that nothing was deployed, and no flag overrides it. Otherwise it comments on the release issue (why, the run's link, that the next candidate takes the version), then deletes the GitHub release and the tag, as the App, which the tag rulesets let bypass them. Run again, it finds nothing to retract.

A person the tag rulesets let delete tags may do it in GitHub instead (`gh release delete <release tag> --repo OWNER/REPO --cleanup-tag`), but leaves no comment on the release issue: cut the next candidate before the bridge's next tick, or it gives the GO again to the same candidate.

**What follows**: fix the cause with a PR to the release branch, then cut the next candidate (Cut a candidate). **The bridge, next tick**: the retracted candidate gets no second GO (`release status` says why); the next candidate's green gate gives the GO again, on the same version.

## Merge back by hand

The close stage opens a merge-back PR from the release branch into the default branch. A person may merge it instead, as a merge commit only, never a squash or a rebase: the release tag's commit must become an ancestor of the default branch.

```sh
gh pr list --repo OWNER/REPO --base main --head <release branch>
gh pr merge <n> --repo OWNER/REPO --merge
```

Or in GitHub: the PR, **Create a merge commit**. Then let the close stage delete the branch, or dispatch a replay (`-f replay=true`, above), which deletes it and publishes nothing. A real conflict is resolved off the release branch, never by bringing `main` into it: `repository.md`, "Release close".

**What follows**: the close stage takes a PR merged while it waits, a branch already held by the default branch, and a branch already merged and deleted as done, and stays green. **The bridge, next tick**: see Close.

## Close

The closure is the bridge's, not a GitHub gesture: it writes the tracker. A person brings about the facts it waits for:

- **the release published**;
- **the merge back merged**: no release branch holds the candidate, and the default branch holds the release tag.

**The bridge, next tick** after both: the closure (the embarked tickets judged, the release note, the release issue closed), then the archiving of what the cycle resolved. A release issue closed by hand in the tracker skips the judging and the archiving.

## Move a ticket by hand

Move it in the tracker. A ticket starts in Backlog; refinement marks it refined and leaves it there, and a person moves it to Ready when agents may take it: implementing agents take work from Ready only. Whoever starts a ticket, agent or person, moves it to In Progress; the bridge never does it for them, since a PR appearing means In Review. The later moves (In Review, To Deploy, Done) follow GitHub facts: the usual gesture is the fact in GitHub (open or merge the PR, check a box), and the bridge moves the ticket at its next tick.

## Take a PR out of the flow

Put it in draft: a draft PR is out of the flow, and the bridge ignores it entirely (it moves no ticket for it, opens no review round, never merges it, does not read its CI, and counts it for nothing among its ticket's PRs); no job of the PR workflow runs on a draft:

```sh
gh pr ready <n> --repo OWNER/REPO --undo
```

Or in GitHub: the PR, **Convert to draft**. `gh pr ready <n> --repo OWNER/REPO` (or **Ready for review**) brings it back into the flow: its `ready_for_review` run is the PR's CI and reports `required-check` (the bridge counts only its success, never the draft run's skipped one), a review round already open goes on where it stood, and the bridge merges the PR once every condition holds again.

**The bridge, next tick**: nothing for the draft, which its report lists as `waiting: pr#<n> it is a draft, out of the flow until it is marked ready`; the ticket stays where it is.

## Dismiss a review

The bridge dismisses an App's request for changes that the coordinator's approval supersedes; it never dismisses a person's, which holds the merge (`waiting: pr#<n> changes requested by <login> (a person; the bridge never dismisses it)`). Its author may review again, or a person with the right dismisses it:

```sh
gh api repos/OWNER/REPO/pulls/<n>/reviews --jq '.[] | select(.state == "CHANGES_REQUESTED") | [.id, .user.login] | @tsv'
gh api --method PUT repos/OWNER/REPO/pulls/<n>/reviews/<review id>/dismissals -f message="<why>" -f event=DISMISS
```

Or in GitHub: the review, its menu, **Dismiss review**, with a message.

**The bridge, next tick**: the request no longer stands; the PR merges if every other condition holds, or the `waiting:` line names the next reason.

## Pause the bridge for a project

When the bridge must not act on a repository for a while (a release to delete by hand before it tags the candidate again, an incident), without access to the host that runs it:

```sh
gh variable set SPL_ASDLC_PAUSED --repo OWNER/REPO --body true
```

Or in GitHub: **Settings**, **Secrets and variables**, **Actions**, **Variables**, a repository variable `SPL_ASDLC_PAUSED` with the value `true`. To resume, delete it or set it to `false`:

```sh
gh variable delete SPL_ASDLC_PAUSED --repo OWNER/REPO
```

**The bridge, next tick**: it reads the variable first, and while it is `true` it writes nothing for the repository, on GitHub or in the tracker, but one comment on the release issue of a cycle in flight, once per setting of the variable; its report says `paused by SPL_ASDLC_PAUSED`, and `spl-asdlc doctor` reports `pause: ok — paused`. Unset or `false`, it acts again where the flow stands. Any other value pauses nothing (`doctor` says it is invalid). The App needs Variables read (`github-app.md`): a variable it cannot read pauses nothing, and the tick says so.

## Hold a release's GO

When the release must not be tagged and published yet, while the rest of the flow goes on: in the tracker, put the label `hold` (`release.hold_label` in `.spl-asdlc/config.toml`) on the release issue.

**The bridge, next tick**: it keeps merging PRs (the angle PRs included) and moving tickets, but gives no GO: it neither tags nor publishes the release. `spl-asdlc release status` says the GO is held, and by which label on which issue. Remove the label to let the GO be computed again at the next tick. The hold label is not the escalation label (`release.escalation_label`), which the bridge adds itself: the configuration refuses the same name for both.

## Abandon a cycle

On the bridge's host:

```sh
spl-asdlc release abandon --file <checkout>/.spl-asdlc/config.toml --product <p>
```

It keeps the tags, merges the release branch back into `main`, cancels the release issue and turns the remaining blockers into tickets. A new cycle starts with Open a release cycle. While a patch is in flight beside the open cycle, name the one to abandon with `--branch <b>` or `--version <X.Y.Z>`: the command abandons that cycle only.

## Requalify a finding

On the bridge's host:

```sh
spl-asdlc release requalify <ticket> --blocking <true|false> --reason "<text>"
```

It makes the finding's ticket blocking (`true`: its `blocks` relation to the release issue, Ready for the release fixer `release.fix_assignee`) or not (`false`: no relation, logged for later in Triage, labelled `qa-finding`), and records who, when and why on the ticket and on the release issue. Its priority is left as it is: change it in the tracker if needed. **The bridge, next tick**: the GO is recomputed.

## Commands a session needs permission for

An AI session (Claude Code, for instance) can take these gestures on the owner's go. The owner allows the command prefixes below, in the permission rules of the session's settings (`permissions.allow` to run without a prompt, `permissions.ask` to confirm each run):

| Rule | Gesture |
|---|---|
| `Bash(gh pr merge *)` | Merge a PR, the merge-back PR |
| `Bash(gh pr ready *)` | Put a PR in draft, or mark it ready again |
| `Bash(git push origin <release tag>)`, `Bash(gh release create *)` | Tag and publish the release by hand, the go of a break-glass patch |
| `Bash(gh workflow run *)` | Open a cycle, cut a candidate, replay the publication |
| `Bash(gh variable set SPL_ASDLC_PAUSED *)`, `Bash(gh variable delete SPL_ASDLC_PAUSED *)` | Pause the bridge for a project, resume it |
| `Bash(gh run rerun *)` | Rerun the gate, rerun a failed publication job |
| `Bash(gh run download *)` | Download a run's build artifacts |
| `Bash(gh release upload *)` | Attach files to a release |
| `Bash(gh api --method PUT repos/OWNER/REPO/pulls/*/reviews/*/dismissals *)` | Dismiss a review |
| `Bash(ssh <bridge host> spl-asdlc release status*)`, `Bash(ssh <bridge host> spl-asdlc tick --dry-run*)` | Read the GO and what the next tick would do |
| `Bash(ssh <bridge host> spl-asdlc release *)` | Cut, requalify, abandon, retract |

The reads (`gh pr list`, `gh pr view`, `gh run list`, `gh run view`, `gh variable get`, `gh api` without `--method`) change nothing. Every rule of the table but the two dry reads is an **outward action**: it merges, drafts, dispatches, publishes, pauses or writes the tracker, on the shared repository, and most cannot be undone (a merge, an uploaded asset that replaced another, an abandoned cycle). A rule only lets the session run the command; each gesture still waits for the owner's go.

## Refresh or return a failing PR

A green PR normally merges as it stands: do not click **Update branch** by reflex. On each pass the bridge attempts every green PR, oldest first, before refreshing or returning failing/conflicting PRs, also oldest first.

For a red PR whose branch does not contain the current base, click **Update branch** in GitHub, or run `gh api --method PUT repos/OWNER/REPO/pulls/NUMBER/update-branch -f expected_head_sha=HEAD_SHA`. This merges the base into its head, pushes and triggers PR CI. The bridge waits for the refreshed head's CI; if it is green it merges normally. If that head still fails, it posts the failing check names and links on the PR and ticket, moves the ticket back to In Progress when no other PR keeps it in review, and runs `gh pr ready NUMBER --undo` to return the PR to draft. The same head/base pair is never refreshed twice while GitHub publishes its asynchronous update. Automatic refreshes are capped at three per PR, counted from the bridge’s own accepted-refresh comments; after that, the implementer merges the latest base locally while fixing CI.

For a conflict, use a clean checkout of the PR branch: `git fetch origin`, then `git merge origin/BASE`. `git diff --name-only --diff-filter=U` lists the conflicting files. The bridge computes the same list in a temporary bare repository with `git merge-tree`, deletes it, and includes the paths in its handback. Resolve the files, commit and push. Run the local build, lint and unit tests, then `gh pr ready NUMBER`. Integration, UI and database suites stay in CI/QA. If a read or write fails, keep the PR visible and retry that step; never hide a PR before its diagnosis is posted.

No runner is required for these gestures. A person may comment, update the ticket, change draft/readiness, refresh, and merge through the same GitHub and tracker state; the bridge reads the result on its next pass.
