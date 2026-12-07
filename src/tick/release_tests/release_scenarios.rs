//! Whole-release scenarios that drive the real bridge one tick at a time.
//! Human inputs are behind process-step helpers so their representation can
//! change without rewriting the stories.

use super::*;

struct Scenario {
    world: World,
}

impl Scenario {
    fn new() -> Self {
        let mut world = World::new();
        world.tracker.milestones = true;
        world.tracker.decisions = true;
        world.tracker.implementation_blocks = true;
        world.tracker.implementation_in_blocked_by = true;
        world.tracker.release_steps = true;
        world.note_people(false);
        world.owner_known();
        Self { world }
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
            self.steps(candidate).len(),
            4,
            "two angles, verdict and release note"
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

    fn steps(&self, candidate: &str) -> Vec<crate::tracker::steps::ReleaseStep> {
        self.world
            .tracker
            .release_steps(&self.world.release_item().key)
            .unwrap()
            .into_iter()
            .filter(|s| s.spec.candidate == candidate)
            .collect()
    }

    fn step_item(&self, spec: crate::tracker::steps::StepSpec) -> crate::tracker::Item {
        self.steps(&spec.candidate)
            .into_iter()
            .find(|step| step.spec == spec)
            .map(|step| step.item)
            .expect("release step item")
    }

    fn give_result(&self, item: &crate::tracker::Item, json: &str) {
        let release = self.world.release_item();
        let author = item
            .assignee
            .as_ref()
            .or(release.assignee.as_ref())
            .expect("release owner or assigned release step");
        self.world.tracker.give_step_result(
            &item.key,
            author,
            Some(crate::tracker::steps::AuthorKind::Human),
            serde_json::from_str(json).unwrap(),
        );
    }

    fn give_angle_report(&mut self, candidate: &str, angle: &str, findings: &str) {
        let item = self.step_item(crate::tracker::steps::StepSpec::angle(angle, candidate));
        self.give_result(&item, &Self::report_json(candidate, angle, findings));
        self.tick(&format!("accept {angle} report"));
    }

    fn give_verdict(&mut self, candidate: &str, call: &str, judgments: &str) {
        let item = self.step_item(crate::tracker::steps::StepSpec::consolidation(candidate));
        let verdict = Self::verdict_json(candidate, call, judgments).replace("ABC-9", &item.key);
        self.give_result(&item, &verdict);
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

    fn approve_note(&self, candidate: &str) {
        let note = self.step_item(crate::tracker::steps::StepSpec::release_note(candidate));
        self.give_result(
            &note,
            r#"{"en":"You can now ship.","fr":"Vous pouvez maintenant livrer."}"#,
        );
    }

    /// The approved note committed by the bridge on the candidate `sha`,
    /// in one commit and through no PR, then the release tagged on that
    /// commit and published (ASDLC-7RBK).
    fn assert_tagged(&self, sha: &str) {
        let writes = self.world.github.writes();
        let commits: Vec<(usize, &String)> = writes
            .iter()
            .enumerate()
            .filter(|(_, l)| l.starts_with("commit-files "))
            .collect();
        let [(at, line)] = commits.as_slice() else {
            panic!("one note commit expected: {writes:#?}");
        };
        let prefix = format!("commit-files example-org/acme {BRANCH} on {sha} -> ");
        let rest = line
            .strip_prefix(&prefix)
            .unwrap_or_else(|| panic!("{line}"));
        let (note, files) = rest.split_once(' ').unwrap();
        assert!(files.starts_with("CHANGELOG.md "), "{line}");
        let tag = writes
            .iter()
            .position(|l| l.starts_with("create-tag"))
            .expect("the release tag");
        assert!(*at < tag, "the note commit precedes the tag: {writes:#?}");
        assert_eq!(self.world.go_writes(), go_lines(note));
        assert!(
            !writes.iter().any(|l| l.starts_with("create-pull")),
            "no release-note PR: {writes:#?}"
        );
        let changelog = self
            .world
            .github
            .file(&repo(), "CHANGELOG.md", note)
            .unwrap();
        assert!(changelog.contains("You can now ship."), "{changelog}");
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
    s.approve_note(CAND);
    s.tick("tag release after note");
    s.assert_tagged("c1");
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
    s.approve_note(CAND);
    s.tick("tag despite non-blocking finding");
    s.assert_tagged("c1");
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
    assert_eq!(s.steps(CAND2).len(), 4);
    for step in s.steps(CAND) {
        assert!(
            step.item.state.is_resolved(),
            "rc.1 step {} is open",
            step.item.key
        );
    }
    s.give_clean_reports(CAND2);
    s.give_verdict(CAND2, "go", "");
    s.approve_note(CAND2);
    s.tick("tag fixed rc.2");
    s.assert_tagged("c2");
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
    assert!(
        !s.world
            .github
            .writes()
            .iter()
            .any(|l| l.starts_with("commit-files")),
        "a cancelled release commits no note"
    );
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
    s.approve_note(CAND);
    s.tick("note alone cannot tag");
    assert!(s.world.go_writes().is_empty());
    s.give_verdict(CAND, "go", "");
    s.assert_tagged("c1");
}

/// A pass that finds the approved note already committed on the release
/// branch (its tag failed after the commit) tags that commit, without a
/// second commit (ASDLC-7RBK).
#[test]
fn a_pass_that_finds_the_note_committed_tags_without_a_second_commit() {
    let mut s = Scenario::new();
    s.cut_is_observed(CAND);
    s.give_clean_reports(CAND);
    s.give_verdict(CAND, "go", "");
    s.world.github.state.borrow_mut().failing_writes.push((
        "create-tag".into(),
        crate::github::WriteError {
            what: "tag".into(),
            status: Some(502),
            detail: "down".into(),
        },
    ));
    s.approve_note(CAND);
    s.world.tick();
    assert!(s.world.go_writes().is_empty(), "the tag failed");
    s.world.github.state.borrow_mut().failing_writes.clear();
    s.tick("tag the committed note");
    s.assert_tagged("c1");
}

/// A release branch that moved since the candidate by more than the note is
/// never tagged on its tip, nor given the note: the next candidate is.
#[test]
fn a_branch_moved_since_the_candidate_gets_no_note_commit_nor_tag() {
    let mut s = Scenario::new();
    s.cut_is_observed(CAND);
    s.give_clean_reports(CAND);
    s.give_verdict(CAND, "go", "");
    {
        let mut state = s.world.github.state.borrow_mut();
        state.branches.insert(repo(), vec![tag(BRANCH, "fix9")]);
    }
    s.approve_note(CAND);
    let report = s.world.tick();
    assert!(!report.ok(), "the GO is held and said");
    let writes = s.world.github.writes();
    assert!(
        !writes
            .iter()
            .any(|l| l.starts_with("commit-files") || l.starts_with("create-tag")),
        "{writes:#?}"
    );
}

/// A repository only partly migrated to the tracker-native release process
/// (a step PR of the old process still open, or a verdict file committed on
/// the release branch) is refused a cut, with the reason (ASDLC-7RBK, rule SF4X).
#[test]
fn a_partly_migrated_repository_is_refused_a_cut() {
    let s = Scenario::new();
    s.cut_is_observed(CAND);
    let cut = |s: &Scenario| {
        let tick = s.world.tick_ctx();
        let mut log = ActionLog::in_memory();
        crate::verbs::cut_on(&tick, &mut log, false, Some(BRANCH), "owner")
    };
    let mut step_pr = pull_request(81);
    step_pr.head_ref = format!("qa/{CAND}/security");
    step_pr.base_ref = BRANCH.into();
    s.world
        .github
        .state
        .borrow_mut()
        .open_pulls
        .insert(repo(), Ok(vec![step_pr]));
    let why = cut(&s).unwrap_err();
    assert!(why.contains("only partly migrated"), "{why}");
    assert!(why.contains("step PR #81"), "{why}");

    s.world
        .github
        .state
        .borrow_mut()
        .open_pulls
        .insert(repo(), Ok(Vec::new()));
    let record = s.world.tick_ctx().config.release.record.clone();
    let root = record
        .split("{candidate}")
        .next()
        .unwrap()
        .trim_end_matches('/')
        .to_string();
    let verdict = crate::method::release::verdict::path(&record, CAND);
    {
        let mut state = s.world.github.state.borrow_mut();
        state
            .dirs
            .insert((repo(), BRANCH.into(), root), Ok(vec![CAND.into()]));
        state
            .files
            .insert((repo(), BRANCH.into(), verdict.clone()), Ok("{}".into()));
    }
    let why = cut(&s).unwrap_err();
    assert!(
        why.contains(&format!("the verdict file {verdict}")),
        "{why}"
    );
    assert!(
        !s.world
            .github
            .writes()
            .iter()
            .any(|l| l.starts_with("dispatch")),
        "nothing dispatched"
    );
    s.world
        .github
        .state
        .borrow_mut()
        .files
        .remove(&(repo(), BRANCH.into(), verdict));
    let line = cut(&s).expect("a migrated repository is cut");
    assert!(line.contains("action candidate"), "{line}");
}
