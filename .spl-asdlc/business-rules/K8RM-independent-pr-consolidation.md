# K8RM — A coordinator never consolidates its own pull request.

Status: Enforced

## Rule

A PR authored by a configured coordinator is consolidated by another configured agent, whose approval at the PR head suffices for the normal merge. GitHub logins are mapped explicitly to tracker participants; the bridge never derives a participant from an App slug. Only when there is no independent agent does the owner receive the consolidation, with one explanation on the PR across heads. A missing participant mapping is a configuration problem, not an owner escalation.

## Evidence

`src/tick/merge.rs` selects the independent participant and repairs an existing open consolidation assigned to the mapped author. `doctor` reports a project with only one distinct agent coordinator.

## Test

`tick::tests::a_coordinator_author_gets_another_agent_whose_head_approval_merges`, `tick::tests::an_ordinary_author_keeps_the_designated_coordinator_with_a_map`, `tick::tests::an_existing_self_consolidation_is_reassigned_once`, `tick::tests::a_single_agent_routes_to_the_owner_and_explains_once_across_heads`, `tick::tests::an_unmapped_independent_agent_does_not_escalate_to_the_owner`, `doctor::tests::doctor_reports_a_single_agent_even_when_a_person_is_also_listed`.
