//! The forced GO (ASDLC-BMWU): the release's owner, a person, asks for it
//! on the release item; the bridge publishes the candidate without the
//! agents' steps, never without the gate nor the release note, traces it
//! and carries the open blocking findings to the next release.

use super::*;
use crate::method::release::findings;
use crate::method::release::forced::{
    EMERGENCY_LABEL, carried_marker, refusal_marker, request_marker, trace_marker,
};

/// The cycle of `CAND` open, its release item the owner's (`u-owner`),
/// no angle answered.
fn opened() -> World {
    let w = World::new();
    w.owner_known();
    w.tick();
    w
}

fn ask(w: &World, as_person: bool, author: &str) {
    let key = w.release_item().key;
    let body = format!("{}\nShip it now.", request_marker(CAND));
    if as_person {
        w.tracker.human_comment(&key, author, &body);
    } else {
        w.tracker.agent_comment(&key, author, &body);
    }
}

fn bridge_said(w: &World, key: &str, marker: &str) -> Vec<String> {
    w.tracker
        .comments(key)
        .unwrap()
        .into_iter()
        .filter(|c| c.by_bridge && texts::has_marker(&c.body, marker))
        .map(|c| c.body)
        .collect()
}

#[test]
fn the_owners_forced_go_publishes_the_candidate_with_its_trace() {
    let w = opened();
    // The angles have not answered: no GO.
    w.tick();
    assert!(w.go_writes().is_empty());
    // `owner` is `u-owner`, the configured owner; the release item is not theirs (ASDLC-YHCF).
    ask(&w, true, "owner");
    let r = w.tick();
    assert!(r.ok(), "{r:?}");
    assert_eq!(w.go_writes(), go_lines("c1"), "{r:?}");
    let release = w.release_item();
    let trace = bridge_said(&w, &release.key, &trace_marker(CAND));
    assert_eq!(trace.len(), 1, "{trace:?}");
    for needle in [
        "asked by owner at ",
        CAND,
        "the QA angles",
        "the coordinator's verdict",
    ] {
        assert!(trace[0].contains(needle), "{needle}: {}", trace[0]);
    }
    assert!(
        release.labels.iter().any(|l| l == EMERGENCY_LABEL),
        "{:?}",
        release.labels
    );
    // Published: the next tick neither tags nor traces again.
    let before = w.go_writes();
    w.tick();
    assert_eq!(w.go_writes(), before);
    assert_eq!(bridge_said(&w, &release.key, &trace_marker(CAND)).len(), 1);
}

#[test]
fn an_agents_or_another_persons_request_is_refused_once_with_its_reason() {
    for (person, author, why) in [
        (false, "owner", "never an agent's"),
        (true, "someone", "is not the release's owner"),
    ] {
        let w = opened();
        ask(&w, person, author);
        w.tick();
        w.tick();
        assert!(w.go_writes().is_empty(), "{author}");
        let key = w.release_item().key;
        let comment = w
            .tracker
            .comments(&key)
            .unwrap()
            .into_iter()
            .find(|c| !c.by_bridge)
            .unwrap();
        let refused = bridge_said(&w, &key, &refusal_marker(&comment.id));
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert!(refused[0].contains(why), "{}", refused[0]);
        assert!(bridge_said(&w, &key, &trace_marker(CAND)).is_empty());
    }
}

/// ASDLC-24EF: holding the release item's assignee field forces nothing.
/// A person who is the release item's assignee but neither
/// `owner.tracker_user` nor a configured coordinator asks for a forced GO:
/// it is refused once with its reason and nothing is tagged.
#[test]
fn a_forced_go_request_from_the_release_items_assignee_who_is_no_configured_signer_is_refused() {
    let w = opened();
    let insider = crate::tracker::User {
        id: "u-insider".into(),
        name: "insider".into(),
    };
    w.tracker.state.borrow_mut().users.push(insider.clone());
    let key = w.release_item().key;
    w.tracker.assign(&key, Some(&insider)).unwrap();
    assert_eq!(w.release_item().assignee, Some(insider));
    ask(&w, true, "insider");
    w.tick();
    w.tick();
    assert!(w.go_writes().is_empty(), "{:?}", w.go_writes());
    assert!(
        !w.github
            .writes()
            .iter()
            .any(|l| l.starts_with("create-tag") || l.starts_with("create-release")),
        "{:?}",
        w.github.writes()
    );
    let comment = w
        .tracker
        .comments(&key)
        .unwrap()
        .into_iter()
        .find(|c| !c.by_bridge)
        .unwrap();
    let refused = bridge_said(&w, &key, &refusal_marker(&comment.id));
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(
        refused[0].contains("insider is not the release's owner"),
        "{}",
        refused[0]
    );
    assert!(bridge_said(&w, &key, &trace_marker(CAND)).is_empty());
    let release = w.release_item();
    assert!(
        !release.labels.iter().any(|l| l == EMERGENCY_LABEL),
        "{:?}",
        release.labels
    );
}

