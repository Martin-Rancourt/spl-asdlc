//! The next candidate cut by the bridge with `release.auto_candidate`
//! (rule C8WN, `docs/reference/05-release-cycle.md` §7): once per release
//! branch head, when the branch moved past the latest candidate and every
//! fix of the release is merged.

use super::*;
use crate::method::release::findings;

/// The cut the bridge dispatches on the release branch.
const DISPATCH: &str =
    "dispatch example-org/acme release-cut.yml on release/2026-10-05-14-03-utc action=candidate";

/// The example with `[release]` edited by `edits` (`from` → `to`).
fn edited(edits: &[(&str, &str)]) -> Config {
    let mut text = crate::config::spec_example::repository().to_string();
    for (from, to) in edits {
        text = text.replace(from, to);
    }
    crate::config::spec_example::parse(&text)
}

const AUTO: (&str, &str) = ("auto_candidate = false", "auto_candidate = true");

/// Where a fix ticket's PR into the release branch stands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fix {
    Merged,
    Open,
    Draft,
}

impl World {
    /// The example as edited, the cycle opened.
    fn opened(edits: &[(&str, &str)]) -> World {
        let mut w = World::new();
        w.config = edited(edits);
        w.tick();
        w
    }

    /// A fix merged to the release branch: the branch at `head`, past the
    /// candidate by a file that is not bookkeeping.
    fn fix_merged(&self, head: &str) {
        self.moved_past("c1", &["src/fix.rs"]);
        self.github
            .state
            .borrow_mut()
            .branches
            .insert(repo(), vec![tag(BRANCH, head)]);
    }

    fn dispatches(&self) -> Vec<String> {
        self.github
            .writes()
            .into_iter()
            .filter(|l| l.contains("dispatch "))
            .collect()
    }

    /// The bridge's comments on the release item that record a cut.
    fn cut_comments(&self) -> usize {
        let release = self.release_item();
        self.tracker
            .comments(&release.key)
            .unwrap()
            .iter()
            .filter(|c| c.by_bridge && c.body.contains("spl-asdlc:auto-candidate"))
            .count()
    }

    /// A gate-fix ticket of the release, in `status`: the bridge's own, its
    /// identity comment carrying the marker too (`identity::create`).
    fn gate_fix_in(&self, key: &str, status: Status) {
        let release = self.release_item();
        let marker = texts::gate_fix_marker(CAND);
        let body = format!("## Goal\nThe gate green.\n\n{marker}\n");
        self.tracker.seed(key, "Gate fix", &body, status, &[LABEL]);
        self.tracker
            .state
            .borrow_mut()
            .set_parent(key, &release.key);
        self.tracker
            .comment(key, &texts::identity_comment(&marker))
            .unwrap();
    }

    /// A blocking finding's ticket of the release, in `status`.
    fn blocking_finding_in(&self, key: &str, status: Status) {
        let release = self.release_item();
        let body = format!(
            "## Goal\nFix the finding.\n\n{}\n",
            findings::blocker_marker(&release.key)
        );
        self.tracker.seed(key, "Finding", &body, status, &[LABEL]);
    }

    /// The ticket `key`'s contract, its one acceptance box `ticked` or not.
    fn contract(&self, key: &str, ticked: bool) {
        let item = self.tracker.item(key);
        let mark = if ticked { "x" } else { " " };
        let body = item.description.replacen(
            "\n\n",
            &format!("\n\n## Acceptance criteria\n- [{mark}] fixed\n\n## Business rules\nNo new rule.\n\n"),
            1,
        );
        self.tracker.update_description(key, &body).unwrap();
    }

    /// PR #`number`, linked to the ticket `key`, its base the release
    /// branch: merged (by a person, outside the bridge), open or a draft.
    fn fix_pr(&self, key: &str, number: u64, state: Fix) {
        let mut pr = pull_request(number);
        pr.base_ref = BRANCH.into();
        pr.head_ref = format!("fix/{}-the-gate", key.to_ascii_lowercase());
        pr.title = format!("fix: the gate ({key})");
        self.tracker.link(key, &pr.url);
        let mut s = self.github.state.borrow_mut();
        if state == Fix::Merged {
            pr.state = PrState::Merged;
            pr.merge_commit_sha = Some(format!("fix{number}"));
            s.merged_pulls
                .get_mut(&repo())
                .unwrap()
                .as_mut()
                .unwrap()
                .push(pr);
        } else {
            pr.draft = state == Fix::Draft;
            s.open_pulls
                .get_mut(&repo())
                .unwrap()
                .as_mut()
                .unwrap()
                .push(pr);
        }
    }
}

