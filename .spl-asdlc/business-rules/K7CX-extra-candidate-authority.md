# K7CX — Additional candidate authority

Status: Enforced

## Rule
Only the configured release owner or tracker coordinator may allow one additional
candidate, through a signed comment on the release item naming the exhausted
candidate. Repeated requests do not accumulate and do not apply to another candidate.

## Evidence
`src/tick/auto_candidate.rs` resolves configured participants through the tracker
and compares author ids before accepting the candidate-scoped marker.

## Test
`tick::release_tests::auto_candidate::exhausted_candidates_require_a_signed_owner_or_coordinator_request` covers the
exhausted cycle, owner/coordinator authorization, refusal of another participant,
and repeat ticks. `tick::release_tests::auto_candidate::an_extra_candidate_request_cannot_be_replayed_for_another_candidate`
covers candidate scoping.
