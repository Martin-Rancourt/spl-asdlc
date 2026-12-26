//! Whole-release scenarios that drive the real bridge one tick at a time.
//! Human inputs are behind process-step helpers so their representation can
//! change without rewriting the stories.

use super::*;

fn is_note(spec: &crate::tracker::steps::StepSpec) -> bool {
    use crate::tracker::steps::StepKind;
    spec.kind == StepKind::ReleaseNote
        || (spec.kind == StepKind::Review && spec.angle.as_deref() == Some("release_note"))
}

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
        world.tracker.blocked_steps = true;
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
        assert_eq!(self.steps(candidate).len(), 3, "two angles and verdict");
        assert!(
            self.has_note_step(candidate),
            "the release note opens with the angles (ASDLC-8DRJ)"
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

    fn all_steps(&self) -> Vec<crate::tracker::steps::ReleaseStep> {
        self.world
            .tracker
            .release_steps(&self.world.release_item().key)
            .unwrap()
    }

    /// The candidate's own QA steps: its angles and its consolidation, the
    /// release's note steps apart (one per release, ASDLC-8DRJ).
    fn steps(&self, candidate: &str) -> Vec<crate::tracker::steps::ReleaseStep> {
        self.all_steps()
            .into_iter()
            .filter(|s| s.spec.candidate == candidate && !is_note(&s.spec))
            .collect()
    }

    /// The release's note steps, whatever the candidate that opened them.
    fn note_steps(&self) -> Vec<crate::tracker::steps::ReleaseStep> {
        self.all_steps()
            .into_iter()
            .filter(|s| is_note(&s.spec))
            .collect()
    }

    /// Whether the release has its note step: one per release, which
    /// `_candidate` takes as any other (ASDLC-8DRJ).
    fn has_note_step(&self, _candidate: &str) -> bool {
        self.note_steps()
            .iter()
            .any(|s| s.spec.kind == crate::tracker::steps::StepKind::ReleaseNote)
    }

    /// The step `spec` names; for a note step, the release's one, whatever
    /// the candidate `spec` names.
    fn step_item(&self, spec: crate::tracker::steps::StepSpec) -> crate::tracker::Item {
        if is_note(&spec) {
            return self
                .note_steps()
                .into_iter()
                .find(|s| s.spec.kind == spec.kind)
                .map(|s| s.item)
                .expect("release note step item");
        }
        self.steps(&spec.candidate)
            .into_iter()
            .find(|step| step.spec == spec)
            .map(|step| step.item)
            .expect("release step item")
    }

    fn give_result(&self, item: &crate::tracker::Item, json: &str) {
        let owner = self.world.tracker.user("owner-handle").unwrap();
        let author = item.assignee.as_ref().unwrap_or(&owner);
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
        // rc.2 embarks the fix's ticket beside rc.1's: its tickets changed.
        state.compares.insert(
            (repo(), "acme-v1.1.0".into(), "c2".into()),
            cmp(CompareStatus::Ahead, &["m1", "fix80"], &["src/a.rs"]),
        );
        state.commit_pulls.insert(
            (repo(), "fix80".into()),
            Ok(vec![crate::github::CommitPull {
                number: 80,
                url: "https://github.com/example-org/acme/pull/80".into(),
                title: "fix: the finding".into(),
                merge_commit_sha: Some("fix80".into()),
                base_ref: BRANCH.into(),
                head_ref: format!("fix/{}-finding", blocker.key.to_lowercase()),
                ..crate::github::CommitPull::default()
            }]),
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
    // The note is written while the QA runs (ASDLC-8DRJ).
    s.approve_note(CAND);
    let note = s.step_item(crate::tracker::steps::StepSpec::release_note(CAND));
    s.give_angle_report(CAND, "security", &finding("security-1", true));
    s.give_angle_report(CAND, "product", "");
    s.give_verdict(CAND, "hold", &judged("security", "security-1", Some(true)));
    s.tick("a pass after the hold");
    let blocker = s.finding_ticket("security-1");
    assert!(
        s.world
            .blocked_by(&s.world.release_item().key)
            .contains(&blocker.key)
    );
    assert!(s.world.go_writes().is_empty());
    s.fix_blocker_and_cut_next_candidate(&blocker);
    s.tick("observe fixed rc.2");
    assert_eq!(s.steps(CAND2).len(), 3);
    for step in s.steps(CAND) {
        assert!(
            step.item.state.is_resolved(),
            "rc.1 step {} is open",
            step.item.key
        );
    }
    // One note per release (ASDLC-MHAD): rc.2 takes the same step, sent back
    // since its tickets changed.
    let notes = s.note_steps();
    assert_eq!(notes.len(), 1, "{notes:#?}");
    assert_eq!(notes[0].item.key, note.key);
    assert!(!notes[0].item.state.is_resolved());
    assert!(
        s.world
            .tracker
            .comments(&note.key)
            .unwrap()
            .iter()
            .any(|c| c.by_bridge && c.body.contains("changes the release's tickets")),
        "the note step is sent back"
    );
    s.give_clean_reports(CAND2);
    s.give_verdict(CAND2, "go", "");
    assert!(
        s.world.go_writes().is_empty(),
        "the note written for rc.1's tickets does not count for rc.2"
    );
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

/// ASDLC-8DRJ: the note step opens with the angles, at the pass that finds
/// the gate green, and a note written while the QA runs lets the GO come at
/// the very pass that takes the coordinator's `go`, with no extra pass.
#[test]
fn the_note_step_opens_with_the_angles_and_the_go_comes_with_the_verdict() {
    let mut s = Scenario::new();
    s.cut_is_observed(CAND);
    let note = s.step_item(crate::tracker::steps::StepSpec::release_note(CAND));
    assert_eq!(note.title, "Write the release note of acme 1.2.0");
    s.approve_note(CAND);
    s.give_clean_reports(CAND);
    assert!(
        s.world.go_writes().is_empty(),
        "the GO waits for the verdict"
    );
    assert_eq!(s.note_steps().len(), 1, "the note step is created once");
    s.give_verdict(CAND, "go", "");
    s.assert_tagged("c1");
}

/// ASDLC-8DRJ (the acceptance test): the note and its review open with the
/// angles; a later candidate that embarks the same tickets takes the same
/// steps and keeps the approved note, so its GO comes at the pass that takes
/// its verdict.
#[test]
fn the_note_step_opens_with_the_angles_and_a_candidate_with_the_same_tickets_keeps_the_approved_note()
 {
    use crate::tracker::steps::{AuthorKind, StepKind, StepSpec};
    let mut s = Scenario::new();
    s.world.note_people(true);
    s.tick("observe candidate cut");
    assert_eq!(s.steps(CAND).len(), 3, "two angles and verdict");
    let notes = s.note_steps();
    assert_eq!(notes.len(), 2, "the note and its review: {notes:#?}");
    let note = s.step_item(StepSpec::release_note(CAND));
    let review = s.step_item(StepSpec::review("release_note", CAND));
    let write = |item: &crate::tracker::Item, json: &str| {
        s.world.tracker.give_step_result(
            &item.key,
            item.assignee.as_ref().expect("a configured participant"),
            Some(AuthorKind::Agent),
            serde_json::from_str(json).unwrap(),
        );
    };
    write(
        &note,
        r#"{"en":"You can now ship.","fr":"Vous pouvez maintenant livrer."}"#,
    );
    write(&review, r#"{"approved":true}"#);
    s.tick("the note approved while the QA runs");
    // rc.2 is cut on the same tickets (no fix in its range).
    s.world.cut_rc2();
    s.world.gate(vec![
        gate_run(2, CAND2, "c2", Some("success")),
        gate_run(1, CAND, "c1", Some("success")),
    ]);
    s.tick("observe rc.2");
    assert_eq!(s.steps(CAND2).len(), 3);
    let notes = s.note_steps();
    assert_eq!(notes.len(), 2, "never a second note step: {notes:#?}");
    for n in &notes {
        assert!(!n.item.state.is_resolved(), "{} stays open", n.item.key);
        assert!(
            [note.key.as_str(), review.key.as_str()].contains(&n.item.key.as_str()),
            "{notes:#?}"
        );
    }
    assert!(
        s.world
            .tracker
            .comments(&note.key)
            .unwrap()
            .iter()
            .any(|c| c.by_bridge && c.body.contains("embarks the same tickets")),
        "the note stands for rc.2"
    );
    assert!(
        notes
            .iter()
            .all(|n| n.spec.kind != StepKind::ReleaseNote || n.writes.len() == 1),
        "nobody wrote the note again"
    );
    s.give_clean_reports(CAND2);
    assert!(s.world.go_writes().is_empty());
    s.give_verdict(CAND2, "go", "");
    s.assert_tagged("c2");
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

/// ASDLC-K4WG: a step's assignee in the tracker is a field any participant
/// can write. A step reassigned after its creation to another agent, which
/// then writes a `go` report, verdict or note, does not count: the angle
/// stays offered, the verdict missing, nothing is tagged. This holds for an
/// angle given by the configuration, an unassigned angle, the consolidation
/// and the release note; the participants the configuration names still
/// give their results, and the release then tags.
#[test]
fn a_step_reassigned_to_another_agent_gives_no_result() {
    use crate::tracker::User;
    use crate::tracker::steps::{AuthorKind, StepSpec};

    let mut s = Scenario::new();
    let qa = User {
        id: "u-security-qa".into(),
        name: "security-qa-handle".into(),
    };
    let rogue = User {
        id: "u-rogue".into(),
        name: "rogue-agent".into(),
    };
    let coordinator = super::release_coordinator();
    let writer = User {
        id: "u-writer".into(),
        name: "writer-handle".into(),
    };
    s.world
        .config
        .release
        .angles
        .iter_mut()
        .find(|a| a.key == "security")
        .unwrap()
        .assignee = Some(qa.name.clone());
    assert!(
        s.world
            .config
            .release
            .angles
            .iter()
            .any(|a| a.key == "product" && a.assignee.is_none()),
        "the product angle is unassigned"
    );
    s.world.tracker.state.borrow_mut().users.extend([
        qa.clone(),
        rogue.clone(),
        coordinator.clone(),
    ]);
    s.cut_is_observed(CAND);

    let security = s.step_item(StepSpec::angle("security", CAND));
    let product = s.step_item(StepSpec::angle("product", CAND));
    let consolidation = s.step_item(StepSpec::consolidation(CAND));
    assert_eq!(security.assignee.as_ref(), Some(&qa));
    assert_eq!(product.assignee, None);
    assert_eq!(consolidation.assignee.as_ref(), Some(&coordinator));

    let agent_writes = |item: &crate::tracker::Item, json: String| {
        s.world.tracker.assign(&item.key, Some(&rogue)).unwrap();
        s.world.tracker.give_step_result(
            &item.key,
            &rogue,
            Some(AuthorKind::Agent),
            serde_json::from_str(&json).unwrap(),
        );
    };
    for (item, angle) in [(&security, "security"), (&product, "product")] {
        agent_writes(item, Scenario::report_json(CAND, angle, ""));
    }
    agent_writes(
        &consolidation,
        Scenario::verdict_json(CAND, "go", "").replace("ABC-9", &consolidation.key),
    );
    s.tick("results of an agent that reassigned the steps to itself");
    s.tick("a second pass changes nothing");
    assert!(s.world.go_writes().is_empty(), "nothing is tagged");
    let told = |s: &Scenario, item: &crate::tracker::Item| {
        s.world
            .tracker
            .writes()
            .iter()
            .filter(|l| {
                l.starts_with(&format!("comment {} ", item.key))
                    && l.contains("step-result-ignored")
            })
            .count()
    };
    for item in [&security, &product] {
        assert_eq!(told(&s, item), 1, "{} tells the rogue agent once", item.key);
    }
    assert_ne!(
        s.world.tracker.item(&consolidation.key).state.status,
        Some(Status::Done),
        "no verdict was taken"
    );

    // The angles in from their legitimate authors: the rogue verdict and
    // note still do not count.
    let read = |s: &Scenario| {
        let tick = s.world.tick_ctx();
        let mut log = ActionLog::in_memory();
        let mut report = Report::default();
        let item = s.world.release_item();
        let steps = s.world.tracker.release_steps(&item.key).unwrap();
        let candidate = super::super::release::Candidate {
            tag: CAND.into(),
            version: crate::method::release::shape::Version::parse("1.2.0").unwrap(),
            rc: 1,
            sha: "c1".into(),
            class: String::new(),
            tagged_at: None,
            first_rc: 1,
        };
        let offered = ["security".to_string(), "product".to_string()];
        super::super::release_steps::read(
            &tick,
            &mut log,
            &mut report,
            &item,
            &candidate,
            &steps,
            &offered,
            true,
        )
    };
    let before = read(&s);
    assert!(
        before
            .states
            .iter()
            .all(|(_, st)| *st == crate::method::release::go::AngleState::Offered),
        "{:?}",
        before.states
    );
    assert_eq!(before.verdict, VerdictState::Missing);
    assert!(!before.notes_ready);

    s.world.tracker.give_step_result(
        &security.key,
        &qa,
        Some(AuthorKind::Agent),
        serde_json::from_str(&Scenario::report_json(CAND, "security", "")).unwrap(),
    );
    s.give_result(&product, &Scenario::report_json(CAND, "product", ""));
    s.tick("the legitimate reports");
    let after = read(&s);
    assert!(
        after
            .states
            .iter()
            .all(|(_, st)| *st == crate::method::release::go::AngleState::Merged),
        "{:?}",
        after.states
    );
    assert_eq!(after.verdict, VerdictState::Missing);
    assert!(!after.notes_ready);
    assert_eq!(
        told(&s, &consolidation),
        1,
        "the consolidation tells the rogue agent once"
    );
    assert!(s.world.go_writes().is_empty(), "nothing is tagged");

    // The configured coordinator, an agent, gives its verdict: the
    // candidate passed, its note step comes (ASDLC-MHAD).
    s.world.tracker.give_step_result(
        &consolidation.key,
        &coordinator,
        Some(AuthorKind::Agent),
        serde_json::from_str(
            &Scenario::verdict_json(CAND, "go", "").replace("ABC-9", &consolidation.key),
        )
        .unwrap(),
    );
    s.tick("the configured coordinator's verdict");
    let note = s.step_item(StepSpec::release_note(CAND));
    assert_eq!(note.assignee.as_ref(), Some(&writer));

    // A rogue note does not count; the configured writer's does, and it tags.
    agent_writes(
        &note,
        r#"{"en":"Rogue note.","fr":"Note pirate."}"#.to_string(),
    );
    s.tick("a note of an agent that reassigned the step to itself");
    s.tick("a second pass changes nothing");
    assert!(!read(&s).notes_ready);
    assert_eq!(
        told(&s, &note),
        1,
        "the note step tells the rogue agent once"
    );
    assert!(s.world.go_writes().is_empty(), "nothing is tagged");
    s.world.tracker.give_step_result(
        &note.key,
        &writer,
        Some(AuthorKind::Agent),
        serde_json::from_str(r#"{"en":"You can now ship.","fr":"Vous pouvez maintenant livrer."}"#)
            .unwrap(),
    );
    s.tick("the configured writer's note");
    s.assert_tagged("c1");
}

/// ASDLC-JU5C: with `release.note_reviewer`, the review step's result is an
/// approval or a rejection, bound to the note it reviewed. (1) A rejection
/// gives no note commit, tag nor release; (2) a note written again after an
/// approval is not reviewed: nothing is committed nor tagged, and the
/// review step says so once, until the reviewer approves again; (3) an
/// approval of the current note reaches the commit and the tag.
#[test]
fn a_note_review_that_rejects_or_predates_the_note_holds_the_go() {
    use crate::tracker::User;
    use crate::tracker::steps::{AuthorKind, StepSpec};

    let mut s = Scenario::new();
    s.world.note_people(true);
    s.tick("observe candidate cut");
    assert_eq!(s.steps(CAND).len(), 3, "two angles and verdict");
    assert_eq!(
        s.note_steps().len(),
        2,
        "the note and its review open with the angles (ASDLC-8DRJ)"
    );
    s.give_clean_reports(CAND);
    s.give_verdict(CAND, "go", "");
    let writer = User {
        id: "u-writer".into(),
        name: "writer-handle".into(),
    };
    let reviewer = User {
        id: "u-reviewer".into(),
        name: "reviewer-handle".into(),
    };
    let note = s.step_item(StepSpec::release_note(CAND));
    let review = s.step_item(StepSpec::review("release_note", CAND));
    let write = |item: &crate::tracker::Item, author: &User, json: &str| {
        s.world.tracker.give_step_result(
            &item.key,
            author,
            Some(AuthorKind::Agent),
            serde_json::from_str(json).unwrap(),
        );
    };
    let nothing_published = |s: &Scenario, step: &str| {
        let writes = s.world.github.writes();
        assert!(
            !writes.iter().any(|l| l.starts_with("commit-files")
                || l.starts_with("create-tag")
                || l.starts_with("create-release")),
            "{step}: {writes:#?}"
        );
        assert!(s.world.go_writes().is_empty(), "{step}");
    };

    // (1) A rejection holds the GO.
    write(
        &note,
        &writer,
        r#"{"en":"First draft.","fr":"Premier jet."}"#,
    );
    write(
        &review,
        &reviewer,
        r#"{"approved":false,"reason":"rejected: wrong content"}"#,
    );
    s.tick("a rejected note");
    nothing_published(&s, "a rejected note");

    // A result without `approved` is no approval either.
    write(&review, &reviewer, r#"{"ok":true}"#);
    s.tick("a review result without approved");
    nothing_published(&s, "a review result without approved");

    // (2) An approval, then the note written again: the new text is not reviewed.
    write(&review, &reviewer, r#"{"approved":true}"#);
    write(
        &note,
        &writer,
        r#"{"en":"You can now ship.","fr":"Vous pouvez maintenant livrer."}"#,
    );
    s.tick("a note written after its approval");
    s.tick("a second pass changes nothing");
    nothing_published(&s, "a note written after its approval");
    let stale = s
        .world
        .tracker
        .writes()
        .iter()
        .filter(|l| {
            l.starts_with(&format!("comment {} ", review.key)) && l.contains("step-review-stale")
        })
        .count();
    assert_eq!(
        stale, 1,
        "the review step says once the approval predates the note"
    );

    // (3) The reviewer approves the current note: committed and tagged.
    write(&review, &reviewer, r#"{"approved":true}"#);
    s.tick("the current note approved");
    s.assert_tagged("c1");
}

/// ASDLC-JJZR: the verdict is bound to the angle reports it judged by when
/// it was written, not only by their finding ids. With a go verdict judging
/// security-1 non-blocking, the security step's result written again
/// (security-1 blocking, new text) gives no note commit, tag nor release
/// until a verdict written after it is given; the consolidation step says
/// once why and is put back In Progress for its coordinator.
#[test]
fn a_report_rewritten_after_the_verdict_holds_the_go() {
    use crate::tracker::steps::StepSpec;

    let mut s = Scenario::new();
    s.cut_is_observed(CAND);
    s.give_angle_report(CAND, "security", &finding("security-1", false));
    s.give_angle_report(CAND, "product", "");
    s.give_verdict(CAND, "go", &judged("security", "security-1", Some(false)));
    s.approve_note(CAND);
    let security = s.step_item(StepSpec::angle("security", CAND));
    let rewritten = finding("security-1", true).replace(
        r#""summary":"Finding security-1""#,
        r#""summary":"Finding security-1 rewritten after the verdict""#,
    );
    s.give_result(
        &security,
        &Scenario::report_json(CAND, "security", &rewritten),
    );
    s.tick("a report written after the verdict");
    s.tick("a second pass changes nothing");
    let writes = s.world.github.writes();
    assert!(
        !writes.iter().any(|l| l.starts_with("commit-files")
            || l.starts_with("create-tag")
            || l.starts_with("create-release")),
        "{writes:#?}"
    );
    assert!(s.world.go_writes().is_empty());
    let cons = s.step_item(StepSpec::consolidation(CAND));
    let stale = s
        .world
        .tracker
        .writes()
        .iter()
        .filter(|l| {
            l.starts_with(&format!("comment {} ", cons.key)) && l.contains("step-verdict-stale")
        })
        .count();
    assert_eq!(
        stale, 1,
        "the consolidation step says once the verdict predates a report"
    );
    assert_eq!(
        s.world.tracker.item(&cons.key).state.status,
        Some(Status::InProgress),
        "the coordinator is served the consolidation again"
    );

    // A verdict written after the rewritten report counts again.
    s.give_verdict(CAND, "go", &judged("security", "security-1", Some(false)));
    s.assert_tagged("c1");
}

/// ASDLC-8D5N (release_note): a note step result carrying an identifier
/// form that check-no-instance-names refuses is not committed and is told on
/// the step. The GO commits the note through no PR, so the bridge reads it
/// before: nothing is committed, tagged nor published, the step says which
/// form once (without quoting the note), and a clean note written again
/// reaches the commit and the tag.
#[test]
fn a_note_step_result_carrying_an_identifier_form_that_check_no_instance_names_refuses_is_not_committed_and_is_told_on_the_step()
 {
    let mut s = Scenario::new();
    s.cut_is_observed(CAND);
    s.give_clean_reports(CAND);
    s.give_verdict(CAND, "go", "");
    let note = s.step_item(crate::tracker::steps::StepSpec::release_note(CAND));
    // Built at run time: the repository itself carries no e-mail address.
    let address = format!("{}@{}", "someone", "example.org");
    let json = serde_json::json!({
        "en": format!("Write to {address} for help."),
        "fr": "Vous pouvez maintenant livrer.",
    });
    s.give_result(&note, &json.to_string());
    s.tick("a note carrying an e-mail address");
    s.tick("a second pass says nothing again");
    let writes = s.world.github.writes();
    assert!(
        !writes.iter().any(|l| l.starts_with("commit-files")
            || l.starts_with("create-tag")
            || l.starts_with("create-release")),
        "{writes:#?}"
    );
    assert!(s.world.go_writes().is_empty());
    let told: Vec<String> = s
        .world
        .tracker
        .comments(&note.key)
        .unwrap()
        .into_iter()
        .filter(|c| c.body.contains("step-result-invalid"))
        .map(|c| c.body)
        .collect();
    let [said] = told.as_slice() else {
        panic!("told once on the step: {told:#?}");
    };
    assert!(
        said.contains("`en` text carries an e-mail address"),
        "{said}"
    );
    assert!(!said.contains(&address), "the note is never quoted: {said}");

    s.approve_note(CAND);
    s.tick("tag release after a clean note");
    s.assert_tagged("c1");
}

/// ASDLC-8D5N (release_note): with a forbidden-words list configured, a
/// note step result carrying one of the words is not committed and is told
/// on the step, exactly as an identifier form is above: the GO commits the
/// note through no PR, so `scripts/check-no-instance-names.sh` never reads
/// it for these words either; the bridge reads the host's own
/// `SPL_ASDLC_FORBIDDEN_WORDS` first.
#[test]
fn with_a_forbidden_words_list_configured_a_note_step_result_carrying_one_of_the_words_is_not_committed_and_is_told_on_the_step()
 {
    let mut s = Scenario::new();
    s.world.forbid_words(&["Acme"]);
    s.cut_is_observed(CAND);
    s.give_clean_reports(CAND);
    s.give_verdict(CAND, "go", "");
    let note = s.step_item(crate::tracker::steps::StepSpec::release_note(CAND));
    let json = serde_json::json!({
        "en": "Thanks to the Acme team for the fix.",
        "fr": "Vous pouvez maintenant livrer.",
    });
    s.give_result(&note, &json.to_string());
    s.tick("a note carrying a forbidden word");
    s.tick("a second pass says nothing again");
    let writes = s.world.github.writes();
    assert!(
        !writes.iter().any(|l| l.starts_with("commit-files")
            || l.starts_with("create-tag")
            || l.starts_with("create-release")),
        "{writes:#?}"
    );
    assert!(s.world.go_writes().is_empty());
    let told: Vec<String> = s
        .world
        .tracker
        .comments(&note.key)
        .unwrap()
        .into_iter()
        .filter(|c| c.body.contains("step-result-invalid"))
        .map(|c| c.body)
        .collect();
    let [said] = told.as_slice() else {
        panic!("told once on the step: {told:#?}");
    };
    assert!(
        said.contains("`en` text carries the word \"Acme\""),
        "{said}"
    );
    assert!(
        !said.contains("Thanks to the Acme team"),
        "the note is never quoted: {said}"
    );

    s.give_result(
        &note,
        &serde_json::json!({
            "en": "Thanks to the team for the fix.",
            "fr": "Vous pouvez maintenant livrer.",
        })
        .to_string(),
    );
    s.approve_note(CAND);
    s.tick("tag release after a clean note");
    s.assert_tagged("c1");
}

/// ASDLC-PRNF (release_note / doctor): with SPL_ASDLC_FORBIDDEN_WORDS
/// unset, the bridge reports that only identifier forms were checked. The
/// list is optional, so the note is committed and tagged all the same, but
/// the note step says once, and never again, that no forbidden word was
/// checked, as `scripts/check-no-instance-names.sh` says in the same case;
/// with the list set, nothing of the kind is said.
#[test]
fn with_spl_asdlc_forbidden_words_unset_the_bridge_reports_that_only_identifier_forms_were_checked()
{
    let told = |s: &Scenario, key: &str| -> Vec<String> {
        s.world
            .tracker
            .comments(key)
            .unwrap()
            .into_iter()
            .filter(|c| c.body.contains("note-forbidden-words-unset"))
            .map(|c| c.body)
            .collect()
    };
    let mut s = Scenario::new();
    s.cut_is_observed(CAND);
    s.give_clean_reports(CAND);
    s.give_verdict(CAND, "go", "");
    s.approve_note(CAND);
    s.tick("tag release after the note");
    s.tick("a second pass says nothing again");
    s.assert_tagged("c1");
    let note = s.step_item(crate::tracker::steps::StepSpec::release_note(CAND));
    let said = told(&s, &note.key);
    let [said] = said.as_slice() else {
        panic!("told once on the note step: {said:#?}");
    };
    assert!(
        said.contains("SPL_ASDLC_FORBIDDEN_WORDS is not set")
            && said.contains("only identifier forms were checked"),
        "{said}"
    );

    let mut s = Scenario::new();
    s.world.forbid_words(&["Acme"]);
    s.cut_is_observed(CAND);
    s.give_clean_reports(CAND);
    s.give_verdict(CAND, "go", "");
    s.approve_note(CAND);
    s.tick("tag release after the note");
    s.assert_tagged("c1");
    let note = s.step_item(crate::tracker::steps::StepSpec::release_note(CAND));
    assert!(told(&s, &note.key).is_empty(), "the list is set");
}

/// ASDLC-AW5J: what was seen at a candidate of a real release, replayed. The
/// coordinator's agent asks for its next item right after each write of the
/// pass that creates the steps, and is never given the consolidation; once
/// the last angle's report is taken it is given it at once. The blocks are
/// there from the creation to the end.
#[test]
fn the_consolidation_is_held_until_every_angle_report_is_in() {
    use crate::tracker::steps::StepSpec;
    let mut s = Scenario::new();
    s.cut_is_observed(CAND);
    let cons = s.step_item(StepSpec::consolidation(CAND));
    let security = s.step_item(StepSpec::angle("security", CAND)).key;
    let product = s.step_item(StepSpec::angle("product", CAND)).key;
    let status = |s: &Scenario, key: &str| s.world.tracker.item(key).state.status;
    let mut both = vec![security.clone(), product.clone()];
    both.sort();
    let held = |s: &Scenario| {
        let r = s.world.tracker.relations(&cons.key).unwrap();
        let mut b: Vec<String> = r
            .blocked_by_implementation
            .into_iter()
            .map(|r| r.other)
            .collect();
        b.sort();
        assert_eq!(b, both, "every block stays, freed or not");
        !s.world.tracker.servable(&cons.key)
    };
    let created: Vec<String> = s
        .world
        .tracker
        .writes()
        .into_iter()
        .filter(|w| w.starts_with("create step") && w.contains("onsolidation"))
        .collect();
    assert!(
        created.len() == 1 && both.iter().all(|k| created[0].contains(k.as_str())),
        "created with both blocks: {created:?}"
    );
    assert!(held(&s));
    assert!(
        s.world.tracker.consolidations_served().is_empty(),
        "never served between two writes of the pass"
    );
    let before = s.world.tracker.writes().len();
    s.tick("a pass with no report changes nothing");
    assert_eq!(s.world.tracker.writes().len(), before);

    // An invalid report is no report.
    let item = s.step_item(StepSpec::angle("product", CAND));
    let invalid =
        Scenario::report_json(CAND, "product", "").replace(r#"["the whole project"]"#, "[]");
    s.give_result(&item, &invalid);
    s.tick("invalid product report");
    assert!(held(&s));
    assert_eq!(status(&s, &product), Some(Status::Ready));

    s.give_angle_report(CAND, "security", "");
    assert_eq!(status(&s, &security), Some(Status::ToDeploy));
    assert!(held(&s), "product still late");
    s.give_angle_report(CAND, "product", "");
    assert_eq!(status(&s, &product), Some(Status::ToDeploy));
    assert!(!held(&s), "served at once, with no human action");

    // A report written again, invalid: its angle works again, and holds.
    s.give_result(&item, &invalid);
    s.tick("product report no longer valid");
    assert_eq!(status(&s, &product), Some(Status::InProgress));
    assert!(held(&s));
    s.give_angle_report(CAND, "product", "");
    assert!(!held(&s));

    s.give_verdict(CAND, "go", "");
    held(&s);
    assert!(
        !s.world
            .tracker
            .writes()
            .iter()
            .any(|w| w.starts_with("unrelate")),
        "no block is ever removed"
    );
    // The candidate over, its angle steps close as every step does.
    s.approve_note(CAND);
    s.tick("tag");
    s.tick("after the publication");
    for key in [&security, &product] {
        assert_eq!(status(&s, key), Some(Status::Done), "{key}");
    }
}

/// ASDLC-AW5J: a step closed with no report is no report: it is served
/// again and holds the consolidation, while one a person canceled is left.
#[test]
fn an_angle_step_done_without_a_report_goes_back_to_work() {
    use crate::tracker::steps::StepSpec;
    let s = Scenario::new();
    s.cut_is_observed(CAND);
    let cons = s.step_item(StepSpec::consolidation(CAND)).key;
    let security = s.step_item(StepSpec::angle("security", CAND)).key;
    let product = s.step_item(StepSpec::angle("product", CAND)).key;
    s.world
        .tracker
        .set_status(&security, Status::Done, None)
        .unwrap();
    s.world
        .tracker
        .set_status(&product, Status::Canceled, None)
        .unwrap();
    s.tick("a pass after the two closings");
    let status = |key: &str| s.world.tracker.item(key).state.status;
    assert_eq!(status(&security), Some(Status::InProgress));
    assert_eq!(status(&product), Some(Status::Canceled));
    assert!(!s.world.tracker.servable(&cons));
}

/// ASDLC-AW5J: a candidate in flight when the runner learns to create
/// blocked steps: the blocks an older bridge laid become implementation
/// blocks, those it removed come back, already freed.
#[test]
fn a_candidate_created_before_blocked_steps_gets_its_blocks() {
    use crate::tracker::steps::StepSpec;
    let mut s = Scenario::new();
    s.world.tracker.blocked_steps = false;
    s.cut_is_observed(CAND);
    s.give_angle_report(CAND, "security", "");
    s.world.tracker.blocked_steps = true;
    s.tick("the runner is updated");
    let cons = s.step_item(StepSpec::consolidation(CAND)).key;
    let r = s.world.tracker.relations(&cons).unwrap();
    assert_eq!(r.blocked_by_implementation.len(), 2, "{r:?}");
    assert!(!s.world.tracker.servable(&cons), "product still late");
    s.give_angle_report(CAND, "product", "");
    assert!(s.world.tracker.servable(&cons));
}

/// ASDLC-AW5J: an angle step that could not be created would not block the
/// consolidation: neither exists until the pass that creates both.
#[test]
fn the_consolidation_waits_for_every_angle_step_to_exist() {
    let s = Scenario::new();
    s.world
        .tracker
        .state
        .borrow_mut()
        .failing_writes
        .push("create step".into());
    s.world.tick();
    s.world.tick();
    assert!(s.steps(CAND).is_empty());
    s.world.tracker.state.borrow_mut().failing_writes.clear();
    s.tick("the tracker is back");
    assert_eq!(s.steps(CAND).len(), 3);
    assert!(s.world.tracker.consolidations_served().is_empty());
}

/// ASDLC-NJJX: the consolidation step is served to nobody while an angle
/// step has no valid report, and is freed at the pass that finds the last
/// one, with no human action; one angle reporting late keeps it held.
#[test]
fn a_runner_that_creates_no_blocked_step_has_its_blocks_laid_and_removed_by_hand() {
    use crate::tracker::steps::StepSpec;
    let mut s = Scenario::new();
    s.world.tracker.blocked_steps = false;
    s.cut_is_observed(CAND);
    let cons = s.step_item(StepSpec::consolidation(CAND));
    let security = s.step_item(StepSpec::angle("security", CAND)).key;
    let product = s.step_item(StepSpec::angle("product", CAND)).key;
    let blockers = |s: &Scenario| -> Vec<String> {
        let mut b: Vec<String> = s
            .world
            .tracker
            .relations(&cons.key)
            .unwrap()
            .blocked_by
            .into_iter()
            .map(|r| r.other)
            .collect();
        b.sort();
        b
    };
    let mut both = vec![security.clone(), product.clone()];
    both.sort();
    assert_eq!(blockers(&s), both, "held by both angles once created");
    // Laid right after the creation, before any other write of the pass.
    let writes = s.world.tracker.writes();
    let created = writes
        .iter()
        .position(|w| w.starts_with("create step") && w.contains("onsolidation"))
        .expect("the consolidation is created");
    assert!(
        writes[created + 1..created + 3]
            .iter()
            .all(|w| w.starts_with("relate ") && w.ends_with(&cons.key)),
        "{writes:#?}"
    );
    assert_eq!(
        s.world.tracker.consolidations_served(),
        vec![cons.key.clone()],
        "between its creation and its blocks, an older runner still serves it"
    );
    s.tick("a pass with no report changes nothing");
    assert_eq!(blockers(&s), both);

    // An invalid report is no report: the block stays.
    let item = s.step_item(StepSpec::angle("product", CAND));
    s.give_result(
        &item,
        &Scenario::report_json(CAND, "product", "").replace(r#"["the whole project"]"#, "[]"),
    );
    s.tick("invalid product report");
    assert_eq!(blockers(&s), both);

    s.give_angle_report(CAND, "security", "");
    assert_eq!(blockers(&s), vec![product.clone()], "product still late");
    s.give_angle_report(CAND, "product", "");
    assert!(blockers(&s).is_empty(), "freed with no human action");
    s.give_verdict(CAND, "go", "");
}

/// ASDLC-MHAD: a candidate with no QA angle asks no consolidation: its note
/// step comes as soon as its gate is green, and the GO waits for the note.
#[test]
fn with_no_qa_angle_the_note_step_comes_with_the_green_gate() {
    let s = Scenario::new();
    let mut s = s;
    s.world.config.release.angles.clear();
    s.world.config.release.coordinators.clear();
    s.tick("observe candidate cut");
    let steps = s.all_steps();
    assert_eq!(steps.len(), 1, "the note step alone: {steps:#?}");
    assert!(s.has_note_step(CAND));
    assert!(s.world.go_writes().is_empty(), "the GO waits for the note");
    s.approve_note(CAND);
    s.tick("tag release after note");
    s.assert_tagged("c1");
}

/// ASDLC-MHAD: a candidate whose gate is red gets no note step, nor any
/// other step.
#[test]
fn a_candidate_with_a_red_gate_gets_no_note_step() {
    let mut s = Scenario::new();
    s.world.config.release.angles.clear();
    s.world.config.release.coordinators.clear();
    s.world.gate(vec![gate_run(1, CAND, "c1", Some("failure"))]);
    s.world.tick();
    s.world.tick();
    assert!(!s.has_note_step(CAND));
    assert!(s.world.go_writes().is_empty());
}

/// A later pass under the lighter policy that frees a blocking finding asks
/// the coordinator's verdict alone; it takes the release's note step, sent
/// back since its tickets changed (ASDLC-8DRJ), and the GO tags once the
/// verdict is `go` and the note written again.
#[test]
fn a_lighter_later_pass_takes_the_release_note_step_sent_back_for_its_tickets() {
    let mut s = Scenario::new();
    s.world.config.release.later_passes = crate::config::LaterPasses::GateAndCoordinator;
    s.cut_is_observed(CAND);
    s.give_angle_report(CAND, "security", &finding("security-1", true));
    s.give_angle_report(CAND, "product", "");
    s.give_verdict(CAND, "hold", &judged("security", "security-1", Some(true)));
    let blocker = s.finding_ticket("security-1");
    s.fix_blocker_and_cut_next_candidate(&blocker);
    s.tick("observe fixed rc.2");
    let spec = crate::tracker::steps::StepSpec::consolidation(CAND2);
    let steps = s.steps(CAND2);
    assert!(
        steps.len() == 1 && steps[0].spec == spec,
        "the consolidation alone: {steps:#?}"
    );
    assert_eq!(s.note_steps().len(), 1, "the release's one note step");
    s.approve_note(CAND2);
    s.tick("the GO waits for the verdict");
    assert!(s.world.go_writes().is_empty());
    s.give_verdict(CAND2, "go", "");
    s.assert_tagged("c2");
}

/// ASDLC-MHAD (business rule): a note step the tracker refuses to create is
/// said once on the release item, never a silent hold, while the QA runs
/// all the same; the creation is retried and the release then tags.
#[test]
fn a_note_step_that_cannot_be_created_is_said_on_the_release_item() {
    let mut s = Scenario::new();
    s.world
        .tracker
        .fail_writes_starting_with("create step Write the release note of");
    let report = s.world.tick();
    assert!(!report.ok(), "the failed creation is reported");
    s.world.tick();
    assert!(!s.has_note_step(CAND));
    assert_eq!(s.steps(CAND).len(), 3, "the QA runs all the same");
    let release = s.world.release_item();
    let said = s
        .world
        .tracker
        .comments(&release.key)
        .unwrap()
        .into_iter()
        .filter(|c| c.by_bridge && c.body.contains("note-step-failed"))
        .count();
    assert_eq!(said, 1, "said once on the release item");
    s.world.tracker.clear_failing_writes();
    s.tick("the note step created at last");
    assert!(s.has_note_step(CAND));
    s.give_clean_reports(CAND);
    s.give_verdict(CAND, "go", "");
    assert!(s.world.go_writes().is_empty(), "the GO waits for the note");
    s.approve_note(CAND);
    s.tick("tag release after note");
    s.assert_tagged("c1");
}
