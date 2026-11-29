# 01 — The ticket contract

## Invariants

1. **A ticket is implementable only with a contract**: a **Goal** (what is true once the ticket is done), **Acceptance criteria** (verifiable checkboxes), and **Business rules** (new global rules the ticket introduces, or the sentence that declares there are none). **Non-goals** (what the ticket deliberately leaves out) are recommended, not required.
2. **The contract is verified before the ticket is taken.** Refinement is the step that turns a draft into a contract. A ticket without a goal or without at least one acceptance-criterion checkbox is not served to an implementer; it goes back to refinement, assigned to whoever must complete it.
3. **The contract is every checkbox of the description**, under any heading, plus the checkboxes of the tickets it duplicates. A note that does not commit is written as a plain bullet, never as a checkbox. Content inside fenced code blocks is ignored.
4. **Every box is checked before a PR is ready, except under `## Post deploy`.** The implementer checks each box as soon as it is done, acceptance criteria and business rules included, never at the merge; a box that becomes moot is checked too, with a comment on the ticket saying why. A checked box is the implementer's declaration that the PR's code delivers the criterion, not that it is already in effect: a box is never left open until a merge, a release or a deploy. The review verifies each one against the diff, and unchecks a box not really done, with a comment on the ticket. The bridge returns a PR with unfinished ticket work to draft, its ticket to In Progress, listing the missing lines. A line linked to an unfinished task child counts as unchecked. Marking the PR ready again retries the check.
5. **A section `## Post deploy`** (optional) holds only boxes for which production is the sole place that can prove the criterion and no CI test already covers it. A criterion of that kind is written there, never elsewhere, and it is the exception: what cannot be checked before the merge (an outside account or console, a migration of real data, a behaviour the simulator cannot reproduce, an action to do after deployment), never a check already proved by CI, a look check, a small fix or a repeat per surface (`docs/agents/process.md`, « Refine a ticket », step 4). They are part of the contract and keep the ticket from Done, but a release does not count them: a ticket with only those boxes open goes to Post Deploy at closure, not back to In Progress, and to Done at the tick that finds them all checked.
6. **The release-note snippet is recommended at refinement**, never required. A short paragraph for a human reader that says what the ticket changes for them. It lives in the ticket under `## Release note` and the release note of a cycle is built from these snippets.
7. **A PR is linked to exactly one ticket; a ticket ships in one PR.** A technical constraint requiring several PRs is handled by sibling tickets linked through `blocked by`, each with its own PR. The link is a tracker attachment or a URL on the item, resolved by the bridge from the PR; without one, the ticket id in the PR's branch (`<type>/<ticket-id>-<description>`) or at the end of its title names the ticket, compared without regard to case (BR-ASDLC-036), and the bridge then lays the tracker's link. The links the bridge lays follow the PR: once an open PR no longer names a ticket in its branch, its title or its body, the bridge drops the link it laid on that ticket (the GitHub sync, `livela-contract.md`, on a tracker that removes a link), so that a renamed PR is judged on the links it still has, never held as linked to several tickets by an id it dropped. A link a person laid is never removed, whatever the PR names, and neither is a link of a merged or closed PR. Free text in titles and bodies is never parsed to find a ticket, and an id no item of the project has names none. The items the bridge links to the PR for its review (`04-pr-review.md` §3) are never its ticket: an item is dropped by its marker, and an item whose parent is another item linked to the same PR is dropped whatever its description says, since an agent editing it may have mangled the marker. A PR that several tickets claim is held: the bridge decides nothing on it, never picks a ticket nor removes a link the PR still names, and says so once on the PR and on each linked ticket. Where the tracker has decision requests (Livela), it raises one on each linked ticket, once per PR and per set of linked tickets, so that a ticket left In Progress with its ready PR is not served to its implementer again and again while the PR waits; it withdraws them once a single ticket remains (on that ticket and on each ticket they named) or once the set changes, when a new request names the new set. Elsewhere it comments once on each linked ticket (ASDLC-D8CG).

## The template

```markdown
## Goal
<one paragraph: what is true when this is done>

## Non-goals
- <what is left out, and why if it is not obvious>

## Acceptance criteria
- [ ] <verifiable statement>
- [ ] <verifiable statement>

## Business rules
<"None." or one bullet per new rule, each with its id once promoted to the registry>

## Release note
<one paragraph for the human reader; may be empty for an internal change>
```

## The refinement gate

The bridge offers `spl-asdlc ticket check <item>`: it reads the description and answers *contract complete* or lists what is missing (no goal, no acceptance-criterion box, business-rules section absent). Any runtime may call it before serving a ticket. CI never calls it (CI reads no tracker, `00`): the bridge holds a PR whose ticket's contract is incomplete and says so once on the PR (`04` §2).

On the ticket, the bridge asks the owner (ASDLC-G8M2, H4NC, 58JN):
- On a tracker with decision requests (Livela), it raises one decision request on the ticket, once per PR and per set of missing elements. The request names the PR, each missing element and how to answer, and waits in the owner's decisions queue. When the only gap is `## Business rules`, it offers « No new rule. » as the default answer.
- The answer « No new rule. » (the case and a final period ignored, « None » accepted), while `## Business rules` is missing or empty, is a declaration: the bridge writes `## Business rules` with `No new rule.` into the description (adding the section before `## Release note`, or filling the empty one), and nothing else. The PR goes on at the same tick when nothing else is missing; otherwise a new request asks for what remains.
- Any other answer is left to people: the bridge says once on the ticket that the PR waits for the contract to be completed. It never writes a goal or acceptance criteria.
- Once the contract is complete by any other way, or its missing elements change, the bridge withdraws its open request. Only the PR's latest request is read: an answer is applied once, and a gap that comes back is asked anew.
- On a tracker without decision requests (Linear), it says it in a comment on the ticket, once per set of missing elements. The judgement is deterministic: it reads headings and checkboxes, never the quality of the prose.

## Vocabulary

- **Contract**: the set of checkboxes of a ticket and its duplicates.
- **Open box / ticked box**: `- [ ]` / `- [x]` in the description.
- **No criteria declared**: a ticket with no checkbox at all; it fails the Done gate like an open box does.
