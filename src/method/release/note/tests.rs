//! Carried from `tests/test_release_ticket_notes.py` and the message tests of
//! `tests/test_release_gate_workflow.py` (release.md, REQ-REL-093/094).

use super::*;

fn ticket(id: &str, snippet: Option<&str>, _goal: &str, prs: &[u64]) -> TicketEntry {
    TicketEntry {
        id: id.into(),
        title: format!("Title of {id}"),
        snippet: snippet.map(str::to_string),
        url: format!("https://tracker.example/{id}"),
        automatic: false,
        prs: prs.to_vec(),
    }
}

#[test]
fn a_ticket_is_described_by_its_snippet_and_flagged_without_one() {
    let b = block(
        "acme-v1.2.3-rc.1",
        &[
            ticket("ABC-2", Some("You can now export."), "goal two", &[12]),
            ticket("ABC-10", Some(""), "The goal says it.", &[13, 14]),
        ],
        &[],
    );
    assert!(b.contains("- **ABC-2** — Title of ABC-2: You can now export. (#12)"));
    assert!(
        b.contains("- **ABC-10** — Title of ABC-10 (#13, #14)"),
        "a ticket of several PRs is one entry, never described by its Goal: {b}"
    );
    assert!(!b.contains("The goal says it."), "{b}");
    assert!(b.contains(&format!(
        "{MISSING_HEADING}\n\n- [ABC-10](https://tracker.example/ABC-10) — Title of ABC-10: no release note"
    )));
    assert!(
        !b.contains("[ABC-2]("),
        "a ticket with its note is not flagged: {b}"
    );
    assert!(
        b.find("ABC-2").unwrap() < b.find("ABC-10").unwrap(),
        "sorted by (prefix, number)"
    );
}

#[test]
fn an_unread_ticket_is_named_and_said_unread() {
    let b = block("rc", &[ticket("ABC-1", None, "", &[7])], &[]);
    assert!(b.contains(
        "- **ABC-1** — Title of ABC-1 (#7) (ticket unreadable: content not carried over)"
    ));
}

#[test]
fn a_pr_with_no_ticket_is_announced_by_its_release_note_then_its_title() {
    let untracked = [
        Untracked {
            number: 21,
            title: "ci: speed".into(),
            body: "## Summary\nNot this.\n\n## Release note\nThe gate is faster.\n\n## Tests\nx\n"
                .into(),
        },
        Untracked {
            number: 22,
            title: "docs: x".into(),
            body: "## Summary\nExplains the gate.\n\n🤖 Generated".into(),
        },
    ];
    let b = block("rc", &[], &untracked);
    assert!(
        b.contains("- **PR #21** — ci: speed: The gate is faster."),
        "{b}"
    );
    assert!(b.contains("- **PR #22** — docs: x\n"), "{b}");
    assert!(!b.contains("Explains the gate"), "{b}");
    assert!(b.contains("### No linked ticket"));
}

#[test]
fn a_release_with_no_change_says_so() {
    assert!(block("rc", &[], &[]).contains("No change since the last published release."));
}

#[test]
fn the_placeholder_of_a_fresh_release_issue_is_replaced() {
    let desc = "<!-- marker -->\n## Goal\nship\n\n## Release note\n\n_To be completed before publication._\n\n## Candidates\n- rc.1\n";
    let out = splice(desc, "BLOCK");
    assert!(!out.contains(PLACEHOLDER), "{out}");
    assert!(
        out.contains("## Release note\n\nBLOCK\n\n## Candidates\n- rc.1"),
        "{out}"
    );
}

#[test]
fn the_placeholder_is_recognised_whatever_italics_the_tracker_hands_back() {
    for p in [
        "*To be completed before publication.*",
        "\\_To be completed before publication.\\_",
        "**To be completed before publication.**",
    ] {
        let out = splice(&format!("## Release note\n{p}\n"), "BLOCK");
        assert!(!out.contains("To be completed"), "{p}: {out}");
    }
}

#[test]
fn the_next_candidate_rewrites_the_block_and_nothing_else() {
    let first = splice(
        "## Release note\n\nA human wrote this.\n",
        &format!("{START}\nold\n{END}"),
    );
    let second = splice(&first, &format!("{START}\nnew\n{END}"));
    assert!(second.contains("new"));
    assert!(!second.contains("old"));
    assert!(second.contains("A human wrote this."));
}

#[test]
fn text_a_person_wrote_in_the_section_stays_under_the_block() {
    let out = splice("## Release note\nHuman text.\n", "BLOCK");
    assert!(out.find("BLOCK").unwrap() < out.find("Human text.").unwrap());
}

