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

fn alerts(w: &World) -> Vec<crate::tracker::Decision> {
    w.tracker
        .decisions_of(&w.release_item().key)
        .into_iter()
        .filter(|d| d.question.contains("spl-asdlc:publication-alert") && d.is_open())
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
    assert!(d[0].question.contains("No run"));
    assert!(
        d[0].question
            .contains(&format!("--ref {BRANCH} -f release-tag={RELEASE_TAG}"))
    );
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
    assert!(d[0].question.contains("Failed jobs: publish"));
    assert!(d[0].question.contains("release-tag="));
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
    assert!(d[0].question.contains("rejected the workflow file"));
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

#[test]
fn publication_alert_branch_dispatch_success_clears_even_after_branch_deleted() {
    let w = world();
    assert!(w.tick_at("2026-10-05T12:10:00Z").ok());
    assert_eq!(alerts(&w).len(), 1);
    let mut retry = publication_run(52, "fixed", Some("success"));
    retry.event = "workflow_dispatch".into();
    retry.head_branch = BRANCH.into();
    retry.created_at = Timestamp::parse("2026-10-05T12:11:00Z");
    runs(&w, vec![retry]);
    {
        let mut s = w.github.state.borrow_mut();
        s.compares.insert(
            (repo(), "c1".into(), "fixed".into()),
            cmp(CompareStatus::Ahead, &[], &[]),
        );
        s.branches.insert(repo(), Vec::new());
    }
    // Main is not yet seen merged: only the successful workflow proves
    // that the signal can clear, not a guess based on closure.
    assert!(w.tick_at("2026-10-05T12:12:00Z").ok());
    assert!(alerts(&w).is_empty());
}

#[test]
fn publication_alert_without_decisions_is_one_urgent_coordinator_task_then_done() {
    let mut w = world();
    w.tracker.decisions = false;
    w.tracker
        .state
        .borrow_mut()
        .users
        .push(crate::tracker::User {
            id: "coordinator-id".into(),
            name: "coordinator-handle".into(),
        });
    assert!(w.tick_at("2026-10-05T12:10:00Z").ok());
    let tasks: Vec<_> = w
        .tracker
        .children(&w.release_item().key)
        .unwrap()
        .into_iter()
        .filter(|i| i.description.contains("spl-asdlc:publication-alert"))
        .collect();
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

#[test]
fn publication_alert_unreadable_runs_never_withdraw_existing_decision() {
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
