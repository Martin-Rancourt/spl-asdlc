//! Publication health, before closure: a missing or failed run must reach
//! the owner, and a successful retry must clear the bridge's signal.
use serde_json::json;

use crate::action_log::ActionLog;
use crate::github::Release;
use crate::method::texts;
use crate::method::vocabulary::Status;
use crate::tracker::{Item, ItemKind, NewItem, Priority};

use super::identity;
use super::merge::for_tracker;
use super::release::release_tag_commit;
use super::{Report, Tick};

const KIND: &str = "publication-alert";

/// `Some` is an actionable failure; `None` is pending, or healthy. The
/// boolean distinguishes a confirmed success, the only fact clearing an
/// existing alert. Read failures propagate, never clear a signal.
fn health(
    t: &Tick,
    release: &Release,
    branch: Option<&str>,
) -> Result<(Option<String>, bool), String> {
    let workflow = &t.config.release.publish_workflow;
    let Some(sha) = release_tag_commit(t, &release.tag)? else {
        return Ok((None, false));
    };
    let runs = match t.github.workflow_runs(&t.repo, workflow, None, None, None) {
        Ok(runs) => runs,
        Err(e) if e.is_not_found() => Vec::new(),
        Err(e) => return Err(e.to_string()),
    };
    // Only this tag's publication or a dispatch on its commit. In
    // particular, another release or a dispatch on main cannot clear it.
    let mut relevant = Vec::new();
    for run in &runs {
        let tag_run = run.head_sha == sha
            && run.head_branch == release.tag
            && matches!(run.event.as_str(), "release" | "workflow_dispatch");
        let dispatched = run.event == "workflow_dispatch"
            && branch == Some(run.head_branch.as_str())
            && run
                .created_at
                .zip(release.published_at)
                .is_some_and(|(r, p)| r >= p);
        let holds_tag = if dispatched {
            matches!(
                t.github
                    .compare_status(&t.repo, &sha, &run.head_sha)
                    .map_err(|e| e.to_string())?,
                crate::github::CompareStatus::Ahead | crate::github::CompareStatus::Identical
            )
        } else {
            false
        };
        if tag_run || holds_tag {
            relevant.push(run);
        }
    }
    let run = relevant
        .into_iter()
        .max_by_key(|r| (r.updated_at.or(r.created_at), r.id));
    let Some(run) = run else {
        let overdue = release
            .published_at
            .is_some_and(|at| (t.now.0 - at.0).whole_seconds() >= 600);
        return Ok((overdue.then(|| format!("No run of `{workflow}` started for `{}` within 10 minutes of publication. The workflow may have been rejected by GitHub; inspect its Actions page.", release.tag)), false));
    };
    if run.status != "completed" {
        return Ok((None, false));
    }
    if run.conclusion.as_deref() == Some("success") {
        return Ok((None, true));
    }
    let jobs = t
        .github
        .run_jobs(&t.repo, run.id)
        .map_err(|e| e.to_string())?;
    let failed: Vec<_> = jobs
        .iter()
        .filter(|j| {
            j.conclusion
                .as_deref()
                .is_some_and(|c| !matches!(c, "success" | "skipped" | "neutral"))
        })
        .map(|j| j.name.as_str())
        .collect();
    let detail = if failed.is_empty() {
        "No failed job was reported: GitHub may have rejected the workflow file before starting jobs.".to_string()
    } else {
        format!("Failed jobs: {}.", failed.join(", "))
    };
    Ok((
        Some(format!(
            "Publication of `{}` concluded `{}` ({}). {detail}",
            release.tag,
            run.conclusion.as_deref().unwrap_or("unknown"),
            run.url
        )),
        false,
    ))
}

pub fn check(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    item: &Item,
    release: &Release,
    branch: Option<&str>,
) {
    if let Err(e) = reconcile(t, log, report, item, release, branch) {
        t.unreadable(report, &item.key, format!("publication health: {e}"));
    }
}

