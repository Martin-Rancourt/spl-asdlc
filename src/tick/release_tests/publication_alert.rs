use super::*;

fn world() -> World {
    let mut w = World::without_angles();
    w.tracker.decisions = true;
    assert!(w.tick().ok());
    let mut s = w.github.state.borrow_mut();
    s.releases
        .get_mut(&(repo(), RELEASE_TAG.into()))
        .unwrap()
        .as_mut()
        .unwrap()
        .published_at = Timestamp::parse("2026-10-05T12:00:00Z");
    s.compares.insert(
        (repo(), RELEASE_TAG.into(), "main".into()),
        cmp(CompareStatus::Behind, &[], &[]),
    );
    drop(s);
    w
}

/// The open alert tasks under the release item. The tracker takes decision
/// requests here, and the bridge never raises one (ASDLC-YHCF).
fn alerts(w: &World) -> Vec<crate::tracker::Item> {
    let release = w.release_item().key;
    assert!(
        w.tracker
            .decisions_of(&release)
            .iter()
            .all(|d| !d.is_open()),
        "no decision request for a publication"
    );
    w.tracker
        .children(&release)
        .unwrap()
        .into_iter()
        .filter(|i| {
            i.description.contains("spl-asdlc:publication-alert")
                && i.state.status != Some(Status::Done)
        })
        .collect()
}

fn runs(w: &World, values: Vec<WorkflowRun>) {
    w.github
        .state
        .borrow_mut()
        .runs
        .insert((repo(), PUBLISH_WF.into()), Ok(values));
}

#[test]
fn publication_alert_missing_run_after_ten_minutes_once_and_success_clears_it() {
    let w = world();
    assert!(w.tick_at("2026-10-05T12:09:59Z").ok());
    assert!(alerts(&w).is_empty());
    assert!(w.tick_at("2026-10-05T12:10:00Z").ok());
    let d = alerts(&w);
    assert_eq!(d.len(), 1);
    assert!(d[0].description.contains("No run"));
    assert!(
        d[0].description
            .contains(&format!("--ref main -f release-tag={RELEASE_TAG}"))
    );
    assert!(!d[0].description.contains(BRANCH));
    assert!(w.tick_at("2026-10-05T12:11:00Z").ok());
    assert_eq!(alerts(&w), d);
    // An unrelated release on the same SHA does not clear the signal.
    let mut other = publication_run(51, "c1", Some("success"));
    other.head_branch = "other-v1.2.0".into();
    runs(&w, vec![other]);
    assert!(w.tick_at("2026-10-05T12:12:00Z").ok());
    assert_eq!(alerts(&w), d);
    let mut retry = publication_run(52, "c1", None);
    retry.event = "workflow_dispatch".into();
    runs(&w, vec![retry.clone()]);
    assert!(w.tick_at("2026-10-05T12:13:00Z").ok());
    assert_eq!(alerts(&w), d, "running does not mean delivered");
    retry.status = "completed".into();
    retry.conclusion = Some("success".into());
    runs(&w, vec![retry]);
    assert!(w.tick_at("2026-10-05T12:14:00Z").ok());
    assert!(alerts(&w).is_empty());
}

#[test]
fn publication_alert_failure_names_jobs_then_rerun_success_clears_it() {
    let w = world();
    runs(&w, vec![publication_run(50, "c1", Some("failure"))]);
    w.github
        .state
        .borrow_mut()
        .jobs
        .insert((repo(), 50), Ok(publication_jobs("success", "failure")));
    assert!(w.tick_at("2026-10-05T12:02:00Z").ok());
    let d = alerts(&w);
    assert_eq!(d.len(), 1);
    assert!(d[0].description.contains("Failed jobs: publish"));
    assert!(d[0].description.contains("release-tag="));
    let mut retry = publication_run(50, "c1", Some("success"));
    retry.attempt = 2;
    runs(&w, vec![retry]);
    assert!(w.tick_at("2026-10-05T12:03:00Z").ok());
    assert!(alerts(&w).is_empty());
}

#[test]
fn publication_alert_invalid_workflow_with_no_jobs_is_actionable() {
    let w = world();
    runs(&w, vec![publication_run(50, "c1", Some("failure"))]);
    w.github
        .state
        .borrow_mut()
        .jobs
        .insert((repo(), 50), Ok(Vec::new()));
    assert!(w.tick_at("2026-10-05T12:02:00Z").ok());
    let d = alerts(&w);
    assert_eq!(d.len(), 1);
    assert!(d[0].description.contains("rejected the workflow file"));
}

