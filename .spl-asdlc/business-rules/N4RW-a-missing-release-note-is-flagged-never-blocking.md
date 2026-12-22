# N4RW — A ticket with no release note is flagged at the cut, never blocking, and never described by its Goal.

Status: Enforced

## Rule

When the bridge writes a candidate's release note into the release item, each ticket of the release whose `## Release note` section is absent or empty is listed under `### Release notes missing` in the note, with a link to the ticket, and the bridge comments once on the release item with the same list (again only when the candidate or the list changes). The ticket's Goal is never used as its note. The ticket of an automatic PR (`spl-asdlc:pr-ticket`, a Dependabot PR) takes the generic internal note and is never flagged. The flag never holds the cut, the GO nor the publication.

## Evidence

Owner's decision of 2026-12-21 (ASDLC-85UQ): a published note carried a ticket's technical Goal in place of a forgotten release note, and nobody was told.

## Test

`tick::release_tests::a_ticket_with_no_release_note_is_flagged_at_the_cut_and_the_release_goes_on`, `tick::release_tests::an_automatic_prs_ticket_keeps_the_generic_note_and_is_not_flagged`, `method::release::note::tests::a_ticket_is_described_by_its_snippet_and_flagged_without_one` (unit test job).
