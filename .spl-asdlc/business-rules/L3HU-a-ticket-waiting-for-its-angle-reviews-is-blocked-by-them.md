# L3HU — A ticket whose PR waits for its angle reviews is blocked by them, so that the wait costs no agent's pass.

Status: Enforced

## Rule

On a tracker that holds implementation blocks (a block freed once its blocker is To Deploy or later, Done and Canceled included), the bridge blocks the ticket of a PR in review by every open angle sub-item of the PR's round (the round at its head, or every round of the PR when none is at its head), through their implementation: the tracker does not serve the ticket while one of them is open, and serves it again once each is resolved. The blocks are laid with the round, after the consolidation item's relations and before the round comment; a block that cannot be written holds the round's opening and is retried at the next tick, and an open round missing a block gets it at a later tick. A block already there, whatever its kind, is kept as it is and never doubled. Every other block of the ticket by an angle sub-item of that PR is removed: an angle resolved, a superseded round's angle (the new round's angles block the ticket instead), and every one of them when the ticket goes back to its implementer (In Progress, for changes requested, a conflict, red checks or an open box), so that no relation is left behind and the implementer is served. Blocks by any other item are never touched. On a tracker without implementation blocks (Linear), the ticket gets no such block (`docs/reference/04-pr-review.md` §3, §5).

## Evidence

ASDLC-T39R, the owner's request of 2026-12-02: a ticket whose PR was ready and green, waiting for its security review, had no blocker; it was served to its agent at every pass with nothing to do, until three passes without progress opened a decision request to the owner for nothing (861 582 tokens spent). The owner laid the block by hand.

## Test

`tick::tests::a_ticket_is_not_served_while_its_angle_reviews_are_open_and_served_again_once_they_are_done`, `tick::tests::a_new_round_moves_the_tickets_block_to_its_own_angles_and_leaves_no_relation_behind`, `tick::tests::a_superseded_rounds_block_left_on_the_ticket_is_removed`, `tick::tests::a_block_already_on_the_ticket_is_kept_with_its_kind_and_never_doubled`, `tick::tests::a_ticket_sent_back_for_changes_is_no_longer_held_by_its_open_angles`, `tick::tests::without_implementation_blocks_the_ticket_gets_no_block_from_its_angles`
