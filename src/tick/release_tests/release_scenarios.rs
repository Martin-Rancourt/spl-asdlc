//! Whole-release scenarios that drive the real bridge one tick at a time.
//! Human inputs are behind process-step helpers so their representation can
//! change without rewriting the stories.

use super::*;

struct Scenario {
    world: World,
    next_pr: u64,
}

impl Scenario {
    fn new() -> Self {
        let mut world = World::new();
        world.tracker.milestones = true;
        world.tracker.decisions = true;
        world.tracker.implementation_blocks = true;
        world.tracker.implementation_in_blocked_by = true;
        world.note_people(false);
        world.owner_known();
        Self { world, next_pr: 30 }
    }

    fn tick(&self, step: &str) {
        let report = self.world.tick();
        assert!(report.ok(), "{step}: {report:?}");
    }

    fn cut_is_observed(&self, candidate: &str) {
        self.tick("observe candidate cut");
        assert!(
            self.world
                .release_item()
                .description
                .contains(&format!("`{candidate}`"))
        );
        assert_eq!(
            self.world.round(candidate).len(),
            3,
            "two angles and verdict"
        );
        assert_eq!(self.world.briefs(candidate).len(), 1, "release brief");
        assert!(self.world.go_writes().is_empty());
    }

    fn report_json(candidate: &str, angle: &str, findings: &str) -> String {
        let call = if findings.contains("\"blocking\":true") {
            "hold"
        } else {
            "go"
        };
        format!(
            r#"{{"schema":"spl-asdlc/qa-report/3","candidate":"{candidate}","angle":"{angle}","item":"ABC-123","verdict":"{call}","checked":["the whole project"],"findings":[{findings}]}}"#
        )
    }

    fn verdict_json(candidate: &str, call: &str, judgments: &str) -> String {
        format!(
            r#"{{"schema":"spl-asdlc/qa-verdict/1","candidate":"{candidate}","item":"ABC-9","verdict":"{call}","between_angles":"The reports read together.","findings":[{judgments}]}}"#
        )
    }

    fn step_item(&self, candidate: &str, angle: Option<&str>) -> crate::tracker::Item {
        self.world
            .round(candidate)
            .into_iter()
            .find(|item| {
                match (
                    texts::bridge_item(&item.description, item.parent.as_deref()),
                    angle,
                ) {
                    (Some(BridgeItem::Angle { angle: found, .. }), Some(want)) => found == want,
                    (Some(BridgeItem::Consolidation { .. }), None) => true,
                    _ => false,
                }
            })
            .expect("release step item")
    }

    fn give_angle_report(&mut self, candidate: &str, angle: &str, findings: &str) {
        let number = self.next_pr;
        self.next_pr += 1;
        let item = self.step_item(candidate, Some(angle));
        let path = format!(".spl-asdlc/qa/{candidate}/{angle}.json");
        let mut pr = green(pull_request(number));
        pr.base_ref = BRANCH.into();
        pr.head_ref = format!("qa/{candidate}/{angle}");
        pr.body = format!("Angle {angle}, sub-item {}", item.key);
        pr.state = PrState::Merged;
        pr.merge_commit_sha = Some(format!("merge-of-{number}"));
        pr.merged_by = Some(Actor {
            login: bot("spl-asdlc"),
            is_bot: true,
        });
        let mut state = self.world.github.state.borrow_mut();
        state.compares.insert(
            (repo(), BRANCH.into(), pr.head_sha.clone()),
            cmp(CompareStatus::Ahead, &["report"], &[&path]),
        );
        state.files.insert(
            (repo(), format!("merge-of-{number}"), path),
            Ok(Self::report_json(candidate, angle, findings)),
        );
        state
            .merged_pulls
            .entry(repo())
            .or_insert_with(|| Ok(Vec::new()))
            .as_mut()
            .unwrap()
            .push(pr);
        drop(state);
        self.tick(&format!("accept {angle} report"));
        assert_eq!(
            self.world.tracker.item(&item.key).state.status,
            Some(Status::ToDeploy)
        );
    }

