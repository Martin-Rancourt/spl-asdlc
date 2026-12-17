# F7ED — The release note is written once, for the candidate that passes its QA.

Status: Enforced

## Rule

On a tracker that holds release steps, the bridge creates a candidate's release-note step (and its review step when `release.note_reviewer` is set) only at the pass that finds every other GO condition of that candidate holding: green gate, every angle done, the coordinator's verdict `go`, no open blocker of the release. A candidate that fails (red gate, `hold` verdict, open blocking finding) never gets one. A candidate with no QA angle gets it with its green gate; a later pass under the lighter policy when that pass's own conditions hold; a forced GO (rule HG23) at the pass that reads the request. The GO still waits for a counted, valid note and its approval. A note step the bridge cannot create is said once on the release item and retried at every pass, never a silent hold.

## Evidence

Owner's decision of 2026-12-16 (ASDLC-MHAD): a note written with the QA steps was thrown away whenever the candidate failed, and written again for the next one.

## Test

`tick::release_tests::release_scenarios::the_note_step_comes_after_the_go_verdict_and_the_go_waits_for_it`, `tick::release_tests::release_scenarios::blocking_finding_holds_then_fixed_next_candidate_reaches_tag`, `tick::release_tests::release_scenarios::with_no_qa_angle_the_note_step_comes_with_the_green_gate`, `tick::release_tests::release_scenarios::a_candidate_with_a_red_gate_gets_no_note_step`, `tick::release_tests::release_scenarios::a_lighter_later_pass_gets_its_note_step_once_its_verdict_is_go`, `tick::release_tests::release_scenarios::a_note_step_that_cannot_be_created_is_said_on_the_release_item`, `tick::release_tests::release_scenarios::a_note_review_that_rejects_or_predates_the_note_holds_the_go`, `tick::release_tests::forced_go::with_release_steps_a_forced_go_waits_for_the_note_then_publishes` (unit test job).
