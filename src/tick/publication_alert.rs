//! Publication health, before closure: a missing or failed run must reach
//! whoever leads the release, as one urgent task and never as a decision
//! request (ASDLC-YHCF), and a successful retry must clear it.
use serde_json::json;

use crate::action_log::ActionLog;
use crate::github::{Job, Release, WorkflowRun};
use crate::method::release::publication::{merge_back_failed, stage_job};
use crate::method::texts;
use crate::method::vocabulary::Status;
use crate::tracker::{Item, ItemKind, NewItem, Priority};

use super::identity;
use super::merge::for_tracker;
use super::release::{lead, release_tag_commit};
use super::{Report, Tick};

const KIND: &str = "publication-alert";

/// What the alert recommends: the ref a retry of the publication is
/// dispatched on, or only the re-attestation of the binaries. Never the
/// release branch: a publication's environments admit the default branch
/// and the release tags, and binaries built on a branch are attested from
/// that branch, which the updaters refuse (ASDLC-Z655).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Recipe {
    /// The workflow at the tag ran its jobs: retry it there.
    FromTag,
    /// The workflow at the tag could not run (or never started): fix it on
    /// the default branch and dispatch from there.
    FromDefault,
    /// Published from the default branch: the binaries still need a run of
    /// `release.binaries_workflow` on the tag.
    Reattest,
}

enum Health {
    /// Running, or not overdue yet: nothing to say, nothing to clear.
    Pending,
    /// Published from the tag, or from the default branch with the binaries
    /// attested from the tag since: the only fact clearing an alert. A run
    /// whose merge back alone failed delivered too: the merge back has its
    /// own path (`super::merge_back`), and no retry of the publication
    /// would do it.
    Delivered,
    Problem(String, Recipe),
}

/// Read failures propagate, never clear a signal.
fn health(t: &Tick, release: &Release, default: &str) -> Result<Health, String> {
    let workflow = &t.config.release.publish_workflow;
    let Some(sha) = release_tag_commit(t, &release.tag)? else {
        return Ok(Health::Pending);
    };
    let runs = match t.github.workflow_runs(&t.repo, workflow, None, None, None) {
        Ok(runs) => runs,
        Err(e) if e.is_not_found() => Vec::new(),
        Err(e) => return Err(e.to_string()),
    };
    let contains = |head: &str| -> Result<bool, String> {
        Ok(matches!(
            t.github
                .compare_status(&t.repo, &sha, head)
                .map_err(|e| e.to_string())?,
            crate::github::CompareStatus::Ahead | crate::github::CompareStatus::Identical
        ))
    };
    // Only this tag's publication, or a dispatch on the default branch after
    // publication that names this tag in its run name and holds the tag's
    // commit, at its head or, once it succeeded, on the default branch now (a
    // resumed publication merges the release branch back). Every older
    // release's commit is on the default branch once its close merged back:
    // only the run name, the caller's `run-name` built from its `release-tag`
    // input, ties a dispatch to a release, so another release's run cannot
    // clear it (ASDLC-NXXK).
    let mut default_holds_tag = None;
    let mut relevant = Vec::new();
    for run in &runs {
        let tag_run = run.head_sha == sha
            && run.head_branch == release.tag
            && matches!(run.event.as_str(), "release" | "workflow_dispatch");
        let dispatched = run.event == "workflow_dispatch"
            && run.head_branch == default
            && names_tag(&run.display_title, &release.tag)
            && run
                .created_at
                .zip(release.published_at)
                .is_some_and(|(r, p)| r >= p);
        let holds_tag = dispatched
            && (contains(&run.head_sha)?
                || (run.conclusion.as_deref() == Some("success")
                    && match default_holds_tag {
                        Some(held) => held,
                        None => *default_holds_tag.insert(contains(default)?),
                    }));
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
        return Ok(if overdue {
            Health::Problem(
                format!(
                    "No run of `{workflow}` started for `{}` within 10 minutes of publication. The workflow may have been rejected by GitHub; inspect its Actions page.",
                    release.tag
                ),
                Recipe::FromDefault,
            )
        } else {
            Health::Pending
        });
    };
    if run.status != "completed" {
        return Ok(Health::Pending);
    }
    let on_tag = run.head_branch == release.tag;
    let delivered = || match (&t.config.release.binaries_workflow, on_tag) {
        (Some(binaries), false) => attested(t, release, &sha, binaries, run),
        _ => Ok(Health::Delivered),
    };
    if run.conclusion.as_deref() == Some("success") {
        return delivered();
    }
    let jobs = t
        .github
        .run_jobs(&t.repo, run.id)
        .map_err(|e| e.to_string())?;
    if merge_back_alone_failed(run, &jobs) {
        return delivered();
    }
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
    // Jobs ran from the tag: its workflow is valid and can be retried there.
    let recipe = if on_tag && !failed.is_empty() {
        Recipe::FromTag
    } else {
        Recipe::FromDefault
    };
    Ok(Health::Problem(
        format!(
            "Publication of `{}` concluded `{}` ({}). {detail}",
            release.tag,
            run.conclusion.as_deref().unwrap_or("unknown"),
            run.url
        ),
        recipe,
    ))
}