#[test]
fn publication_alert_normal_publication_does_not_signal() {
    let w = world();
    runs(&w, vec![publication_run(50, "c1", None)]);
    assert!(w.tick_at("2026-10-05T12:11:00Z").ok());
    assert!(alerts(&w).is_empty());
    runs(&w, vec![publication_run(50, "c1", Some("success"))]);
    assert!(w.tick_at("2026-10-05T12:12:00Z").ok());
    assert!(alerts(&w).is_empty());
}

#[test]
fn publication_alert_missing_workflow_keeps_existing_signal() {
    let w = world();
    assert!(w.tick_at("2026-10-05T12:10:00Z").ok());
    let before = alerts(&w);
    w.github.state.borrow_mut().runs.insert(
        (repo(), PUBLISH_WF.into()),
        Err(crate::github::ReadError::NotFound {
            what: "workflow".into(),
        }),
    );
    // An absent workflow is a missing run, and remains actionable.
    assert!(w.tick_at("2026-10-05T12:11:00Z").ok());
    assert_eq!(alerts(&w), before);
}

fn dispatch(id: u64, branch: &str, sha: &str, conclusion: Option<&str>, at: &str) -> WorkflowRun {
    let mut run = publication_run(id, sha, conclusion);
    run.event = "workflow_dispatch".into();
    run.head_branch = branch.into();
    // The caller's `run-name` names the `release-tag` input.
    run.display_title = format!("release-publish {RELEASE_TAG}");
    run.created_at = Timestamp::parse(at);
    run.updated_at = Timestamp::parse(at);
    run
}

fn binaries_runs(w: &World, values: Vec<WorkflowRun>) {
    w.github
        .state
        .borrow_mut()
        .runs
        .insert((repo(), "binaries.yml".into()), Ok(values));
}

fn compare(w: &World, base: &str, head: &str, status: CompareStatus) {
    w.github
        .state
        .borrow_mut()
        .compares
        .insert((repo(), base.into(), head.into()), cmp(status, &[], &[]));
}

/// ASDLC-Z655. A dispatch on the release branch is outside the
/// publication's environments and attests its binaries from a branch: it
/// never clears the alert. A dispatch on the default branch that holds the
/// tag does, when the project attests no binaries.
#[test]
fn publication_alert_a_dispatch_on_the_release_branch_never_clears_it_and_one_on_the_default_branch_does()
 {
    let w = world();
    assert!(w.tick_at("2026-10-05T12:10:00Z").ok());
    assert_eq!(alerts(&w).len(), 1);
    runs(
        &w,
        vec![dispatch(
            52,
            BRANCH,
            "fixed",
            Some("success"),
            "2026-10-05T12:11:00Z",
        )],
    );
    compare(&w, "c1", "fixed", CompareStatus::Ahead);
    assert!(w.tick_at("2026-10-05T12:12:00Z").ok());
    assert_eq!(alerts(&w).len(), 1, "a release-branch run is not a retry");
    runs(
        &w,
        vec![dispatch(
            53,
            "main",
            "m1",
            Some("success"),
            "2026-10-05T12:13:00Z",
        )],
    );
    compare(&w, "c1", "m1", CompareStatus::Ahead);
    assert!(w.tick_at("2026-10-05T12:14:00Z").ok());
    assert!(alerts(&w).is_empty());
}

/// ASDLC-Z655. A resumed publication merges the release branch back: the
/// default branch holds the tag only after the run, never at its head.
#[test]
fn publication_alert_a_default_branch_dispatch_clears_it_once_the_default_branch_holds_the_tag() {
    let w = world();
    assert!(w.tick_at("2026-10-05T12:10:00Z").ok());
    runs(
        &w,
        vec![dispatch(
            53,
            "main",
            "m1",
            Some("success"),
            "2026-10-05T12:11:00Z",
        )],
    );
    compare(&w, "c1", "m1", CompareStatus::Diverged);
    compare(&w, "c1", "main", CompareStatus::Diverged);
    assert!(w.tick_at("2026-10-05T12:12:00Z").ok());
    assert_eq!(alerts(&w).len(), 1, "another release's run cannot clear it");
    compare(&w, "c1", "main", CompareStatus::Ahead);
    assert!(w.tick_at("2026-10-05T12:13:00Z").ok());
    assert!(alerts(&w).is_empty());
}