#[test]
fn with_auto_candidate_the_bridge_cuts_the_next_candidate_once_per_branch_head() {
    let w = World::opened(&[AUTO]);
    assert!(w.dispatches().is_empty(), "nothing moved yet");
    w.fix_merged("f1");
    let r = w.tick();
    assert!(r.ok(), "{r:?}");
    assert_eq!(w.dispatches(), vec![DISPATCH.to_string()]);
    assert_eq!(w.cut_comments(), 1);
    // The same head: never dispatched again.
    w.tick();
    assert_eq!(w.dispatches().len(), 1);
    assert_eq!(w.cut_comments(), 1);
    // A newer fix moves the head: one more cut.
    w.fix_merged("f2");
    w.tick();
    assert_eq!(w.dispatches().len(), 2);
    assert_eq!(w.cut_comments(), 2);
    assert_eq!(
        w.tip_gaps(),
        vec![format!(
            "{BRANCH} moved past {CAND} (1 file(s)): the bridge cuts the next candidate once the release's fixes are merged"
        )]
    );
}

#[test]
fn bookkeeping_after_the_candidate_cuts_nothing() {
    let w = World::opened(&[AUTO]);
    w.moved_past("c1", &[&format!(".spl-asdlc/qa/{CAND}/security.json")]);
    w.github
        .state
        .borrow_mut()
        .branches
        .insert(repo(), vec![tag(BRANCH, "q1")]);
    w.tick();
    assert!(w.dispatches().is_empty(), "{:?}", w.dispatches());
}

/// Rule X4PV: a list GitHub cut at 300 files holds more than bookkeeping,
/// even when every file it lists is: the next candidate is cut.
#[test]
fn a_cut_file_list_after_the_candidate_is_never_bookkeeping_only() {
    let w = World::opened(&[AUTO]);
    let report = format!(".spl-asdlc/qa/{CAND}/security.json");
    let listed: Vec<&str> = (0..300).map(|_| report.as_str()).collect();
    w.moved_past("c1", &listed);
    w.github
        .state
        .borrow_mut()
        .branches
        .insert(repo(), vec![tag(BRANCH, "q1")]);
    w.tick();
    assert_eq!(w.dispatches(), vec![DISPATCH.to_string()]);
}

/// ASDLC-JSPA: a child of the release, labelled and marked as a blocking
/// finding, also carries the gate-fix marker text in its description —
/// written by any tracker writer, never the bridge's (no identity comment
/// carries it). It still holds the next cut: no PR names it, and it is not
/// exempted as a gate-fix ticket just because its description quotes the
/// marker.
#[test]
fn a_blocking_finding_whose_description_also_carries_a_gate_fix_marker_the_bridge_did_not_write_still_holds_the_next_cut()
 {
    let w = World::opened(&[AUTO]);
    let release = w.release_item();
    let body = format!(
        "## Goal\nFix the finding.\n\n{}\n\n{}\n",
        findings::blocker_marker(&release.key),
        texts::gate_fix_marker(CAND)
    );
    w.tracker
        .seed("ABC-91", "Finding", &body, Status::InReview, &[LABEL]);
    w.tracker
        .state
        .borrow_mut()
        .set_parent("ABC-91", &release.key);
    w.fix_merged("f1");
    w.tick();
    assert!(w.dispatches().is_empty(), "{:?}", w.dispatches());
}

#[test]
fn no_cut_while_a_fix_ticket_of_the_release_is_before_to_deploy() {
    let w = World::opened(&[AUTO]);
    w.gate_fix_in("ABC-90", Status::InProgress);
    w.blocking_finding_in("ABC-91", Status::InReview);
    w.fix_merged("f1");
    w.tick();
    assert!(w.dispatches().is_empty(), "{:?}", w.dispatches());
    // The gate fix merged; the finding's fix is still in review.
    w.tracker
        .set_status("ABC-90", Status::ToDeploy, None)
        .unwrap();
    w.tick();
    assert!(w.dispatches().is_empty(), "{:?}", w.dispatches());
    // Every fix of the release merged: the next candidate is cut.
    w.tracker
        .set_status("ABC-91", Status::ToDeploy, None)
        .unwrap();
    w.tick();
    assert_eq!(w.dispatches(), vec![DISPATCH.to_string()]);
}

