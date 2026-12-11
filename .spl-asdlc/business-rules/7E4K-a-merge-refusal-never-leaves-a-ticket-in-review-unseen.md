# 7E4K — A merge refusal never leaves a ticket in review with no one to act.

Status: Enforced

## Rule

When the bridge refuses to merge a PR for a reason someone must act on, the ticket never stays In Review with no one served:
- a refusal the implementer fixes (a ticket box left unchecked, a business rule cited but not in the registry, a rule stated by the ticket with no rule file in the PR) returns the PR to draft and the ticket to In Progress, with the reason and its remedy said once on the ticket and on the PR;
- a refusal that waits for a person (an incomplete contract, several tickets on one PR, a merge or branch update GitHub refuses for good) raises a decision request on the ticket where the tracker has them, once per cause, and says it on the ticket elsewhere; the bridge withdraws its request once the write succeeds.

A refusal no one can fix (a registry that could not be read) keeps the PR ready and is read again at the next tick.

## Evidence

ASDLC-PPSS. A ticket stayed a week In Review after a business-rule merge block: the bridge said it in a comment, agents are not served a ticket In Review, and no one acted.

## Test

`tick::tests::a_business_rule_refusal_returns_the_pr_to_draft_and_the_ticket_in_progress`, `tick::tests::a_rule_stated_by_the_ticket_merges_once_its_pr_adds_the_rule_file`, `tick::tests::an_unreadable_registry_keeps_the_pr_ready_and_says_so_on_the_ticket`, `tick::tests::a_merge_refused_for_good_asks_a_decision_on_the_ticket_withdrawn_at_the_merge`, `tick::tests::a_merge_refused_for_good_is_said_on_the_ticket_without_decision_requests`, `tick::tests::a_pr_citing_a_rule_whose_file_is_in_the_registry_at_its_head_merges` (unit test job).