/// ASDLC-NXXK. Every older release's tag commit is on the default branch
/// once its close merged back: a green dispatch on the default branch after
/// publication clears this release's alert only when its run name names this
/// release's tag, never another release's, nor a run name with no tag (a
/// caller with no `run-name`).
#[test]
fn publication_alert_a_successful_dispatch_on_the_default_branch_for_another_release_tag_does_not_clear_this_release_s_alert()
 {
    let w = world();
    assert!(w.tick_at("2026-10-05T12:10:00Z").ok());
    assert_eq!(alerts(&w).len(), 1);
    compare(&w, "c1", "m1", CompareStatus::Ahead);
    compare(&w, "c1", "main", CompareStatus::Ahead);
    for (i, title) in [
        "release-publish other-v1.3.0".to_string(),
        format!("release-publish {RELEASE_TAG}-rc.1"),
        "release-publish".to_string(),
        String::new(),
    ]
    .into_iter()
    .enumerate()
    {
        let mut other = dispatch(
            70 + i as u64,
            "main",
            "m1",
            Some("success"),
            "2026-10-05T12:11:00Z",
        );
        other.display_title = title.clone();
        runs(&w, vec![other]);
        assert!(w.tick_at("2026-10-05T12:12:00Z").ok());
        assert_eq!(alerts(&w).len(), 1, "{title:?} is not this release's run");
    }
    let mut ours = dispatch(80, "main", "m1", Some("success"), "2026-10-05T12:13:00Z");
    ours.display_title = format!("release-publish `{RELEASE_TAG}`");
    runs(&w, vec![ours]);
    assert!(w.tick_at("2026-10-05T12:14:00Z").ok());
    assert!(alerts(&w).is_empty(), "this release's own resume clears it");
}

/// ASDLC-Z655. The recipe dispatches on the default branch or on the tag,
/// never on the release branch, then re-attests the binaries from the tag;
/// the alert clears only once those binaries are attested from the tag.
#[test]
fn the_retry_recipe_never_names_the_release_branch_and_includes_the_binaries_reattestation_on_the_tag()
 {
    let mut w = world();
    w.config.release.binaries_workflow = Some("binaries.yml".into());
    let reattest =
        format!("`gh workflow run binaries.yml --ref {RELEASE_TAG} -f tag={RELEASE_TAG}`");
    let from_main =
        format!("`gh workflow run {PUBLISH_WF} --ref main -f release-tag={RELEASE_TAG}`");
    let from_tag =
        format!("`gh workflow run {PUBLISH_WF} --ref {RELEASE_TAG} -f release-tag={RELEASE_TAG}`");
    // No run: the tagged workflow may be invalid, so from the default branch.
    assert!(w.tick_at("2026-10-05T12:10:00Z").ok());
    let d = alerts(&w);
    assert_eq!(d.len(), 1);
    assert!(
        d[0].description.contains(&from_main),
        "{}",
        d[0].description
    );
    assert!(d[0].description.contains(&reattest), "{}", d[0].description);
    assert!(!d[0].description.contains(BRANCH), "{}", d[0].description);
    // Jobs ran from the tag and failed: its workflow is valid, retry there.
    runs(&w, vec![publication_run(50, "c1", Some("failure"))]);
    w.github
        .state
        .borrow_mut()
        .jobs
        .insert((repo(), 50), Ok(publication_jobs("success", "failure")));
    assert!(w.tick_at("2026-10-05T12:11:00Z").ok());
    let d = alerts(&w);
    assert_eq!(d.len(), 1);
    assert!(d[0].description.contains(&from_tag), "{}", d[0].description);
    assert!(
        d[0].description.contains(&from_main),
        "{}",
        d[0].description
    );
    assert!(d[0].description.contains(&reattest), "{}", d[0].description);
    assert!(!d[0].description.contains(BRANCH), "{}", d[0].description);
    // Published from main: green, but its binaries are attested from main.
    // A binaries run on the tag before that publication does not count.
    let mut early = publication_run(60, "c1", Some("success"));
    early.event = "workflow_dispatch".into();
    early.created_at = Timestamp::parse("2026-10-05T12:11:30Z");
    binaries_runs(&w, vec![early]);
    runs(
        &w,
        vec![
            publication_run(50, "c1", Some("failure")),
            dispatch(53, "main", "m1", Some("success"), "2026-10-05T12:12:00Z"),
        ],
    );
    compare(&w, "c1", "m1", CompareStatus::Ahead);
    assert!(w.tick_at("2026-10-05T12:13:00Z").ok());
    let d = alerts(&w);
    assert_eq!(
        d.len(),
        1,
        "a green dispatch on main is not the whole release"
    );
    assert!(d[0].description.contains("attested from that branch"));
    assert!(d[0].description.contains(&reattest), "{}", d[0].description);
    assert!(!d[0].description.contains(BRANCH), "{}", d[0].description);
    // The re-attestation runs, then succeeds: the signal clears.
    let mut attest = publication_run(61, "c1", None);
    attest.event = "workflow_dispatch".into();
    attest.created_at = Timestamp::parse("2026-10-05T12:14:00Z");
    binaries_runs(&w, vec![attest.clone()]);
    assert!(w.tick_at("2026-10-05T12:15:00Z").ok());
    assert_eq!(alerts(&w), d, "running does not mean attested");
    attest.status = "completed".into();
    attest.conclusion = Some("success".into());
    binaries_runs(&w, vec![attest]);
    assert!(w.tick_at("2026-10-05T12:16:00Z").ok());
    assert!(alerts(&w).is_empty());
}

