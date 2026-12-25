# F7ED — The release note is written once per release, while its candidate's QA runs.

Status: Enforced

## Rule

On a tracker that holds release steps, a release has one release-note step (and one review step when `release.note_reviewer` is set), never one per candidate. The bridge opens them at the pass that opens the angle steps of the first candidate whose gate is green (a candidate with no QA angle: with its green gate; a forced GO, rule HG23, on a candidate whose gate is not green: at the pass that reads the request), so the note is written while the QA runs. A later candidate takes the same steps: the bridge records on the note step, once per candidate, the tickets it embarks. The same tickets as the candidate before it keep the note and its approval as they stand; other tickets send the note back, in the same step, put back In Progress with its review: only a note written after that counts. A candidate whose tickets the bridge has not recorded counts no note, fail-closed. The GO still waits for a counted, valid note of the candidate it tags and its approval, and is computed at the pass where the last of the verdict and the note comes in. A note step the bridge cannot create is said once on the release item and retried at every pass, never a silent hold.

## Evidence

Owner's decision of 2026-12-16 (ASDLC-MHAD): a note written with the QA steps of each candidate was thrown away whenever the candidate failed, and written again for the next one; one note per release. ASDLC-8DRJ (2026-12-21): opening that note only after the verdict cost a bridge pass per release (cut → GO 31 min on v2.4.1), so it opens with the angles and is kept from one candidate to the next while the tickets stay the same.

## Test

`tick::release_tests::release_scenarios::the_note_step_opens_with_the_angles_and_a_candidate_with_the_same_tickets_keeps_the_approved_note`, `tick::release_tests::release_scenarios::the_note_step_opens_with_the_angles_and_the_go_comes_with_the_verdict`, `tick::release_tests::release_scenarios::blocking_finding_holds_then_fixed_next_candidate_reaches_tag`, `tick::release_tests::release_scenarios::with_no_qa_angle_the_note_step_comes_with_the_green_gate`, `tick::release_tests::release_scenarios::a_candidate_with_a_red_gate_gets_no_note_step`, `tick::release_tests::release_scenarios::a_lighter_later_pass_takes_the_release_note_step_sent_back_for_its_tickets`, `tick::release_tests::release_scenarios::a_note_step_that_cannot_be_created_is_said_on_the_release_item`, `tick::release_tests::release_scenarios::a_note_review_that_rejects_or_predates_the_note_holds_the_go`, `tick::release_tests::forced_go::with_release_steps_a_forced_go_waits_for_the_note_then_publishes` (unit test job).