fn reconcile(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    item: &Item,
    release: &Release,
    branch: Option<&str>,
) -> Result<(), String> {
    let marker = texts::marker(KIND, &[("tag", &release.tag)]);
    let decides = t.tracker.holds_decisions();
    let decisions = if decides {
        t.tracker.decisions(&item.key).map_err(|e| e.to_string())?
    } else {
        Vec::new()
    };
    let children = if decides {
        Vec::new()
    } else {
        t.tracker.children(&item.key).map_err(|e| e.to_string())?
    };
    let ours: Vec<_> = decisions
        .iter()
        .filter(|d| d.by_bridge && texts::has_marker(&d.question, &marker))
        .collect();
    // Only the alerts the bridge created: their identity comment, which
    // only the bridge writes, carries the marker. A child item anyone else
    // wrote with the marker is neither read nor written (ASDLC-52RQ).
    let mut tasks = Vec::new();
    for i in &children {
        if texts::has_marker(&i.description, &marker) && identity::said(t, &i.key, &marker)? {
            tasks.push(i);
        }
    }
    // A successful dispatch can delete its release branch before the
    // next tick; remember the workflow ref on the signal itself.
    let remembered = ours
        .iter()
        .map(|d| d.question.as_str())
        .chain(tasks.iter().map(|i| i.description.as_str()))
        .find_map(|body| {
            body.lines().find_map(|line| {
                line.strip_prefix("Publication workflow ref: `")
                    .and_then(|s| s.strip_suffix('`'))
            })
        });
    let branch = branch.or(remembered);
    let (problem, success) = health(t, release, branch)?;
    let workflow_ref = branch.unwrap_or(&release.tag);
    let body = problem.as_ref().map(|why| for_tracker(t, &format!(
        "{why}\n\nRecommended action: fix the workflow if necessary, then retry publication with `gh workflow run {} --ref {} -f release-tag={}` (use the corrected release branch when the tagged workflow was invalid). Choose whether to retry now or investigate first. A successful retry withdraws this signal automatically.\n\nPublication workflow ref: `{workflow_ref}`\n\n{marker}",
        t.config.release.publish_workflow, workflow_ref, release.tag
    )));
    if decides {
        for d in ours
            .iter()
            .filter(|d| d.is_open() && (success || body.as_ref().is_some_and(|b| *b != d.question)))
        {
            t.act(
                log,
                report,
                &item.key,
                "withdraw publication alert",
                json!({"request": d.id}),
                || {
                    t.tracker
                        .withdraw_decision(&item.key, &d.id)
                        .map_err(|e| e.to_string())
                },
            )
            .ok_or("could not withdraw publication alert")?;
        }
        if let Some(body) = body {
            // An answered request is still a delivered signal. Re-raise
            // only when the facts changed or a withdrawn incident recurs.
            if !ours.iter().any(|d| !d.withdrawn && d.question == body) {
                t.act(
                    log,
                    report,
                    &item.key,
                    "request publication decision",
                    json!({"tag": release.tag}),
                    || {
                        t.tracker
                            .request_decision(&item.key, &body)
                            .map_err(|e| e.to_string())
                    },
                )
                .ok_or("could not request publication decision")?;
            }
        }
    } else {
        for alert in &tasks {
            if success && alert.state.status != Some(Status::Done) {
                t.act(
                    log,
                    report,
                    &alert.key,
                    "resolve publication alert",
                    json!({"tag": release.tag}),
                    || {
                        t.tracker
                            .set_status(&alert.key, Status::Done, None)
                            .map_err(|e| e.to_string())
                    },
                )
                .ok_or("could not resolve publication alert")?;
            }
        }
        if let Some(body) = body {
            if let Some(alert) = tasks.iter().find(|i| i.state.status != Some(Status::Done)) {
                if alert.description != body {
                    t.act(
                        log,
                        report,
                        &alert.key,
                        "update publication alert",
                        json!({}),
                        || {
                            t.tracker
                                .update_description(&alert.key, &body)
                                .map_err(|e| e.to_string())
                        },
                    )
                    .ok_or("could not update publication alert")?;
                }
            } else {
                let reference = t
                    .config
                    .release
                    .coordinator_assignee
                    .as_deref()
                    .unwrap_or(&t.config.owner.tracker_user);
                let assignee = t.tracker.user(reference).ok();
                identity::create(
                    t,
                    log,
                    report,
                    &item.key,
                    "create publication alert",
                    json!({"tag": release.tag}),
                    &NewItem {
                        title: format!("Publication needs attention: {}", release.tag),
                        description: body,
                        labels: Vec::new(),
                        status: Status::Ready,
                        priority: Some(Priority::Urgent),
                        assignee,
                        parent: Some(item.key.clone()),
                        kind: ItemKind::Task,
                    },
                )
                .ok_or("could not create publication alert")?;
            }
        }
    }
    Ok(())
}