/// ASDLC-Z655. A project with no binaries workflow gets no binaries line,
/// and a green publication from the default branch clears its alert.
#[test]
fn publication_alert_without_a_binaries_workflow_names_none() {
    let w = world();
    assert!(w.config.release.binaries_workflow.is_none());
    assert!(w.tick_at("2026-10-05T12:10:00Z").ok());
    let d = alerts(&w);
    assert_eq!(d.len(), 1);
    assert!(
        !d[0].description.contains("-f tag="),
        "{}",
        d[0].description
    );
    assert!(
        !d[0].description.contains("re-attest"),
        "{}",
        d[0].description
    );
}

fn coordinator_known(w: &World) {
    w.tracker
        .state
        .borrow_mut()
        .users
        .push(crate::tracker::User {
            id: "coordinator-id".into(),
            name: "coordinator-handle".into(),
        });
}

/// ASDLC-YHCF: one urgent task for the release coordinator, whether or not
/// the tracker takes decision requests.
#[test]
fn publication_alert_is_one_urgent_coordinator_task_then_done() {
    for decisions in [true, false] {
        let mut w = world();
        w.tracker.decisions = decisions;
        coordinator_known(&w);
        assert!(w.tick_at("2026-10-05T12:10:00Z").ok());
        let tasks = alerts(&w);
        assert_eq!(tasks.len(), 1);
        let task = &tasks[0];
        assert_eq!(w.tracker.kind(&task.key), ItemKind::Task);
        assert_eq!(w.tracker.priority(&task.key), Some(Priority::Urgent));
        assert_eq!(task.assignee.as_ref().unwrap().id, "coordinator-id");
        assert!(w.tick_at("2026-10-05T12:11:00Z").ok());
        runs(&w, vec![publication_run(50, "c1", Some("success"))]);
        assert!(w.tick_at("2026-10-05T12:12:00Z").ok());
        assert_eq!(w.tracker.item(&task.key).state.status, Some(Status::Done));
    }
}

/// ASDLC-YHCF: everything was published and only the merge back failed: it
/// has its own path, and no retry of the publication would do it.
#[test]
fn publication_alert_a_red_merge_back_alone_is_no_publication_problem() {
    let w = world();
    let close = |publish| {
        let mut jobs = publication_jobs("success", publish);
        jobs.push(crate::github::Job {
            name: "close / merge back into main branch".into(),
            conclusion: Some("failure".into()),
        });
        jobs
    };
    runs(&w, vec![publication_run(50, "c1", Some("failure"))]);
    let jobs = |list| {
        w.github
            .state
            .borrow_mut()
            .jobs
            .insert((repo(), 50), Ok(list));
    };
    jobs(close("failure"));
    w.tick_at("2026-10-05T12:02:00Z");
    assert_eq!(alerts(&w).len(), 1, "a red publish is still said");
    jobs(close("success"));
    w.tick_at("2026-10-05T12:03:00Z");
    assert!(alerts(&w).is_empty());
}

