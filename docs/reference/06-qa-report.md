# 06 — The angle report

On a tracker that offers release steps, every angle writes this report in its step's result field and the coordinator writes the verdict in the consolidation step's result field. The bridge reads them at every pass. No branch, commit, report file or PR exists for a step.

A step's status follows its report (BR-ASDLC-020): Ready, In Progress while its agent works, **To Deploy** once the bridge takes its valid report, back In Progress when that report is missing or no longer valid, Done with the candidate. The consolidation step is created already blocked by every angle step of the candidate, through its implementation: it is served once each is To Deploy, and the blocks are never removed. On a tracker that cannot create a blocked step nor hold one To Deploy (a Livela runner older than them), an angle step keeps its status until the candidate is over; the bridge lays the blocks right after it creates the consolidation, and removes each one when it takes the report.

Every angle of a release QA commits one report in its branch, in `.spl-asdlc/qa/<candidate>/<angle>.json` by default (the directory is `release.record`, `08-configuration.md`). The report is mandatory: an angle that found nothing still commits it with an empty findings list and a `go` verdict. The angle's PR carries this file and nothing else: an angle documents, it fixes nothing (BR-ASDLC-022). The coordinator judges every finding of the merged reports in its verdict (below); the bridge files tickets from the findings the merged verdict accepts and computes the GO from it. The reports and the verdict together are the record of the cycle.

## Schema

```json
{
  "schema": "spl-asdlc/qa-report/4",
  "candidate": "<rc tag>",
  "angle": "<angle key>",
  "item": "<the key of the angle sub-item this report answers, e.g. ABC-123>",
  "verdict": "go | hold",
  "checked": ["<what was actually examined: paths, suites run, scenarios exercised>"],
  "findings": [
    {
      "id": "<angle>-<n>",
      "blocking": true,
      "pre_existing": false,
      "production_evidence": "<production version checked, or why unavailable; explain any worsening>",
      "candidate_changed": true,
      "irreversible_risk": true,
      "priority": "urgent",
      "class": "<the invariant broken, one sentence>",
      "variants": ["<another input, field or path breaking it, with its anchor>"],
      "summary": "<what was observed, one line>",
      "anchor": "<where: path:line, route, screen or scenario>",
      "evidence": "<in what context: how it was met, what it looks like, output or a screenshot path in the evidence pack>",
      "testable": true,
      "proposed_test": "<test name or description>"
    }
  ]
}
```

`item` names the angle sub-item, never the reviewer: a report is committed to the repository, which carries no instance data (BR-ASDLC-001), and the tracker already knows who holds the sub-item. The bridge reads the reviewer from the tracker when it needs one, never from the report. A report merged before `item` existed carries a `reviewer` field instead; the bridge still accepts it and ignores the field.

A report merged before findings were blocking or not (`spl-asdlc/qa-report/1`: a `severity` of `blocker`, `should-fix` or `nit`, a `fixed_in_branch`, a `go-with-note` verdict) is still read from the merged history: a `blocker` as blocking, a `should-fix` or a `nit` as non-blocking, `go-with-note` as `go`, and a finding it marked `fixed_in_branch` is not filed. Schema `spl-asdlc/qa-report/2` stays valid without class metadata, including for an open PR begun before the upgrade. Schema 3 also stays readable as before. New reports use schema 4. In all supported versions, `class` and `variants` are optional on non-blocking findings and validated when present: a non-empty string, and an array of non-empty strings respectively (an empty array is valid). In schemas 3 and 4 both fields are required on a blocking finding.

## Candidate provenance and priority

At a release candidate, a finding is blocking only when both conditions hold: the candidate introduces or worsens it compared with production, and shipping it risks user data loss or an irreversible action or harm to the user. Every other finding is non-blocking, regardless of angle, PR grade or seriousness. A pre-existing security finding is non-blocking. Record `pre_existing` (true, false, or null when unknown), `production_evidence` (the production version checked, or why it could not be checked), `candidate_changed`, `irreversible_risk`, and `priority`. A worsened production defect uses `pre_existing: false` with evidence of the worsening. When provenance is unknown, only a finding touching code changed by the candidate can count as introduced. Propose `urgent` for a major security problem or a data-loss risk already in production, `high` for a broken flow or a wrong result the user relies on, otherwise `normal`. Accepted non-blocking urgent/high findings are Ready, assigned to `release.fix_assignee` (unassigned when unset), labelled `qa-finding` and with the release label, related to the release issue and never blocking it; normal ones stay in Triage.

The bridge only reduces a report’s proposed blocking status with this test: it never promotes a non-blocking finding. It also reduces `hold` to `go` when no qualifying blocker remains. The coordinator can propose a different blocking status or priority, with a reason, subject to the same test.