#[test]
fn a_forced_go_never_passes_a_red_gate() {
    let w = opened();
    w.red_settled(1, CAND, "c1", r#""tests""#);
    ask(&w, true, "owner");
    w.tick();
    w.tick();
    assert!(w.go_writes().is_empty());
    let (_, d) = crate::verbs::status(&w.tick_ctx()).unwrap();
    assert!(d.forced && !d.go);
    assert_eq!(d.reasons, vec!["the CI gate is not green"]);
    assert!(bridge_said(&w, &w.release_item().key, &trace_marker(CAND)).is_empty());
}

#[test]
fn a_forced_go_never_passes_a_missing_release_note() {
    let mut w = World::new();
    w.note_people(false);
    w.owner_known();
    w.tick();
    ask(&w, true, "owner");
    w.tick();
    w.tick();
    assert!(w.go_writes().is_empty(), "the note's task is not done");
    let (_, d) = crate::verbs::status(&w.tick_ctx()).unwrap();
    assert!(d.forced, "{d:?}");
    assert!(bridge_said(&w, &w.release_item().key, &trace_marker(CAND)).is_empty());
}

#[test]
fn open_blocking_findings_are_carried_to_the_next_release_at_the_publication() {
    let w = opened();
    let release = w.release_item();
    let description = format!(
        "## Goal\nFix.\n\n## Acceptance criteria\n- [ ] fixed\n\n{}\n",
        findings::blocker_marker(&release.key)
    );
    w.tracker
        .seed("ABC-9", "Finding", &description, Status::Ready, &[LABEL]);
    w.tracker
        .relate("ABC-9", &release.key, RelationKind::Blocks)
        .unwrap();
    w.tick();
    assert!(w.go_writes().is_empty());
    ask(&w, true, "owner");
    let r = w.tick();
    assert_eq!(w.go_writes(), go_lines("c1"), "{r:?}");
    let (trace,) = (bridge_said(&w, &release.key, &trace_marker(CAND)),);
    assert!(
        trace[0].contains("as urgent tickets: ABC-9."),
        "{}",
        trace[0]
    );
    // Published: the finding leaves the release before its closure.
    publish(&w);
    let r = w.tick();
    assert!(r.ok(), "{r:?}");
    let f = w.tracker.item("ABC-9");
    assert!(!f.labels.iter().any(|l| l == LABEL), "{:?}", f.labels);
    assert_eq!(findings::parse_blocker_marker(&f.description), None);
    assert_eq!(f.state.status, Some(Status::Ready), "still to fix");
    let rel = w.tracker.relations("ABC-9").unwrap();
    assert!(rel.blocks.is_empty(), "{rel:?}");
    assert!(
        rel.related.iter().any(|r| r.other == release.key),
        "{rel:?}"
    );
    assert_eq!(
        bridge_said(&w, "ABC-9", &carried_marker(&release.key)).len(),
        1
    );
}

/// Where the tracker holds the release steps (the path Livela takes): the
/// forced GO skips the angle and verdict steps, and still waits for the
/// release note's approval.
#[test]
fn with_release_steps_a_forced_go_waits_for_the_note_then_publishes() {
    let mut w = World::new();
    w.tracker.release_steps = true;
    w.tracker.decisions = true;
    w.note_people(false);
    w.owner_known();
    w.tick();
    let note_step = |w: &World| {
        w.tracker
            .release_steps(&w.release_item().key)
            .unwrap()
            .into_iter()
            .any(|s| s.spec == crate::tracker::steps::StepSpec::release_note(CAND))
    };
    // ASDLC-8DRJ: the note step opens with the angles of the green gate;
    // the forced GO skips the agents' steps, never the note.
    assert!(note_step(&w), "the note step opens with the green gate");
    ask(&w, true, "owner");
    w.tick();
    assert!(w.go_writes().is_empty(), "no note approved yet");
    let release = w.release_item();
    let note = w
        .tracker
        .release_steps(&release.key)
        .unwrap()
        .into_iter()
        .find(|s| s.spec == crate::tracker::steps::StepSpec::release_note(CAND))
        .expect("the note's step")
        .item;
    w.tracker.give_step_result(
        &note.key,
        note.assignee
            .as_ref()
            .or(release.assignee.as_ref())
            .unwrap(),
        Some(crate::tracker::steps::AuthorKind::Human),
        serde_json::from_str(r#"{"en":"You can now ship.","fr":"Vous pouvez maintenant livrer."}"#)
            .unwrap(),
    );
    let r = w.tick();
    assert!(
        w.go_writes()
            .iter()
            .any(|l| l.starts_with("create-release")),
        "{r:?}"
    );
    assert_eq!(bridge_said(&w, &release.key, &trace_marker(CAND)).len(), 1);
    // Published: every step the forced GO skipped is closed, so none is
    // served again once the release is out.
    publish(&w);
    w.tick();
    let open: Vec<String> = w
        .tracker
        .release_steps(&release.key)
        .unwrap()
        .into_iter()
        .filter(|s| !s.item.state.is_resolved())
        .map(|s| s.item.key)
        .collect();
    assert!(open.is_empty(), "steps left open: {open:?}");
}