/// Whether a run name names `tag` as a whole word: `release-publish v1.2.0`
/// names `v1.2.0`, never `v1.2.0-rc.1` nor `v1.2`. Quotes, backticks,
/// brackets and separators around a word are not part of it.
fn names_tag(title: &str, tag: &str) -> bool {
    !tag.is_empty()
        && title
            .split(|c: char| {
                c.is_whitespace()
                    || matches!(c, ',' | ';' | '(' | ')' | '[' | ']' | '`' | '\'' | '"')
            })
            .any(|word| word.trim_end_matches([':', '.']) == tag)
}

/// Whether the run published everything and only its merge back concluded
/// red: every other red job is the closing guard, which says the same.
fn merge_back_alone_failed(run: &WorkflowRun, jobs: &[Job]) -> bool {
    merge_back_failed(run, jobs).is_some_and(|close| {
        jobs.iter().all(|j| {
            j.name == close
                || stage_job(&j.name) == Some("closing-guard")
                || matches!(
                    j.conclusion.as_deref(),
                    Some("success" | "skipped" | "neutral")
                )
        })
    })
}

/// A publication that succeeded from the default branch attested its
/// binaries from that branch: it is delivered only once `binaries` ran
/// successfully on the tag's commit, from the tag, after it. The bridge
/// cannot read attestations; a successful run of the binaries workflow at
/// the tag, which attests from `refs/tags/<tag>`, is the fact it observes.
fn attested(
    t: &Tick,
    release: &Release,
    sha: &str,
    binaries: &str,
    published: &WorkflowRun,
) -> Result<Health, String> {
    let runs = match t.github.workflow_runs(&t.repo, binaries, None, None, None) {
        Ok(runs) => runs,
        Err(e) if e.is_not_found() => Vec::new(),
        Err(e) => return Err(e.to_string()),
    };
    let run = runs
        .iter()
        .filter(|r| {
            r.head_sha == sha
                && r.head_branch == release.tag
                && r.created_at
                    .zip(published.created_at)
                    .is_some_and(|(r, p)| r >= p)
        })
        .max_by_key(|r| (r.updated_at.or(r.created_at), r.id));
    let published_from = format!(
        "Publication of `{}` succeeded from `{}` ({}), so its binaries were attested from that branch, not from the tag.",
        release.tag, published.head_branch, published.url
    );
    Ok(match run {
        None => Health::Problem(
            format!("{published_from} No run of `{binaries}` on the tag followed."),
            Recipe::Reattest,
        ),
        Some(r) if r.status != "completed" => Health::Pending,
        Some(r) if r.conclusion.as_deref() == Some("success") => Health::Delivered,
        Some(r) => Health::Problem(
            format!(
                "{published_from} The run of `{binaries}` on the tag concluded `{}` ({}).",
                r.conclusion.as_deref().unwrap_or("unknown"),
                r.url
            ),
            Recipe::Reattest,
        ),
    })
}