## Rules

1. `checked` is never empty: "found nothing" is not "did nothing". A report with an empty `checked` is invalid and the bridge refuses the angle PR.
2. Each finding is `blocking` (`true`: the release must not ship with it) or not (`false`: real, to fix later). The verdict follows: `hold` when at least one finding is blocking, `go` otherwise. A finding carries no severity and no fix: the angle fixes nothing.
3. A finding the merged verdict accepts as blocking becomes an **urgent fix ticket**: in Ready, assigned to `release.fix_assignee` (unassigned, taken by role, when the key is unset or unknown to the tracker), labelled with the release label, carrying the blocker marker, and `blocks` the release issue, so that while it is open there is no GO; its fix merged to the release branch makes the next candidate. Whether a finding is blocking is the verdict's, which may change the report's, with a reason. A rejected finding files nothing. The bridge writes nothing back into the report or the verdict: the finding marker on the ticket (candidate, angle, finding id) carries the mapping.
4. A finding the merged verdict accepts as non-blocking becomes an ordinary ticket **logged for later**: in Triage, labelled `qa-finding` and with the release label, normal priority, unassigned, related to the release issue. Exception: a schema 4 urgent/high finding is Ready at that priority and assigned to `release.fix_assignee` (unassigned when unset); it is still related, never `blocks` and never carries a blocker marker. Every finding's ticket is created by the bridge, once, idempotently (keyed by candidate, angle, finding id, whatever became of the ticket), with a full contract (BR-ASDLC-012): a goal, non-goals, the finding under `## Acceptance criteria` as the report gives it, and `No new rule.` under `## Business rules`. There is no nits ticket.
5. A finding is documented, not solved (BR-ASDLC-013): `summary` says what was observed, `anchor` where, `evidence` in what context (how it was met, what it looks like), as faithfully as possible, since whoever takes its ticket up has those words alone. `evidence` may end with a fix that is already obvious; nobody hunts for one. The bridge copies the three into the ticket's criterion, each collapsed to one line.
   Every blocking finding names its `class`, the invariant broken in one sentence, and the `variants` seen in the current state: other inputs, fields or paths breaking the same invariant, each with its anchor (empty when none seen). No exhaustive search is required. When a candidate fixes an earlier finding, check the fix against that class, not only the original example. Its fix ticket asks for the invariant to hold on every path, including the listed variants; its non-goal is "Anything outside the finding's class". Each variant becomes a "no longer reproduces" acceptance criterion, along with "The PR states the invariant it enforces and where it is enforced".
6. Every `testable: true` finding names a `proposed_test`; the ticket that fixes it carries that test as an acceptance criterion.
7. A red CI suite is not a finding: it is the gate's job.

## The verdict

New verdicts use schema 2; schema 1 remains readable with its historical rules. Schema 2 cannot hold a release without an accepted finding satisfying the candidate test.

Once every angle report of a candidate is merged, its coordinator commits the **verdict** at `release.record` rendered for the candidate with the reserved key `consolidation` (`.spl-asdlc/qa/<candidate>/consolidation.json` by default; no release angle may take that key), from the branch `qa/<candidate>/consolidation`, in a PR to the release branch that names the candidate's consolidation item and carries the verdict and nothing else (rule V7QD).

```json
{
  "schema": "spl-asdlc/qa-verdict/2",
  "candidate": "<rc tag>",
  "item": "<the key of the consolidation item this verdict answers>",
  "verdict": "go | hold",
  "between_angles": "<what was checked across the reports: a concern no angle owned, two angles that each assumed the other covered it>",
  "findings": [
    { "angle": "<angle key>", "id": "<finding id>", "decision": "accepted", "blocking": true, "priority": "urgent", "irreversible_risk": true, "variants": ["<additional variant with its anchor>"], "reason": "<optional for an accepted finding>" },
    { "angle": "<angle key>", "id": "<finding id>", "decision": "rejected", "reason": "<why: required>" }
  ]
}
```

1. Every finding of every merged report of the candidate is judged exactly once, by its `angle` and `id`; a finding no merged report has is refused. `findings` is empty only when no report found anything.
2. An accepted finding says whether it is `blocking`, which may differ from its report's, with a reason; an optional `priority` overrides the report (urgent, high or normal), also with a reason; an optional `irreversible_risk` (`true` or `false`) overrides the report's for a schema 4 finding, also with a reason when it differs, and the candidate test reads it instead of the angle's (it never makes a pre-existing finding block); a rejected finding always carries its `reason` and is never blocking.
   An accepted blocking judgment may add `variants` (an array of non-empty strings, each including an anchor); the bridge appends these to the report's variants in its fix ticket. An optional non-empty `class` supplies the invariant if the report did not name one (for example, a finding promoted to blocking); do not narrow an existing class. These fields are validated when present, and older verdicts remain valid.