/// The example as edited, the cycle opened, the gate of its candidate red:
/// a gate-fix ticket of that candidate is in flight.
fn red(edits: &[(&str, &str)]) -> World {
    let w = World::opened(edits);
    w.red_settled(1, CAND, "c1", r#""unit""#);
    w
}

/// ASDLC-P4KZ: the release pass runs before the PR pass, which moves a
/// merged fix's ticket To Deploy. A fix merged into the release branch
/// while its ticket is still In Progress or In Review counts as merged: the
/// next candidate is cut on that very tick, not one tick later.
#[test]
fn a_fix_merged_into_the_release_branch_cuts_on_the_same_tick_before_its_ticket_moves() {
    for status in [Status::InProgress, Status::InReview] {
        let w = red(&[AUTO]);
        w.gate_fix_in("ABC-90", status);
        w.contract("ABC-90", true);
        w.blocking_finding_in("ABC-91", status);
        w.contract("ABC-91", true);
        w.fix_pr("ABC-90", 41, Fix::Merged);
        w.fix_pr("ABC-91", 42, Fix::Merged);
        w.fix_merged("f1");
        // The release pass reads the tickets before any status moves.
        assert_eq!(w.tracker.item("ABC-90").state.status, Some(status));
        assert_eq!(w.tracker.item("ABC-91").state.status, Some(status));
        let r = w.tick();
        assert_eq!(
            w.dispatches(),
            vec![DISPATCH.to_string()],
            "{status:?}: cut on the tick that finds the fixes merged: {r:?}"
        );
        assert_eq!(w.cut_comments(), 1);
        assert_eq!(w.gate_fixes().len(), 1, "the bridge opened no other");
        assert_ne!(
            w.tracker.item("ABC-90").state.status,
            Some(Status::Done),
            "the gate is red: nothing closed the gate fix"
        );
    }
}

/// ASDLC-P4KZ: a fix ticket still before To Deploy holds the cut unless its
/// fix is merged into the release branch and done: with no merged PR, with
/// a PR of it still open into the release branch (a draft too), or with a
/// box of its contract open, the bridge cuts nothing.
#[test]
fn a_fix_ticket_with_an_open_pr_or_no_merged_pr_still_holds_the_cut() {
    // Only its PR, still open.
    let w = red(&[AUTO]);
    w.gate_fix_in("ABC-90", Status::InReview);
    w.contract("ABC-90", true);
    w.fix_pr("ABC-90", 41, Fix::Open);
    w.fix_merged("f1");
    w.tick();
    assert!(w.dispatches().is_empty(), "open: {:?}", w.dispatches());

    // One PR merged, another of the same ticket still open, as a draft.
    let w = red(&[AUTO]);
    w.gate_fix_in("ABC-90", Status::InProgress);
    w.contract("ABC-90", true);
    w.fix_pr("ABC-90", 41, Fix::Merged);
    w.fix_pr("ABC-90", 43, Fix::Draft);
    w.fix_merged("f1");
    w.tick();
    assert!(w.dispatches().is_empty(), "second PR: {:?}", w.dispatches());

    // Its fix merged, but another fix ticket has no merged PR.
    let w = red(&[AUTO]);
    w.gate_fix_in("ABC-90", Status::InProgress);
    w.contract("ABC-90", true);
    w.fix_pr("ABC-90", 41, Fix::Merged);
    w.blocking_finding_in("ABC-91", Status::InProgress);
    w.contract("ABC-91", true);
    w.fix_merged("f1");
    w.tick();
    assert!(
        w.dispatches().is_empty(),
        "no merged PR: {:?}",
        w.dispatches()
    );

    // Its PR merged, a box of its contract still open: the state rules
    // keep it In Progress.
    let w = red(&[AUTO]);
    w.gate_fix_in("ABC-90", Status::InProgress);
    w.contract("ABC-90", false);
    w.fix_pr("ABC-90", 41, Fix::Merged);
    w.fix_merged("f1");
    w.tick();
    assert!(w.dispatches().is_empty(), "box open: {:?}", w.dispatches());
}

#[test]
fn without_auto_candidate_nothing_is_dispatched_and_status_says_a_cut_is_due() {
    let w = World::opened(&[]);
    w.fix_merged("f1");
    let r = w.tick();
    assert!(r.ok(), "{r:?}");
    assert!(w.dispatches().is_empty(), "{:?}", w.dispatches());
    assert_eq!(w.cut_comments(), 0);
    assert_eq!(
        w.tip_gaps(),
        vec![format!(
            "{BRANCH} moved past {CAND} (1 file(s)): a cut of the next candidate is due"
        )]
    );
}

#[test]
fn a_failed_dispatch_writes_no_marker_and_is_retried_at_the_next_tick() {
    let w = World::opened(&[AUTO]);
    w.fix_merged("f1");
    w.github
        .fail_writes_starting_with("dispatch ", Some(422), "workflow not found");
    let r = w.tick();
    assert!(
        r.failures
            .iter()
            .any(|f| f.contains("dispatch release-cut.yml")),
        "{r:?}"
    );
    assert_eq!(w.cut_comments(), 0, "no marker for a failed dispatch");
    w.github.state.borrow_mut().failing_writes.clear();
    let r = w.tick();
    assert!(r.ok(), "{r:?}");
    assert_eq!(
        w.dispatches().last().map(String::as_str),
        Some(DISPATCH),
        "{:?}",
        w.dispatches()
    );
    assert_eq!(w.cut_comments(), 1);
}

#[test]
fn no_cut_past_the_last_allowed_pass() {
    let w = World::opened(&[AUTO, ("max_rc_passes = 2", "max_rc_passes = 1")]);
    w.fix_merged("f1");
    w.tick();
    assert!(w.dispatches().is_empty(), "{:?}", w.dispatches());
}

#[test]
fn a_dry_run_prints_the_cut_it_would_dispatch() {
    let w = World::opened(&[AUTO]);
    w.fix_merged("f1");
    let intents = crate::dry::Intents::default();
    let gh = crate::dry::DryGitHub {
        inner: &w.github,
        intents: &intents,
    };
    let tr = crate::dry::DryTracker {
        inner: &w.tracker,
        intents: &intents,
    };
    let sig = crate::dry::DrySignal { intents: &intents };
    let t = Tick {
        config: &w.config,
        repo: repo(),
        github: &gh,
        tracker: &tr,
        signal: &sig,
        github_login: bot("spl-asdlc"),
        now: Timestamp::parse("2026-10-05T12:00:00Z").unwrap(),
        deadline: None,
        dry_run: true,
        method_texts: Default::default(),
        low_quota: false,
        forbidden_words: Vec::new(),
    };
    let before = (w.github.writes().len(), w.tracker.writes().len());
    let mut log = ActionLog::in_memory();
    run(&t, &mut log);
    assert_eq!(
        (w.github.writes().len(), w.tracker.writes().len()),
        before,
        "a dry run writes nothing"
    );
    let line =
        format!("github example-org/acme: dispatch release-cut.yml on {BRANCH} action=candidate");
    assert!(intents.lines().contains(&line), "{:?}", intents.lines());
}

#[test]
fn exhausted_candidates_require_a_signed_owner_or_coordinator_request() {
    for (author, allowed) in [("owner", true), ("coordinator", true), ("stranger", false)] {
        let w = World::opened(&[AUTO, ("max_rc_passes = 2", "max_rc_passes = 1")]);
        w.owner_known();
        w.tracker
            .state
            .borrow_mut()
            .users
            .push(crate::tracker::User {
                id: "u-coordinator".into(),
                name: "coordinator".into(),
            });
        // This instance maps its coordinator to a tracker participant.
        let mut w = w;
        w.config.release.coordinator_assignee = Some("coordinator".into());
        w.fix_merged("f1");
        w.tick();
        assert!(w.dispatches().is_empty());
        let item = w.release_item();
        let marker = texts::marker("allow-candidate", &[("candidate", CAND)]);
        if author == "coordinator" {
            w.tracker.agent_comment(&item.key, author, &marker);
        } else {
            w.tracker.human_comment(&item.key, author, &marker);
        }
        w.tick();
        assert_eq!(!w.dispatches().is_empty(), allowed, "{author}");
        w.tick();
        assert_eq!(w.dispatches().len(), usize::from(allowed), "duplicate tick");
        w.fix_merged("f2");
        w.tracker.human_comment(&item.key, author, &marker);
        w.tick();
        assert_eq!(
            w.dispatches().len(),
            usize::from(allowed),
            "no second grant for this candidate"
        );
    }
}

#[test]
fn an_extra_candidate_request_cannot_be_replayed_for_another_candidate() {
    let w = World::opened(&[AUTO, ("max_rc_passes = 2", "max_rc_passes = 1")]);
    let item = w.release_item();
    w.tracker.human_comment(
        &item.key,
        "me",
        &texts::marker("allow-candidate", &[("candidate", "acme-v1.2.0-rc.0")]),
    );
    w.fix_merged("f1");
    w.tick();
    assert!(w.dispatches().is_empty());
}

#[test]
fn an_explicit_extra_candidate_works_without_auto_candidate() {
    let w = World::opened(&[("max_rc_passes = 2", "max_rc_passes = 1")]);
    w.owner_known();
    w.fix_merged("f1");
    let item = w.release_item();
    let marker = texts::marker("allow-candidate", &[("candidate", CAND)]);
    w.tracker
        .human_comment(&item.key, "owner", &texts::visible_markers(&marker));
    let result = w.tick();
    assert!(result.ok(), "{result:?}");
    assert_eq!(w.dispatches().len(), 1);
    let next = super::super::release::Candidate {
        tag: "acme-v1.2.0-rc.2".into(),
        version: crate::method::release::shape::Version::parse("1.2.0").unwrap(),
        rc: 2,
        first_rc: 1,
        sha: "f1".into(),
        class: "full".into(),
        tagged_at: None,
    };
    assert!(!crate::tick::auto_candidate::extra_candidate(&w.tick_ctx(), &item, &next).unwrap());
}

impl World {
    /// The bridge's comments on the release item that say a cut is held.
    fn hold_comments(&self) -> Vec<String> {
        let release = self.release_item();
        self.tracker
            .comments(&release.key)
            .unwrap()
            .into_iter()
            .filter(|c| c.by_bridge && c.body.contains("spl-asdlc:candidate-held"))
            .map(|c| c.body)
            .collect()
    }

    /// PR #`number` of `key` into the release branch, open until now,
    /// merged: the branch at `head`.
    fn fix_pr_merges(&self, key: &str, number: u64, head: &str) {
        self.github
            .state
            .borrow_mut()
            .open_pulls
            .get_mut(&repo())
            .unwrap()
            .as_mut()
            .unwrap()
            .retain(|p| p.number != number);
        self.fix_pr(key, number, Fix::Merged);
        self.fix_merged(head);
    }
}

/// ASDLC-32FE, the case of budgetlify v1.52.0: the candidate's gate is
/// cancelled by the runner (a job's timeout), so every suite reads red and
/// the bridge opens a gate-fix ticket that no PR will ever carry. A
/// blocking finding's fix holds the cut while its PR is open, and the
/// release item says so; once it merges, the next candidate is cut, the
/// gate-fix ticket still open.
#[test]
fn a_gate_fix_with_no_pr_does_not_hold_the_cut_once_the_findings_fixes_are_merged() {
    let w = World::opened(&[AUTO]);
    w.gate(vec![gate_run(1, CAND, "c1", Some("cancelled"))]);
    w.reruns(vec![rerun_run(91, "completed")]);
    w.suites(r#"{"failed":["unit","integration"],"suites":[]}"#);
    w.tick();
    let fixes = w.gate_fixes();
    assert_eq!(fixes.len(), 1, "the bridge opened the gate fix");
    let gate_fix = fixes[0].key.clone();

    w.blocking_finding_in("ABC-91", Status::InReview);
    w.contract("ABC-91", true);
    w.fix_pr("ABC-91", 42, Fix::Open);
    w.fix_merged("f1");
    w.tick();
    assert!(w.dispatches().is_empty(), "{:?}", w.dispatches());
    let holds = w.hold_comments();
    assert_eq!(holds.len(), 1, "the hold is said: {holds:?}");
    assert!(
        holds[0].contains("- ABC-91: a PR of it into the release branch is still open"),
        "{}",
        holds[0]
    );
    assert!(
        !holds[0].contains(&gate_fix),
        "the gate fix with no PR holds nothing: {}",
        holds[0]
    );
    // The same head: said once.
    w.tick();
    assert_eq!(w.hold_comments().len(), 1);

    // The finding's fix merges into the release branch: the cut.
    w.fix_pr_merges("ABC-91", 42, "f2");
    let r = w.tick();
    assert_eq!(w.dispatches(), vec![DISPATCH.to_string()], "{r:?}");
    assert_eq!(w.cut_comments(), 1);
    assert_eq!(w.hold_comments().len(), 1, "no hold said for the cut head");
    assert_ne!(
        w.tracker.item(&gate_fix).state.status,
        Some(Status::Done),
        "the next candidate's gate closes the gate fix, not the cut"
    );
}

/// ASDLC-32FE: a gate-fix ticket that a PR into the release branch names
/// still holds the cut while that PR is open, and the hold names it.
#[test]
fn a_gate_fix_with_an_open_pr_still_holds_the_cut_and_says_so() {
    let w = red(&[AUTO]);
    w.gate_fix_in("ABC-90", Status::InReview);
    w.contract("ABC-90", true);
    w.fix_pr("ABC-90", 41, Fix::Draft);
    w.fix_merged("f1");
    w.tick();
    assert!(w.dispatches().is_empty(), "{:?}", w.dispatches());
    let holds = w.hold_comments();
    assert_eq!(holds.len(), 1, "{holds:?}");
    assert!(
        holds[0].contains("- ABC-90: a PR of it into the release branch is still open"),
        "{}",
        holds[0]
    );
    w.fix_pr_merges("ABC-90", 41, "f2");
    w.tick();
    assert_eq!(w.dispatches(), vec![DISPATCH.to_string()]);
}

/// ASDLC-32FE, the second half of budgetlify v1.52.0: a person cut the next
/// candidate on the head before the bridge's pass. The bridge takes that
/// candidate over and cuts nothing more on the same commit.
#[test]
fn a_persons_cut_on_the_head_is_taken_over_and_never_cut_again() {
    let w = World::opened(&[AUTO]);
    w.gate(vec![gate_run(1, CAND, "c1", Some("cancelled"))]);
    w.reruns(vec![rerun_run(91, "completed")]);
    w.suites(r#"{"failed":["unit"],"suites":[]}"#);
    w.tick();
    assert_eq!(w.gate_fixes().len(), 1, "the gate fix, with no PR");
    w.blocking_finding_in("ABC-91", Status::InReview);
    w.contract("ABC-91", true);
    w.fix_pr("ABC-91", 42, Fix::Open);
    w.fix_merged("f1");
    w.tick();
    assert!(w.dispatches().is_empty(), "{:?}", w.dispatches());
    assert_eq!(w.hold_comments().len(), 1);

    // The finding's fix merges, and a person cuts rc.2 on the new head
    // before the bridge's next pass.
    w.fix_pr_merges("ABC-91", 42, "c2");
    w.cut_rc2();
    let r = w.tick();
    assert!(
        w.dispatches().is_empty(),
        "no second cut: {:?} {r:?}",
        w.dispatches()
    );
    let release = w.release_item();
    assert!(
        w.tracker
            .comments(&release.key)
            .unwrap()
            .iter()
            .any(|c| c.by_bridge && c.body.starts_with(&format!("### Candidate `{CAND2}`"))),
        "the person's candidate is taken over"
    );
    w.tick();
    assert!(w.dispatches().is_empty(), "{:?}", w.dispatches());
}

/// ASDLC-32FE: the tags are read again right before a dispatch, so a cut a
/// person made while the pass ran stops the bridge's.
#[test]
fn a_candidate_tagged_while_the_pass_ran_stops_the_dispatch() {
    let w = World::opened(&[AUTO]);
    let c = crate::tick::release::Candidate {
        tag: CAND.into(),
        version: crate::method::release::shape::Version::parse("1.2.0").unwrap(),
        rc: 1,
        sha: "c1".into(),
        class: "routine".into(),
        tagged_at: None,
        first_rc: 1,
    };
    let t = w.tick_ctx();
    assert_eq!(
        crate::tick::auto_candidate::newer_candidate(&t, &c).unwrap(),
        None
    );
    w.cut_rc2();
    assert_eq!(
        crate::tick::auto_candidate::newer_candidate(&w.tick_ctx(), &c).unwrap(),
        Some(CAND2.to_string())
    );
}

/// ASDLC-5YDU: on Livela, whose short ids' codes carry letters, a blocking
/// finding `in_progress` whose fix PR is not merged was lost by the cut:
/// its blocker marker was read as digits only, so it never named the
/// release item, while the GO's HOLD, reading the `blocks` relation, listed
/// it as an open blocking issue. Both now read the release's open blockers
/// from one source, and the marker is read whole: the cut holds and says
/// which ticket it waits on.
#[test]
fn a_blocking_finding_the_hold_lists_as_open_keeps_the_next_candidate_from_being_cut_on_the_livela_tracker()
 {
    use crate::tracker::livela::{Livela, tests::MemStore};
    use crate::tracker::{NewItem, StatusTable};

    let w = World::opened(&[AUTO]);
    w.fix_merged("f1");
    let livela = Livela::new(MemStore::with_letter_codes(), "TD", StatusTable::identity());
    let new = |title: &str, description: String| NewItem {
        title: title.into(),
        description,
        labels: vec![LABEL.into()],
        status: Status::InProgress,
        priority: None,
        assignee: None,
        parent: None,
        kind: ItemKind::Ticket,
    };
    let release = livela
        .create_item(&new("Release acme v1.2.0", String::new()))
        .unwrap();
    assert!(
        release.key.ends_with('T'),
        "a code with a letter, as the core's: {}",
        release.key
    );
    let finding = livela
        .create_item(&new(
            "Finding",
            format!(
                "{}\n\n## Goal\nFix the finding.\n\n## Acceptance criteria\n- [x] fixed\n\n## Business rules\nNo new rule.\n",
                findings::blocker_marker(&release.key)
            ),
        ))
        .unwrap();
    livela
        .relate(&finding.key, &release.key, RelationKind::Blocks)
        .unwrap();
    assert_eq!(
        findings::parse_blocker_marker(&finding.description).as_deref(),
        Some(release.key.as_str()),
        "the marker names the release item whole"
    );

    let t = Tick {
        tracker: &livela,
        ..w.tick_ctx()
    };
    // What the GO's HOLD lists as open is what holds the cut.
    let open: Vec<String> = crate::tick::release::open_blockers(&t, &release, LABEL)
        .unwrap()
        .into_iter()
        .map(|b| b.item.key)
        .collect();
    assert_eq!(open, vec![finding.key.clone()]);
    let pending =
        crate::tick::auto_candidate::open_fixes(&t, &release, LABEL, BRANCH, &[]).unwrap();
    assert_eq!(
        pending,
        vec![crate::tick::auto_candidate::Pending {
            key: finding.key.clone(),
            why: "no PR of it is merged into the release branch",
        }]
    );

    let c = crate::tick::release::Candidate {
        tag: CAND.into(),
        version: crate::method::release::shape::Version::parse("1.2.0").unwrap(),
        rc: 1,
        sha: "c1".into(),
        class: "routine".into(),
        tagged_at: None,
        first_rc: 1,
    };
    let decision = crate::method::release::go::GoDecision {
        go: false,
        release: "acme-v1.2.0".into(),
        gate_green: true,
        open_angles: Vec::new(),
        missing_angles: Vec::new(),
        verdict: VerdictState::NotNeeded,
        blockers: vec![finding.key.clone()],
        unlinked_blockers: Vec::new(),
        fix_gaps: Vec::new(),
        tip_gaps: Vec::new(),
        retracted: None,
        held: None,
        policy: Default::default(),
        forced: false,
        carried: Vec::new(),
        forced_by: None,
        reasons: vec![format!("open blocking issues: {}", finding.key)],
    };
    let mut log = ActionLog::in_memory();
    let mut report = Report::default();
    crate::tick::auto_candidate::cut(
        &t,
        &mut log,
        &mut report,
        &release,
        &c,
        BRANCH,
        LABEL,
        &decision,
        &[],
    );
    assert!(report.failures.is_empty(), "{:?}", report.failures);
    assert!(w.dispatches().is_empty(), "{:?}", w.dispatches());
    let comments = livela.comments(&release.key).unwrap();
    assert!(
        !comments
            .iter()
            .any(|c| c.body.contains("spl-asdlc:auto-candidate")),
        "no cut said"
    );
    assert!(
        comments.iter().any(|c| c.by_bridge
            && c.body.contains("spl-asdlc:candidate-held")
            && c.body.contains(&format!(
                "- {}: no PR of it is merged into the release branch",
                finding.key
            ))),
        "the hold names the finding: {comments:?}"
    );
}
