# H7QW — Only candidate-introduced irreversible harm holds a release

Status: Enforced

## Rule

A release QA finding blocks only when the candidate introduces or worsens it compared with production and shipping risks user data loss or an irreversible action or harm. Unknown provenance counts as introduced only on code the candidate changed. Pre-existing security findings never block. Other accepted findings become related, non-blocking tickets: urgent for major security or existing data-loss risk, high for major functional bugs, normal otherwise. Urgent/high tickets are Ready for the release fixer, normal tickets Triage. Consolidation applies the same test and records a reason for blocking/priority changes. PR review grades are unchanged. Historical schemas retain their semantics.

## Evidence

ASDLC-B7DY: the owner asks releases to flow, holding only new irreversible harm.

## Test

`method::release::report::candidate_harm_tests::candidate_test_only_reduces_blocking_and_requires_production_evidence`, `method::release::verdict::candidate_harm_tests::consolidation_can_change_priority_with_reason_but_cannot_expand_candidate_holds`, `tick::release_tests::candidate_harm::only_new_irreversible_harm_blocks_and_serious_findings_are_ready`, `method::release::report::candidate_harm_tests::schema_three_still_reads_as_before`.