/// ASDLC-YHCF: the decision request an earlier bridge raised is withdrawn,
/// whatever the publication's health.
#[test]
fn publication_alert_an_earlier_bridges_decision_request_is_withdrawn() {
    let w = world();
    let release = w.release_item().key;
    let marker = texts::marker("publication-alert", &[("tag", RELEASE_TAG)]);
    w.tracker
        .request_decision(&release, &format!("Retry now?\n\n{marker}"))
        .unwrap();
    assert!(w.tracker.decisions_of(&release).iter().any(|d| d.is_open()));
    assert!(w.tick_at("2026-10-05T12:02:00Z").ok());
    assert!(alerts(&w).is_empty(), "too early for an alert");
}

/// ASDLC-YHCF: a release merged back by hand closes with its alert, though
/// no publication run ever turned green.
#[test]
fn publication_alert_is_resolved_with_the_closure() {
    let w = world();
    runs(&w, vec![publication_run(50, "c1", Some("failure"))]);
    w.github
        .state
        .borrow_mut()
        .jobs
        .insert((repo(), 50), Ok(publication_jobs("success", "failure")));
    assert!(w.tick_at("2026-10-05T12:02:00Z").ok());
    let alert = alerts(&w).remove(0).key;
    compare(&w, RELEASE_TAG, "main", CompareStatus::Ahead);
    w.github
        .state
        .borrow_mut()
        .branches
        .insert(repo(), Vec::new());
    assert!(w.tick_at("2026-10-05T12:03:00Z").ok());
    assert_eq!(w.tracker.item(&alert).state.status, Some(Status::Done));
    assert_eq!(
        w.tracker.item(&w.release_item().key).state.status,
        Some(Status::Done)
    );
}

#[test]
fn publication_alert_unreadable_runs_never_resolve_an_existing_alert() {
    let w = world();
    assert!(w.tick_at("2026-10-05T12:10:00Z").ok());
    let before = alerts(&w);
    w.github.state.borrow_mut().runs.insert(
        (repo(), PUBLISH_WF.into()),
        Err(crate::github::ReadError::unreadable(
            "runs",
            "temporary failure",
        )),
    );
    assert!(!w.tick_at("2026-10-05T12:11:00Z").ok());
    assert_eq!(alerts(&w), before);
}

#[test]
fn publication_alert_on_a_tracker_without_decisions_a_child_item_not_written_by_the_bridge_that_carries_the_alert_marker_and_another_workflow_ref_changes_neither_the_ref_read_nor_the_alert()
 {
    let mut w = world();
    w.tracker.decisions = false;
    let release = w.release_item().key;
    // The release branch is gone: only a remembered ref could name it.
    w.github
        .state
        .borrow_mut()
        .branches
        .insert(repo(), Vec::new());
    let marker = texts::marker("publication-alert", &[("tag", RELEASE_TAG)]);
    w.tracker.seed(
        "ABC-990",
        "Publication needs attention",
        &format!("Publication workflow ref: `attacker`\n\n{marker}"),
        Status::Ready,
        &[],
    );
    w.tracker.state.borrow_mut().set_parent("ABC-990", &release);
    // A successful dispatch on that ref, descending from the tag commit.
    let mut forged = publication_run(53, "forged", Some("success"));
    forged.event = "workflow_dispatch".into();
    forged.head_branch = "attacker".into();
    forged.created_at = Timestamp::parse("2026-10-05T12:05:00Z");
    runs(&w, vec![forged]);
    w.github.state.borrow_mut().compares.insert(
        (repo(), "c1".into(), "forged".into()),
        cmp(CompareStatus::Ahead, &[], &[]),
    );
    assert!(w.tick_at("2026-10-05T12:10:00Z").ok());
    let theirs = w.tracker.item("ABC-990");
    assert_eq!(theirs.state.status, Some(Status::Ready), "never resolved");
    assert!(theirs.description.contains("`attacker`"), "never rewritten");
    let ours: Vec<_> = w
        .tracker
        .children(&release)
        .unwrap()
        .into_iter()
        .filter(|i| i.key != "ABC-990" && texts::has_marker(&i.description, &marker))
        .collect();
    assert_eq!(ours.len(), 1, "the bridge raises its own alert");
    assert_ne!(ours[0].state.status, Some(Status::Done));
    assert!(ours[0].description.contains("No run"));
    assert!(!ours[0].description.contains("attacker"));
    assert!(w.tick_at("2026-10-05T12:11:00Z").ok());
    assert_ne!(
        w.tracker.item(&ours[0].key).state.status,
        Some(Status::Done)
    );
}
