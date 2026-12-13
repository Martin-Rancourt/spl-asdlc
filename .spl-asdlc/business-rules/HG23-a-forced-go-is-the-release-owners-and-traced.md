# HG23 — A forced GO is a person's, the release's owner, and is traced on the release item; it never skips the gate, the release note or the publication.

Status: Enforced

## Rule

The release's owner may force the GO of the latest candidate from the tracker: a comment on the release item that opens with the marker `spl-asdlc:forced-go-request candidate=<tag>`. It counts only for the candidate it names, and only from a person (the tracker says its author is human) who is the release item's assignee or the configured owner; any other request (an agent's, another person's, one naming another candidate) is refused, once, with its reason on the release item. A forced GO skips only the steps the agents take: the candidate's QA angles, the coordinator's verdict, the `human` policy's approval (the owner's request is it) and the blocking findings the QA raised (the release label and the blocker marker naming the release item). It still needs the gate green on the latest candidate, the candidate at the release branch tip, no retraction, no hold label, no other blocker of the release, and the release note written and approved; the publication then builds and signs the release as any other. Before the tag, the bridge writes on the release item who forced the GO, when, on which candidate, which steps were skipped and which findings it carries, and labels the release item `release/published-in-emergency`; a trace not written holds the GO. Once the release is published, every blocking finding of it still open is carried to the next release before the closure: related to the release item, no longer blocking it, its release label and blocker marker removed, a comment saying so; it stays urgent and open.

## Evidence

The owner's decisions of 2026-12-13 (ASDLC-BMWU, with the tracker's emergency button): a release stuck from rc.1 to rc.6, each candidate restarting its security review, could not ship its deployment fixes. One way to publish, through the bridge, never around it.

## Test

`method::release::go::tests::a_forced_go_skips_the_agents_steps_and_never_the_gate_or_the_rest`, `method::release::forced::tests::an_agent_another_person_or_another_candidate_is_refused_with_why`, `method::release::forced::tests::the_trace_says_who_when_which_candidate_and_what_was_skipped`, `tick::release_tests::forced_go::the_owners_forced_go_publishes_the_candidate_with_its_trace`, `tick::release_tests::forced_go::an_agents_or_another_persons_request_is_refused_once_with_its_reason`, `tick::release_tests::forced_go::a_forced_go_never_passes_a_red_gate`, `tick::release_tests::forced_go::a_forced_go_never_passes_a_missing_release_note`, `tick::release_tests::forced_go::open_blocking_findings_are_carried_to_the_next_release_at_the_publication`, `tick::release_tests::forced_go::with_release_steps_a_forced_go_waits_for_the_note_then_publishes`