    fn give_verdict(&mut self, candidate: &str, call: &str, judgments: &str) {
        let number = self.next_pr;
        self.next_pr += 1;
        let item = self.step_item(candidate, None);
        let path = format!(".spl-asdlc/qa/{candidate}/consolidation.json");
        let verdict = Self::verdict_json(candidate, call, judgments).replace("ABC-9", &item.key);
        let mut pr = green(pull_request(number));
        pr.base_ref = BRANCH.into();
        pr.head_ref = format!("qa/{candidate}/consolidation");
        pr.body = format!("Verdict, coordination item {}", item.key);
        pr.author = Some(Actor {
            login: "coordinator-login".into(),
            is_bot: false,
        });
        pr.state = PrState::Merged;
        pr.merge_commit_sha = Some(format!("merge-of-{number}"));
        let mut state = self.world.github.state.borrow_mut();
        state.compares.insert(
            (repo(), BRANCH.into(), pr.head_sha.clone()),
            cmp(CompareStatus::Ahead, &["verdict"], &[&path]),
        );
        state
            .files
            .insert((repo(), format!("merge-of-{number}"), path), Ok(verdict));
        state
            .merged_pulls
            .entry(repo())
            .or_insert_with(|| Ok(Vec::new()))
            .as_mut()
            .unwrap()
            .push(pr);
        drop(state);
        self.tick("accept verdict");
        assert_eq!(
            self.world.tracker.item(&item.key).state.status,
            Some(Status::Done)
        );
    }

    fn give_clean_reports(&mut self, candidate: &str) {
        for angle in ["security", "product"] {
            self.give_angle_report(candidate, angle, "");
        }
    }

    fn approve_note(&self, candidate: &str, sha: &str) {
        let cut = if candidate == CAND2 { "c2" } else { "c1" };
        use crate::tick::release_note::Step;
        let note = self
            .world
            .note_task(Step::Write)
            .expect("release-note step");
        let unified = "# Changelog\n\n## [1.2.0](x) (2026-10-05)\n\n* You can now ship.\n";
        let mut state = self.world.github.state.borrow_mut();
        state.compares.insert(
            (repo(), cut.into(), BRANCH.into()),
            cmp(CompareStatus::Ahead, &[sha], &["CHANGELOG.md"]),
        );
        state.branches.insert(repo(), vec![tag(BRANCH, sha)]);
        state.files.insert(
            (repo(), sha.into(), "CHANGELOG.md".into()),
            Ok(unified.into()),
        );
        drop(state);
        self.world.done(&note.key);
        assert_eq!(
            self.world.tracker.item(&note.key).state.status,
            Some(Status::Done)
        );
    }

    fn assert_tagged(&self, sha: &str) {
        assert_eq!(self.world.go_writes(), go_lines(sha));
        assert!(self.world.github.release(&repo(), "acme-v1.2.0").is_ok());
    }

    fn finding_ticket(&self, id: &str) -> crate::tracker::Item {
        self.world
            .tracker
            .list_by_label(LABEL)
            .unwrap()
            .into_iter()
            .find(|item| item.title.starts_with(&format!("Finding {id}")))
            .expect("finding ticket")
    }

    fn fix_blocker_and_cut_next_candidate(&self, blocker: &crate::tracker::Item) {
        let mut pr = pull_request(80);
        pr.base_ref = BRANCH.into();
        pr.head_ref = format!("fix/{}-finding", blocker.key.to_lowercase());
        pr.state = PrState::Merged;
        pr.merge_commit_sha = Some("fix80".into());
        self.world
            .tracker
            .link(&blocker.key, "https://github.com/example-org/acme/pull/80");
        self.world
            .tracker
            .comment(
                &blocker.key,
                &texts::merged_comment(
                    "https://github.com/example-org/acme/pull/80",
                    BRANCH,
                    &texts::MergedBy::Outside("someone"),
                    Status::ToDeploy.name(),
                    "-",
                ),
            )
            .unwrap();
        self.world
            .tracker
            .set_status(&blocker.key, Status::ToDeploy, None)
            .unwrap();
        self.world.cut_rc2();
        let mut state = self.world.github.state.borrow_mut();
        state
            .merged_pulls
            .entry(repo())
            .or_insert_with(|| Ok(Vec::new()))
            .as_mut()
            .unwrap()
            .push(pr);
        state.compares.insert(
            (repo(), "fix80".into(), "c2".into()),
            cmp(CompareStatus::Ahead, &[], &[]),
        );
        state.runs.insert(
            (repo(), "release-gate.yml".into()),
            Ok(vec![
                gate_run(2, CAND2, "c2", Some("success")),
                gate_run(1, CAND, "c1", Some("success")),
            ]),
        );
    }
}