/// The recommended action of an alert: commands built from the
/// configuration (`release.publish_workflow`, `release.binaries_workflow`)
/// and the repository's default branch, never the release branch.
fn recipe(t: &Tick, tag: &str, default: &str, recipe: Recipe) -> String {
    let workflow = &t.config.release.publish_workflow;
    let binaries = t.config.release.binaries_workflow.as_deref();
    let reattest = binaries.map(|b| format!("`gh workflow run {b} --ref {tag} -f tag={tag}`"));
    let from_default = format!("`gh workflow run {workflow} --ref {default} -f release-tag={tag}`");
    let then_reattest = reattest
        .as_ref()
        .map(|r| format!(", then, once it succeeded, re-attest the binaries from the tag with {r}"))
        .unwrap_or_default();
    let action = match (recipe, &reattest) {
        (Recipe::FromTag, _) => format!(
            "retry publication from the tag with `gh workflow run {workflow} --ref {tag} -f release-tag={tag}`. If the workflow itself must be fixed first, fix it on `{default}` and retry from there with {from_default}{then_reattest}."
        ),
        (Recipe::Reattest, Some(r)) => {
            format!("re-attest the binaries from the tag with {r}.")
        }
        (Recipe::FromDefault | Recipe::Reattest, _) => format!(
            "fix the workflow on `{default}` if necessary, then retry publication with {from_default}{then_reattest}."
        ),
    };
    let clears = match binaries {
        Some(b) => format!(
            "a publication run succeeds on the tag, or on `{default}` with `{tag}` in its run name followed by a successful run of `{b}` on the tag"
        ),
        None => format!(
            "a publication run succeeds on the tag or on `{default}` with `{tag}` in its run name"
        ),
    };
    format!(
        "Recommended action: {action} Never dispatch on the release branch: the publication's environments admit the default branch and the release tags only, and binaries built on a branch are attested from it, which the updaters refuse. Retry now, or investigate first when the cause is not clear. The bridge closes this task itself once {clears}."
    )
}

/// `closing`: the release is merged back and its closure runs now, so nothing
/// is left to signal.
pub fn check(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    item: &Item,
    release: &Release,
    closing: bool,
) {
    if let Err(e) = reconcile(t, log, report, item, release, closing) {
        t.unreadable(report, &item.key, format!("publication health: {e}"));
    }
}

fn reconcile(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    item: &Item,
    release: &Release,
    closing: bool,
) -> Result<(), String> {
    let marker = texts::marker(KIND, &[("tag", &release.tag)]);
    // Only the alerts the bridge created: their identity comment, which
    // only the bridge writes, carries the marker. A child item anyone else
    // wrote with the marker is neither read nor written (ASDLC-52RQ).
    let mut tasks = Vec::new();
    for i in t.tracker.children(&item.key).map_err(|e| e.to_string())? {
        if texts::has_marker(&i.description, &marker) && identity::said(t, &i.key, &marker)? {
            tasks.push(i);
        }
    }
    withdraw_requests(t, log, report, item, &marker)?;
    let default = t
        .github
        .default_branch(&t.repo)
        .map_err(|e| e.to_string())?;
    let health = if closing {
        Health::Delivered
    } else {
        health(t, release, &default)?
    };
    let (why, r) = match health {
        Health::Pending => return Ok(()),
        Health::Delivered => {
            for alert in tasks
                .iter()
                .filter(|a| a.state.status != Some(Status::Done))
            {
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
            return Ok(());
        }
        Health::Problem(why, r) => (why, r),
    };
    let body = for_tracker(
        t,
        &format!(
            "{why}\n\n{}\n\n{marker}",
            recipe(t, &release.tag, &default, r)
        ),
    );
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
        return Ok(());
    }
    // A task somebody closed is still a delivered signal: raised again only
    // when the facts changed.
    if tasks.iter().any(|i| i.description == body) {
        return Ok(());
    }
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
            assignee: lead(t),
            parent: Some(item.key.clone()),
            kind: ItemKind::Task,
        },
    )
    .ok_or("could not create publication alert")?;
    Ok(())
}

/// The decision requests an earlier bridge raised for this alert: it asks
/// nobody to decide any more, so an open one is withdrawn.
fn withdraw_requests(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    item: &Item,
    marker: &str,
) -> Result<(), String> {
    if !t.tracker.holds_decisions() {
        return Ok(());
    }
    let decisions = t.tracker.decisions(&item.key).map_err(|e| e.to_string())?;
    for d in decisions
        .iter()
        .filter(|d| d.by_bridge && d.is_open() && texts::has_marker(&d.question, marker))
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
    Ok(())
}
