# Q7ZN — An item the bridge cannot move on goes to the project's escalation owner, never waits in silence.

Status: Enforced

## Rule

When the bridge has held a PR for the same reason at the same head for `escalation.after_hours` (default 2) or more, and its one ticket has no open decision request and no open item of the bridge served for it, no rule of the method handles the case. The bridge assigns that same ticket to the participant `escalation.assignee` names, in a status in which it is served (Ready; In Progress stays In Progress), with one comment per PR and per head that says what it saw, what it tried, why it cannot act and who had the ticket, and asks the escalation owner to unblock it, give it back to the right assignee, and say whether a rule, a setting or a norm of the method is missing. It creates no item. Without the setting, the comment alone says the stall, and `doctor` warns, never blocks. Nothing in this net holds a merge, a release or a patch: it only assigns, moves the ticket to a served status, and comments.

## Evidence

Owner's decision of 2026-12-14 (ASDLC-W4GR), after several silent stalls in a few days, each found by hand at a daily point: a ready PR held by a thread of an older head for about 25 hours (ASDLC-7YSN), a publication that never started (ASDLC-D533), tickets left with no assignee.

## Test

`tick::tests::a_stalled_ticket_is_assigned_to_the_escalation_owner_with_one_comment`, `tick::tests::a_stall_an_open_decision_request_covers_is_left_alone`, `tick::tests::without_an_escalation_owner_the_stall_is_said_on_the_ticket_once`, `tick::tests::a_changed_wait_starts_the_threshold_again`, `doctor::tests::a_missing_escalation_owner_is_a_warning_never_a_block`, `config::tests::the_escalation_owner_is_an_optional_instance_key_and_its_threshold_defaults_to_two_hours` (unit test job).