#[test]
fn candidate_passing_first_time_reaches_note_commit_and_tag() {
    let mut s = Scenario::new();
    s.cut_is_observed(CAND);
    s.give_clean_reports(CAND);
    s.give_verdict(CAND, "go", "");
    assert!(s.world.go_writes().is_empty());
    s.approve_note(CAND, "note1");
    s.tick("tag release after note");
    s.assert_tagged("note1");
}

#[test]
fn non_blocking_findings_reach_note_and_tag() {
    let mut s = Scenario::new();
    s.cut_is_observed(CAND);
    s.give_angle_report(CAND, "security", &finding("security-1", false));
    s.give_angle_report(CAND, "product", "");
    s.give_verdict(CAND, "go", &judged("security", "security-1", Some(false)));
    let finding = s.finding_ticket("security-1");
    assert_eq!(finding.state.status, Some(Status::Triage));
    assert!(
        !s.world
            .blocked_by(&s.world.release_item().key)
            .contains(&finding.key)
    );
    s.approve_note(CAND, "note1");
    s.tick("tag despite non-blocking finding");
    s.assert_tagged("note1");
}

#[test]
fn blocking_finding_holds_then_fixed_next_candidate_reaches_tag() {
    let mut s = Scenario::new();
    s.cut_is_observed(CAND);
    s.give_angle_report(CAND, "security", &finding("security-1", true));
    s.give_angle_report(CAND, "product", "");
    s.give_verdict(CAND, "hold", &judged("security", "security-1", Some(true)));
    let blocker = s.finding_ticket("security-1");
    assert!(
        s.world
            .blocked_by(&s.world.release_item().key)
            .contains(&blocker.key)
    );
    assert!(s.world.go_writes().is_empty());
    s.fix_blocker_and_cut_next_candidate(&blocker);
    s.tick("observe fixed rc.2");
    assert_eq!(s.world.round(CAND2).len(), 3);
    for step in s.world.round(CAND) {
        assert!(step.state.is_resolved(), "rc.1 step {} is open", step.key);
    }
    s.give_clean_reports(CAND2);
    s.give_verdict(CAND2, "go", "");
    s.approve_note(CAND2, "note2");
    s.tick("tag fixed rc.2");
    s.assert_tagged("note2");
}

#[test]
fn cancelled_release_tags_nothing_and_leaves_no_step_open() {
    let s = Scenario::new();
    s.cut_is_observed(CAND);
    let release = s.world.release_item();
    s.world.github.state.borrow_mut().compares.insert(
        (repo(), "main".into(), BRANCH.into()),
        cmp(CompareStatus::Identical, &[], &[]),
    );
    let tick = s.world.tick_ctx();
    let mut log = ActionLog::in_memory();
    crate::verbs::abandon(&tick, &mut log, "owner").unwrap();
    assert_eq!(
        s.world.tracker.item(&release.key).state.status,
        Some(Status::Canceled)
    );
    s.tick("pass after the abandon");
    assert!(s.world.go_writes().is_empty());
    for step in s.world.round(CAND) {
        assert!(
            matches!(step.state.status, Some(Status::Done | Status::Canceled)),
            "{} is open",
            step.key
        );
    }
}

#[test]
fn note_and_verdict_given_after_cut_reach_the_tag() {
    let mut s = Scenario::new();
    s.cut_is_observed(CAND);
    s.give_clean_reports(CAND);
    s.approve_note(CAND, "note1");
    s.tick("note alone cannot tag");
    assert!(s.world.go_writes().is_empty());
    s.give_verdict(CAND, "go", "");
    s.assert_tagged("note1");
}