3. `between_angles` is never empty, as a report's `checked`.
4. The verdict is `hold` when it accepts a blocking finding; a `go` with an accepted blocking finding is invalid. For schema 4 findings the bridge applies the two-condition test even to a coordinator override, with the verdict's `irreversible_risk` when it gives one, and reduces a hold with no remaining blocker to go. A historical verdict without schema 4 findings retains its earlier semantics.
5. `item` names the consolidation item, never a person or an agent (BR-ASDLC-001): the verdict's commit and the tracker say who.

The bridge merges the verdict PR when the verdict is valid, every angle PR of the candidate is merged, its author is one of `release.coordinators` or one of them approved it at its head, its required checks are green and it is up to date; what else keeps it from the merge is said once per head, on the PR. At its merge it files the accepted findings (rules 3 and 4), each once, and moves the consolidation item to Done. The GO of a candidate with QA angles needs its merged verdict `go` (`05-release-cycle.md` §8), and a merged verdict counts only when one of `release.coordinators` authored it or approved it at its merged head, or the bridge's App merged it: a verdict PR merged by hand by anyone else gives no GO. A finding filed with the wrong weight is still requalified (`09-requalification-and-human-gestures.md`).

## The verdict given in the tracker

A person who coordinates the release may give the verdict from the tracker instead of committing it: the bridge commits it for them (rule 2W8R). Two comments on the candidate's coordination item carry it, on every tracker alike (a comment is a comment: Livela and Linear work the same).

**The request**, posted by the bridge once every angle PR of the candidate is merged and while the coordination item is open, once per candidate. It opens with the marker `<!-- spl-asdlc:verdict-request candidate=<rc tag> -->` (written as inline code on a tracker that drops HTML comments) and carries every finding of every merged report, as the reports give them, in a fenced `json` block, so that a tracker can render it as a form:

```json
{
  "schema": "spl-asdlc/verdict-request/1",
  "candidate": "<rc tag>",
  "item": "<the key of the coordination item>",
  "findings": [
    { "angle": "<angle key>", "id": "<finding id>", "blocking": true, "class": "...", "variants": [], "summary": "...", "anchor": "...", "evidence": "...", "testable": true, "proposed_test": "<name or null>" }
  ]
}
```

The block's strings escape `<`, `` ` `` and the `:` of `spl-asdlc:` (`<`, ```, `:`): the same values, with no fence ended and no marker forged by a report's text.

**The verdict**, posted back by a person: a comment that opens with the marker `<!-- spl-asdlc:verdict candidate=<rc tag> -->` (or the same token as inline code) and carries the verdict above (`spl-asdlc/qa-verdict/2`, its `item` the coordination item) in a fenced `json` block, the first of the comment.

1. The bridge reads the latest verdict comment whose author the tracker says is a person (Livela: a human participant; Linear: a user, with no bot actor) and whom the configuration names: the owner (`owner.tracker_user`), the release's consolidation assignee (`release.coordinator_assignee`), or a `release.coordinators` login that `review.coordinator_assignees` maps to a tracker participant. Holding the coordination item's assignee field is not enough: anyone who can write to the tracker can set it. A verdict comment of any other author (an agent, an app, another person, the item's assignee included) is ignored and told once, on the item, why. An agent commits its verdict in its own PR, as above.
2. A valid verdict is committed unchanged: the bridge creates the branch `qa/<candidate>/consolidation` from the release branch's tip, puts the verdict file on it, and opens a PR to the release branch that names the coordination item. The bridge merges that PR by the rules of any verdict PR, its author being the bridge itself, on the strength of the signed comment: it counts as the coordinator's only while the PR's file is the verdict signed.
3. An invalid verdict is told once, on the item, with its validation errors; nothing is committed. A verdict PR from the branch that the bridge did not open is never written to: the bridge says so once.
4. A newer signed verdict before the merge replaces the file on the same branch, one more commit; once the candidate's verdict is merged, the bridge commits no other.

## Prompts

The angle protocols are documentation (`docs/agents/review-release.md`, one base plus one short file per angle: security, design, product, maintainability). A project may add angle notes in `.spl-asdlc/angles/<angle>.md`. The report schema above is what every protocol ends with. The bridge embeds the base protocol, the angle's file and the schema and rules above in each angle sub-item and consolidation item of a candidate (the consolidation item also carries the verdict's schema and rules), and links the project's notes (BR-ASDLC-015, `05-release-cycle.md` §3): the protocol and the angle's file at the version of spl-asdlc the project is pinned on (BR-ASDLC-032), the schema and rules as the bridge itself checks them.