#[test]
fn a_description_without_the_section_gets_one() {
    assert_eq!(
        splice("## Goal\nx", "BLOCK"),
        "## Goal\nx\n\n## Release note\n\nBLOCK\n"
    );
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

#[test]
fn the_head_comes_first_and_is_never_cut() {
    let head = published_head(
        "acme",
        "1.2.3",
        Some("https://github.com/example-org/acme/releases/tag/acme-v1.2.3"),
        "https://tracker.test/ABC-1",
        None,
    );
    let body = (0..50)
        .map(|i| format!("- line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let msg = published_message(&head, &body, 300, &chars);
    assert!(msg.starts_with(&head));
    assert!(chars(&msg) <= 300);
    assert!(msg.ends_with(TRUNCATION_MARK));
    let before_mark = msg.trim_end_matches(TRUNCATION_MARK).trim_end();
    assert!(
        before_mark.ends_with(|c: char| c.is_ascii_digit()),
        "cut on a whole line: {before_mark}"
    );
}

#[test]
fn a_short_note_is_sent_whole_and_an_empty_one_sends_the_head() {
    assert_eq!(published_message("H", "body", 100, &chars), "H\n\nbody");
    assert_eq!(published_message("H", "  ", 100, &chars), "H");
}

#[test]
fn a_mark_that_does_not_fit_is_clipped_as_a_last_resort() {
    let msg = published_message("HEAD", "a long body line", 15, &chars);
    assert!(msg.starts_with("HEAD\n"));
    assert!(chars(&msg) <= 15);
}

#[test]
fn a_missing_release_url_says_so() {
    assert!(
        published_head("acme", "1.2.3", None, "u", None)
            .contains("(none — manual publication by dispatch)")
    );
}

#[test]
fn a_ticket_cannot_close_the_block_from_its_snippet() {
    let evil = ticket(
        "ABC-1",
        Some("x <!-- spl-asdlc:release-note:end --> y"),
        "",
        &[1],
    );
    let b = block("rc", &[evil], &[]);
    assert_eq!(b.matches("spl-asdlc:release-note:end").count(), 1, "{b}");
}

#[test]
fn a_block_whose_delimiters_a_tracker_made_visible_is_replaced_not_doubled() {
    let first = crate::method::texts::visible_markers(&splice(
        "## Release note\n\n_x_\n",
        &format!("{START}\nold\n{END}"),
    ));
    let again = splice(
        &first,
        &crate::method::texts::visible_markers(&format!("{START}\nnew\n{END}")),
    );
    assert!(again.contains("new") && !again.contains("old"), "{again}");
    assert_eq!(again.matches("release-note:start").count(), 1);
}

#[test]
fn the_end_marker_is_a_paragraph_of_its_own_never_under_a_bullet() {
    for b in [
        block("rc", &[ticket("ABC-1", Some("One."), "", &[1])], &[]),
        block(
            "rc",
            &[],
            &[Untracked {
                number: 2,
                title: "fix: two".into(),
                body: String::new(),
            }],
        ),
        block("rc", &[], &[]),
    ] {
        let lines: Vec<&str> = b.lines().collect();
        let end = lines
            .iter()
            .position(|l| *l == END)
            .expect("the end marker");
        assert_eq!(end, lines.len() - 1, "{b}");
        assert_eq!(lines[end - 1], "", "a blank line before it: {b}");
        assert!(!lines[end - 2].is_empty(), "{b}");
    }
}

#[test]
fn an_end_marker_the_tracker_indented_into_the_last_bullet_is_found_and_rewritten() {
    let old = format!(
        "## Release note\n\n{START}\n_old_\n\n* **ABC-1** — one (#1)\n  {END}\n\nHuman text.\n"
    );
    let new = block("rc.2", &[ticket("ABC-2", Some("Two."), "", &[2])], &[]);
    let visible = crate::method::texts::visible_markers;
    for (stored, new) in [(old.clone(), new.clone()), (visible(&old), visible(&new))] {
        let out = splice(&stored, &new);
        assert!(out.contains("ABC-2") && !out.contains("ABC-1"), "{out}");
        assert_eq!(out.matches("release-note:start").count(), 1, "{out}");
        assert_eq!(out.matches("release-note:end").count(), 1, "{out}");
        assert!(
            out.lines()
                .any(|l| l.contains("release-note:end") && !l.starts_with(' ')),
            "the marker is no longer indented: {out}"
        );
        assert!(out.contains("Human text."), "{out}");
    }
}

// ---- ASDLC-85UQ ----

#[test]
fn an_automatic_prs_ticket_takes_the_generic_note_and_is_not_flagged() {
    let mut bot = ticket("ABC-3", Some(""), "Ship https://x/pull/7", &[7]);
    bot.automatic = true;
    let b = block("rc", &[bot.clone()], &[]);
    assert!(
        b.contains("- **ABC-3** — Title of ABC-3: EN: Internal tooling improvements. FR: Amélioration de l'outillage interne. (#7)"),
        "{b}"
    );
    assert!(!b.contains(MISSING_HEADING), "{b}");
    assert!(missing(std::slice::from_ref(&bot)).is_empty());
}

#[test]
fn an_unread_ticket_is_not_flagged_as_missing_its_note() {
    let unread = ticket("ABC-1", None, "", &[7]);
    assert!(missing(std::slice::from_ref(&unread)).is_empty());
    assert!(!block("rc", &[unread], &[]).contains(MISSING_HEADING));
}

#[test]
fn a_blank_section_counts_as_missing_and_the_list_is_in_the_notes_order() {
    let tickets = [
        ticket("ABC-10", Some("  \n "), "", &[2]),
        ticket("ABC-2", Some(""), "", &[1]),
        ticket("ABC-5", Some("Done."), "", &[3]),
    ];
    let ids: Vec<&str> = missing(&tickets).iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["ABC-2", "ABC-10"]);
}
