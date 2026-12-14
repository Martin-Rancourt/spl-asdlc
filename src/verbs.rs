//! The human gestures of a cycle (`docs/reference/09-human-gestures.md`) and the
//! GO status, written against the traits so that the command line and the
//! tests drive the same code. Each writes through [`Tick::act`], so each is
//! in the action log.

use serde_json::json;

use crate::action_log::ActionLog;
use crate::config::Release;
use crate::github::{CompareStatus, MergeMethod, PrState};
use crate::method::release::findings::{self, RequalifyStep};
use crate::method::release::go::{AngleState, GoDecision, VerdictState};
use crate::method::release::prs;
use crate::method::release::report;
use crate::method::release::shape::{Shape, Version};
use crate::method::vocabulary::{self, Status};
use crate::tick::merge::for_tracker;
use crate::tick::release::{self, Candidate};
use crate::tick::{Report, Tick};
use crate::tracker::{Item, RelationKind};

/// The cycle in flight: its candidate, release item and release branch.
pub struct Cycle {
    pub shape: Shape,
    pub candidate: Candidate,
    pub item: Item,
    pub branch: Option<String>,
}

/// The `[release]` section: every configuration has one.
pub fn release_cycle<'a>(t: &Tick<'a>) -> &'a Release {
    &t.config.release
}

/// Read the cycle in flight; nothing is created.
pub fn cycle(t: &Tick) -> Result<Cycle, String> {
    cycle_on(t, None)
}

/// Read the cycle in flight on `branch`, the newest cycle when none is
/// named; nothing is created. A named branch selects among the newest cycle
/// and the patches in flight beside it (ASDLC-MG26); a branch that holds
/// none of their candidates is refused.
pub fn cycle_on(t: &Tick, branch: Option<&str>) -> Result<Cycle, String> {
    let shape = Shape::of(&t.config.product.name, release_cycle(t));
    let (newest, tags) = release::newest(t, &shape)?.ok_or("no release candidate tag")?;
    let candidate = match branch {
        None => newest,
        Some(b) => {
            let mut cycles = release::patches_in_flight(t, &shape, &tags, &newest)?;
            cycles.insert(0, newest);
            let mut held = Vec::new();
            let mut found = None;
            for c in cycles {
                let on = release::release_branch(t, &shape, &c).ok();
                if on.as_deref() == Some(b) {
                    found = Some(c);
                    break;
                }
                held.extend(on);
            }
            found.ok_or_else(|| {
                format!(
                    "{b} holds no cycle in flight: {}",
                    if held.is_empty() {
                        "no release branch holds a candidate".to_string()
                    } else {
                        held.join(", ")
                    }
                )
            })?
        }
    };
    cycle_of(t, shape, candidate)
}

/// The cycle in flight whose candidate tags carry `version`, among the
/// newest cycle and the patches in flight beside it (ASDLC-XAU9): a release
/// branch's name does not carry its version, so a caller that knows only the
/// release it acts on names the cycle by version. No cycle of that version,
/// or several, is refused.
pub fn cycle_of_version(t: &Tick, version: Version) -> Result<Cycle, String> {
    let shape = Shape::of(&t.config.product.name, release_cycle(t));
    let (newest, tags) = release::newest(t, &shape)?.ok_or("no release candidate tag")?;
    let mut cycles = release::patches_in_flight(t, &shape, &tags, &newest)?;
    cycles.insert(0, newest);
    let in_flight: Vec<String> = cycles.iter().map(|c| c.tag.clone()).collect();
    let mut matching: Vec<Candidate> = cycles
        .into_iter()
        .filter(|c| c.version == version)
        .collect();
    match matching.len() {
        0 => Err(format!(
            "{version} holds no cycle in flight: {}",
            in_flight.join(", ")
        )),
        1 => cycle_of(t, shape, matching.remove(0)),
        _ => Err(format!(
            "several cycles in flight carry {version} ({}): name one with `--branch`",
            matching
                .iter()
                .map(|c| c.tag.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// The cycle of `candidate`: its release item, its first candidate and its
/// release branch.
fn cycle_of(t: &Tick, shape: Shape, mut candidate: Candidate) -> Result<Cycle, String> {
    let item = match release::find_release_item(t, &shape, candidate.version)? {
        Some(item) => item,
        // The tick opens no release item for an abandoned cycle (ASDLC-A576).
        None if release::abandoned_candidate(t, &shape, &candidate)? => {
            return Err(format!(
                "no cycle in flight: the cycle of {} was abandoned; the next cut starts a new one",
                candidate.tag
            ));
        }
        None => return Err("no release item yet: the next tick creates it".into()),
    };
    candidate.first_rc = release::cycle_start(t, &shape, candidate.version, candidate.rc)?;
    let branch = release::release_branch(t, &shape, &candidate).ok();
    Ok(Cycle {
        shape,
        candidate,
        item,
        branch,
    })
}

/// What `release status` says: the cycle in flight and its GO, or that no
/// cycle is in flight because the newest candidate's cycle closed.
pub enum CycleStatus {
    InFlight(Box<Cycle>, Box<GoDecision>),
    /// The newest candidate's release is published and its release item
    /// closed: the cycle is over.
    Over {
        release_tag: String,
        item: String,
    },
}

/// `release status`: the cycle in flight and its GO, read-only; or, once the
/// newest candidate's release is published and its cycle closed, that no
/// cycle is in flight and which release closed the last one.
pub fn release_status(t: &Tick) -> Result<CycleStatus, String> {
    release_status_on(t, None)
}

/// `release status [--branch <b>]`: as [`release_status`], for the cycle on
/// `branch` when one is named (a patch beside an open cycle, ASDLC-MG26).
pub fn release_status_on(t: &Tick, branch: Option<&str>) -> Result<CycleStatus, String> {
    if branch.is_none() {
        if let Some((release_tag, item)) = closed_cycle(t)? {
            return Ok(CycleStatus::Over { release_tag, item });
        }
    }
    let (cycle, decision) = status_on(t, branch)?;
    Ok(CycleStatus::InFlight(Box::new(cycle), Box::new(decision)))
}

/// The release tag and release item of the newest candidate's cycle when it
/// is over: its release published (not a draft) and its release item
/// resolved by the closure. `None` while a cycle is in flight.
fn closed_cycle(t: &Tick) -> Result<Option<(String, String)>, String> {
    let shape = Shape::of(&t.config.product.name, release_cycle(t));
    let Some((candidate, _)) = release::newest(t, &shape)? else {
        return Ok(None);
    };
    let Some(item) = release::find_release_item(t, &shape, candidate.version)? else {
        return Ok(None);
    };
    if !item.state.is_resolved() {
        return Ok(None);
    }
    let tag = shape.release_tag(candidate.version);
    match t.github.release(&t.repo, &tag) {
        Ok(r) if !r.draft => Ok(Some((tag, item.key))),
        Ok(_) => Ok(None),
        Err(e) if e.is_not_found() => Ok(None),
        Err(e) => Err(format!("the release {tag}: {e}")),
    }
}

/// The GO of the cycle in flight and its inputs, read-only.
pub fn status(t: &Tick) -> Result<(Cycle, GoDecision), String> {
    status_on(t, None)
}

/// The GO of the cycle in flight on `branch` (the newest cycle when none is
/// named) and its inputs, read-only.
pub fn status_on(t: &Tick, branch: Option<&str>) -> Result<(Cycle, GoDecision), String> {
    let release_cfg = release_cycle(t);
    let record = &release_cfg.record;
    let cy = cycle_on(t, branch)?;
    let branch = cy
        .branch
        .clone()
        .ok_or_else(|| format!("no release branch holds {}", cy.candidate.tag))?;
    let children = release::release_children(t, &cy.item).map_err(|e| e.to_string())?;
    // A draft angle PR is out of the flow and counts for nothing.
    let open: Vec<_> = t
        .github
        .open_pulls(&t.repo, Some(&branch))
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|p| !p.draft)
        .collect();
    let merged = t
        .github
        .merged_pulls(&t.repo, Some(&branch), None, 500)
        .map_err(|e| e.to_string())?;
    let c = &cy.candidate;
    let without_angles = release::without_angles(t, &cy.item, c)?;
    let offered = if without_angles {
        Vec::new()
    } else {
        release::offered(t, c)
    };
    let states: Vec<(String, AngleState)> = offered
        .into_iter()
        .map(|angle| {
            let offered = children
                .iter()
                .any(|ch| release::angle_of(ch, &c.tag).as_deref() == Some(angle.as_str()));
            let mine =
                |head: &str| prs::parse_angle_branch(head) == Some((c.tag.clone(), angle.clone()));
            let state = if merged.iter().any(|p| mine(&p.head_ref)) {
                AngleState::Merged
            } else if let Some(pr) = open.iter().find(|p| mine(&p.head_ref)) {
                let path = report::report_path(record, &c.tag, &angle);
                match t.github.file(&t.repo, &path, &pr.head_sha) {
                    Ok(text) if report::validate(&text, &c.tag, &angle).is_ok() => {
                        AngleState::InReview
                    }
                    _ => AngleState::FailedReview,
                }
            } else if offered {
                AngleState::Offered
            } else {
                AngleState::NotOffered
            };
            (angle, state)
        })
        .collect();
    // A later pass under the lighter policy owes a verdict only when it
    // frees a blocking finding (ASDLC-DF2Q); unreadable blockers ask it.
    let asked = release::asks_verdict(t, &cy.item, c, without_angles).unwrap_or(!without_angles);
    // A later pass under the lighter policy: the angles of the first pass.
    let (states, without_angles) = if !without_angles && release::lighter_pass(release_cfg, c) {
        release::first_pass_angles(t, &cy.shape, &cy.item, c, &branch, &open)?
    } else {
        (states, without_angles)
    };
    let verdict = if !asked {
        VerdictState::NotNeeded
    } else {
        release::merged_verdict_state(t, c, &merged)?
    };
    let mut report = Report::default();
    let decision = release::decide(
        t,
        &mut report,
        &cy.item,
        c,
        &branch,
        &states,
        without_angles,
        verdict,
    )
    .ok_or_else(|| report.failures.join("; "))?;
    Ok((cy, decision))
}

/// `release cut [--open]` by `who`: dispatch the cut workflow, for a new
/// cycle from the default branch or for the next candidate on the release
/// branch.
pub fn cut(t: &Tick, log: &mut ActionLog, open: bool, who: &str) -> Result<String, String> {
    cut_on(t, log, open, None, who)
}

/// `release cut [--open] [--branch <b>]` by `who`: as [`cut`], the next
/// candidate on `branch` when one is named. A named branch is needed only
/// while several cycles are in flight (a patch beside an open cycle,
/// ASDLC-MG26), and must be one of their release branches.
pub fn cut_on(
    t: &Tick,
    log: &mut ActionLog,
    open: bool,
    branch: Option<&str>,
    who: &str,
) -> Result<String, String> {
    if let Some(why) = crate::tick::pin_update::cut_refusal(t)? {
        return Err(why);
    }
    let cfg = release_cycle(t);
    let shape = Shape::of(&t.config.product.name, cfg);
    let branches: Vec<String> = t
        .github
        .branches(&t.repo, &cfg.branch_prefix)
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|b| shape.is_release_branch(&b.name))
        .map(|b| b.name)
        .collect();
    if open && branch.is_some() {
        return Err(
            "`--open` cuts a new cycle from the default branch: it takes no `--branch`".into(),
        );
    }
    let (git_ref, action) = if let Some(b) = branch {
        if !branches.iter().any(|x| x == b) {
            return Err(format!(
                "{b} is not a release branch in flight: {}",
                if branches.is_empty() {
                    "there is none".to_string()
                } else {
                    branches.join(", ")
                }
            ));
        }
        (b.to_string(), "candidate")
    } else if open {
        if let Some(b) = branches.first() {
            return Err(format!(
                "a cycle is in flight on {b}: one release branch at a time"
            ));
        }
        (
            t.github
                .default_branch(&t.repo)
                .map_err(|e| e.to_string())?,
            "open",
        )
    } else {
        match branches.as_slice() {
            [b] => (b.clone(), "candidate"),
            [] => return Err("no release branch: open a cycle with `release cut --open`".into()),
            _ => {
                return Err(format!(
                    "several release branches: {}; name one with `--branch`",
                    branches.join(", ")
                ));
            }
        }
    };
    let workflow = &cfg.cut_workflow;
    let mut report = Report::default();
    t.act(
        log,
        &mut report,
        "release cut",
        &format!("dispatch {workflow} ({action})"),
        json!({"ref": git_ref, "by": who}),
        || {
            t.github
                .dispatch_workflow(
                    &t.repo,
                    workflow,
                    &git_ref,
                    &[("action".to_string(), action.to_string())],
                )
                .map_err(|e| e.to_string())
        },
    )
    .ok_or_else(|| report.failures.join("; "))?;
    Ok(format!(
        "{workflow} dispatched on {git_ref} (action {action}); the bridge takes it from the next tick"
    ))
}

/// The release in production (see [`release::production`]).
pub fn production(t: &Tick, shape: &Shape) -> Result<Option<(String, Version)>, String> {
    release::production(t, shape)
}

/// The version a patch of `production` ships: its next patch version.
pub fn patch_version(production: Version) -> Version {
    Version {
        patch: production.patch + 1,
        ..production
    }
}

/// `release patch --pr <n>...` by `who`: check that each PR is merged into
/// the default branch and not yet in production, then dispatch the cut
/// workflow with the action `patch`. The workflow opens the patch's release
/// branch from the tag in production, cherry-picks the PRs' merge commits,
/// prepares the patch version and tags its first candidate as the App; the
/// bridge carries that cycle beside any cycle in flight (ASDLC-MG26).
pub fn patch(t: &Tick, log: &mut ActionLog, pulls: &[u64], who: &str) -> Result<String, String> {
    let cfg = release_cycle(t);
    let shape = Shape::of(&t.config.product.name, cfg);
    let mut numbers: Vec<u64> = Vec::new();
    for n in pulls {
        if !numbers.contains(n) {
            numbers.push(*n);
        }
    }
    if numbers.is_empty() {
        return Err("a patch carries at least one PR merged into the default branch".into());
    }
    let (prod_tag, prod) = production(t, &shape)?.ok_or(
        "no release is in production: a patch starts from the published release, so cut a normal cycle with `release cut --open`",
    )?;
    let version = patch_version(prod);
    let default = t
        .github
        .default_branch(&t.repo)
        .map_err(|e| e.to_string())?;
    let mut refused = Vec::new();
    for n in &numbers {
        let pr = t
            .github
            .pull(&t.repo, *n)
            .map_err(|e| format!("PR #{n}: {e}"))?;
        if pr.state != PrState::Merged {
            refused.push(format!(
                "#{n} is not merged: a patch only carries PRs already merged, through their normal review"
            ));
            continue;
        }
        if pr.base_ref != default {
            refused.push(format!(
                "#{n} was merged into {}, not {default}: a patch only carries PRs merged into the default branch",
                pr.base_ref
            ));
            continue;
        }
        let Some(sha) = pr.merge_commit_sha.as_deref() else {
            refused.push(format!("#{n} has no merge commit GitHub can name"));
            continue;
        };
        let status = t
            .github
            .compare_status(&t.repo, sha, &prod_tag)
            .map_err(|e| format!("whether {prod_tag} holds #{n}: {e}"))?;
        if matches!(status, CompareStatus::Ahead | CompareStatus::Identical) {
            refused.push(format!("#{n} is already in production ({prod_tag})"));
        }
    }
    if !refused.is_empty() {
        return Err(format!("no patch: {}", refused.join("; ")));
    }
    // One cycle per version: the patch's version must be free. A cycle in
    // flight at that very version (a patch already launched, or a normal
    // cycle that is itself a patch bump) is finished first.
    let candidates = t
        .github
        .tags(&t.repo, shape.candidate_tag_prefix())
        .map_err(|e| e.to_string())?;
    if let Some(taken) = candidates.iter().find(|r| {
        shape
            .parse_candidate(&r.name)
            .is_some_and(|(v, _)| v == version)
    }) {
        return Err(format!(
            "{version} already has a cycle ({}): finish or abandon it before patching {prod_tag}",
            taken.name
        ));
    }
    let list = numbers
        .iter()
        .map(u64::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let workflow = &cfg.cut_workflow;
    let mut report = Report::default();
    t.act(
        log,
        &mut report,
        "release patch",
        &format!("dispatch {workflow} (patch {version} from {prod_tag})"),
        json!({"ref": default, "by": who, "from": prod_tag, "version": version.to_string(), "pulls": numbers}),
        || {
            t.github
                .dispatch_workflow(
                    &t.repo,
                    workflow,
                    &default,
                    &[
                        ("action".to_string(), "patch".to_string()),
                        ("version".to_string(), version.to_string()),
                        ("pulls".to_string(), list.clone()),
                    ],
                )
                .map_err(|e| e.to_string())
        },
    )
    .ok_or_else(|| report.failures.join("; "))?;
    Ok(format!(
        "{workflow} dispatched on {default} (action patch): {version} from {prod_tag}, carrying {}; the bridge takes it from the next tick",
        numbers
            .iter()
            .map(|n| format!("#{n}"))
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

/// Whether a finding ticket blocks its release (its blocker marker), or
/// `None` when the item is no finding ticket of a release.
fn blocking_of(item: &Item) -> Option<bool> {
    findings::parse_finding_marker(&item.description)?;
    Some(findings::parse_blocker_marker(&item.description).is_some())
}

/// `release requalify <ticket> --blocking <true|false> --reason <r>`.
pub fn requalify(
    t: &Tick,
    log: &mut ActionLog,
    key: &str,
    to: bool,
    reason: &str,
    who: &str,
) -> Result<String, String> {
    let item = t.tracker.get(key).map_err(|e| e.to_string())?;
    let from =
        blocking_of(&item).ok_or_else(|| format!("{key} is not a finding ticket of a release"))?;
    let comment = findings::requalify_comment(who, from, to, reason)?;
    if from == to {
        return Ok(format!(
            "{key} is already {}: nothing to do",
            findings::grade(to)
        ));
    }
    let (release_key, ..) =
        findings::parse_finding_marker(&item.description).ok_or("no finding marker")?;
    let mut report = Report::default();
    let mut ok = true;
    for step in findings::requalify_plan(from, to) {
        let done = match step {
            RequalifyStep::WriteBlockerMarker => {
                let d = format!(
                    "{}\n\n{}",
                    findings::blocker_marker(&release_key),
                    item.description
                );
                let d = for_tracker(t, &d);
                t.act(
                    log,
                    &mut report,
                    key,
                    "describe: blocker marker",
                    json!({}),
                    || {
                        t.tracker
                            .update_description(key, &d)
                            .map_err(|e| e.to_string())
                    },
                )
            }
            RequalifyStep::RemoveBlockerMarker => {
                let d = findings::remove_blocker_marker(&item.description);
                t.act(
                    log,
                    &mut report,
                    key,
                    "describe: no blocker marker",
                    json!({}),
                    || {
                        t.tracker
                            .update_description(key, &d)
                            .map_err(|e| e.to_string())
                    },
                )
            }
            RequalifyStep::LayBlocksRelation | RequalifyStep::LayRelatedRelation => {
                let kind = if step == RequalifyStep::LayBlocksRelation {
                    RelationKind::Blocks
                } else {
                    RelationKind::Related
                };
                t.act(
                    log,
                    &mut report,
                    key,
                    &format!("relate {kind:?} {release_key}"),
                    json!({}),
                    || {
                        t.tracker
                            .relate(key, &release_key, kind)
                            .map_err(|e| e.to_string())
                    },
                )
            }
            RequalifyStep::RemoveBlocksRelation => {
                let arcs = t.tracker.relations(key).map_err(|e| e.to_string())?;
                let mut all = Some(());
                for arc in arcs.blocks.iter().filter(|a| a.other == release_key) {
                    all = all.and(t.act(
                        log,
                        &mut report,
                        key,
                        &format!("unrelate {}", arc.id),
                        json!({}),
                        || t.tracker.unrelate(&arc.id).map_err(|e| e.to_string()),
                    ));
                }
                all
            }
            RequalifyStep::AddFindingLabel => {
                t.act(log, &mut report, key, "label qa-finding", json!({}), || {
                    t.tracker
                        .add_label(key, vocabulary::QA_FINDING_LABEL)
                        .map_err(|e| e.to_string())
                })
            }
            RequalifyStep::RemoveFindingLabel => {
                if item
                    .labels
                    .iter()
                    .any(|l| l == vocabulary::QA_FINDING_LABEL)
                {
                    t.act(
                        log,
                        &mut report,
                        key,
                        "unlabel qa-finding",
                        json!({}),
                        || {
                            t.tracker
                                .remove_label(key, vocabulary::QA_FINDING_LABEL)
                                .map_err(|e| e.to_string())
                        },
                    )
                } else {
                    Some(())
                }
            }
            RequalifyStep::ServeFixer => {
                // Ready for the release fixer, in the status's own write;
                // unassigned (taken by role) when it is unset or unknown.
                let fixer = release::fixer(t);
                let who = fixer.as_ref().map_or("unassigned".to_string(), |u| {
                    format!("assigned to {}", u.name)
                });
                t.act(
                    log,
                    &mut report,
                    key,
                    &format!("status Ready, {who}"),
                    json!({}),
                    || {
                        t.tracker
                            .set_status(key, Status::Ready, Some(fixer.as_ref()))
                            .map_err(|e| e.to_string())
                    },
                )
            }
            RequalifyStep::LogForLater => t.act(
                log,
                &mut report,
                key,
                "status Triage, unassigned",
                json!({}),
                || {
                    t.tracker
                        .set_status(key, Status::Triage, Some(None))
                        .map_err(|e| e.to_string())
                },
            ),
        };
        ok &= done.is_some();
    }
    let body = for_tracker(t, &comment);
    for target in [key, release_key.as_str()] {
        ok &= t
            .act(
                log,
                &mut report,
                target,
                "comment requalification",
                json!({"from": findings::grade(from), "to": findings::grade(to)}),
                || {
                    t.tracker
                        .comment(target, &body)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                },
            )
            .is_some();
    }
    if ok {
        Ok(format!(
            "{key}: {} → {}; the GO is recomputed at the next tick",
            findings::grade(from),
            findings::grade(to)
        ))
    } else {
        Err(report.failures.join("; "))
    }
}

/// `release abandon` (spec 05 §13): keep the tags, merge the release branch
/// back into the default branch, cancel the release item, and turn the
/// remaining blockers into ordinary tickets.
pub fn abandon(t: &Tick, log: &mut ActionLog, who: &str) -> Result<String, String> {
    abandon_on(t, log, None, who)
}

/// `release abandon [--branch <b>]`: as [`abandon`], for the cycle on
/// `branch`. While a patch is in flight beside the open cycle a branch must
/// be named: abandoning the wrong cycle is not undone. A patch cycle's
/// branch is deleted without a merge back: it carries only PRs already
/// merged into the default branch (ASDLC-MG26).
pub fn abandon_on(
    t: &Tick,
    log: &mut ActionLog,
    branch: Option<&str>,
    who: &str,
) -> Result<String, String> {
    if branch.is_none() {
        let shape = Shape::of(&t.config.product.name, release_cycle(t));
        if let Some((newest, tags)) = release::newest(t, &shape)? {
            let patches = release::patches_in_flight(t, &shape, &tags, &newest)?;
            if !patches.is_empty() {
                return Err(format!(
                    "several cycles in flight ({}, {}): name one with `--branch` or `--version`",
                    newest.tag,
                    patches
                        .iter()
                        .map(|c| c.tag.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
        }
    }
    abandon_cycle(t, log, cycle_on(t, branch)?, who)
}

/// `release abandon --version <v>`: as [`abandon`], for the cycle whose
/// candidate tags carry `version` (ASDLC-XAU9), and that cycle only. No cycle
/// of that version in flight, or several, is refused before anything is
/// written.
pub fn abandon_version(
    t: &Tick,
    log: &mut ActionLog,
    version: Version,
    who: &str,
) -> Result<String, String> {
    abandon_cycle(t, log, cycle_of_version(t, version)?, who)
}

/// Abandon the cycle `cy`, read beforehand.
fn abandon_cycle(t: &Tick, log: &mut ActionLog, cy: Cycle, who: &str) -> Result<String, String> {
    let patch = release::cycle_patches(t, &cy.shape, &cy.candidate)?.is_some();
    let mut report = Report::default();
    let default = t
        .github
        .default_branch(&t.repo)
        .map_err(|e| e.to_string())?;
    if let Some(branch) = &cy.branch {
        let status = if patch {
            CompareStatus::Identical
        } else {
            t.github
                .compare_status(&t.repo, &default, branch)
                .map_err(|e| e.to_string())?
        };
        if matches!(status, CompareStatus::Ahead | CompareStatus::Diverged) {
            // The merge is pinned to the branch as read now.
            let head = t
                .github
                .commit(&t.repo, branch)
                .map_err(|e| e.to_string())?
                .sha;
            let title = format!("chore: merge back {branch} (cycle abandoned)");
            let number = t
                .act(log, &mut report, &cy.item.key, &format!("open merge-back of {branch}"), json!({}), || {
                    t.github
                        .create_pull(&t.repo, branch, &default, &title, "The cycle was abandoned; its merged fixes return to the default branch.")
                        .map_err(|e| e.to_string())
                })
                .ok_or_else(|| report.failures.join("; "))?;
            t.act(
                log,
                &mut report,
                &cy.item.key,
                &format!("merge #{number} (merge commit)"),
                json!({"head": head}),
                || {
                    t.github
                        .merge_pull(&t.repo, number, &head, MergeMethod::Merge)
                        .map_err(|e| e.to_string())
                },
            )
            .ok_or_else(|| {
                format!(
                    "{} — resolve the merge-back by hand, then run abandon again",
                    report.failures.join("; ")
                )
            })?;
        }
        // The next cut opens a new cycle only once no release branch is left.
        t.act(
            log,
            &mut report,
            &cy.item.key,
            &format!("delete branch {branch}"),
            json!({}),
            || {
                t.github
                    .delete_branch(&t.repo, branch)
                    .map_err(|e| e.to_string())
            },
        )
        .ok_or_else(|| report.failures.join("; "))?;
    }
    let relations = t
        .tracker
        .relations(&cy.item.key)
        .map_err(|e| e.to_string())?;
    for arc in &relations.blocked_by {
        let blocker = t.tracker.get(&arc.other).map_err(|e| e.to_string())?;
        if blocker.state.is_resolved() {
            continue;
        }
        t.act(
            log,
            &mut report,
            &arc.other,
            &format!("unrelate {}", arc.id),
            json!({}),
            || t.tracker.unrelate(&arc.id).map_err(|e| e.to_string()),
        );
        let d = findings::remove_blocker_marker(&blocker.description);
        if d != blocker.description {
            t.act(
                log,
                &mut report,
                &arc.other,
                "describe: no blocker marker",
                json!({}),
                || {
                    t.tracker
                        .update_description(&arc.other, &d)
                        .map_err(|e| e.to_string())
                },
            );
        }
    }
    let children = release::release_children(t, &cy.item).map_err(|e| e.to_string())?;
    release::end_abandoned_steps(t, log, &mut report, &children);
    let body = for_tracker(
        t,
        &format!(
            "Cycle abandoned by {who}: the tags are kept, the release branch is merged back, the remaining blockers are ordinary tickets. The next cut starts a new cycle.\n\n{}",
            crate::method::texts::marker("cycle-abandoned", &[])
        ),
    );
    t.act(
        log,
        &mut report,
        &cy.item.key,
        "comment abandoned",
        json!({}),
        || {
            t.tracker
                .comment(&cy.item.key, &body)
                .map(|_| ())
                .map_err(|e| e.to_string())
        },
    );
    t.act(
        log,
        &mut report,
        &cy.item.key,
        "status Canceled",
        json!({}),
        || {
            t.tracker
                .set_status(&cy.item.key, Status::Canceled, None)
                .map_err(|e| e.to_string())
        },
    );
    if report.failures.is_empty() {
        Ok(format!(
            "{}: cycle of {} abandoned",
            cy.item.key, cy.candidate.tag
        ))
    } else {
        Err(report.failures.join("; "))
    }
}

/// `release retract <tag>` (`05-release-cycle.md` §9): by hand, what the
/// tick does for a release whose publication failed before anything was
/// deployed: the comment on the release issue, the GitHub release and the
/// tag deleted, so that the next candidate takes the version. Refused when
/// the publication run cannot be read or found, is still running, or ran
/// past its verification (a deploy, a merge back): nothing tells then that
/// nothing was deployed, and no flag overrides it (a person who knows
/// better deletes the release and the tag in GitHub).
pub fn retract(t: &Tick, log: &mut ActionLog, tag: &str, who: &str) -> Result<String, String> {
    use crate::method::release::publication::Publication;
    use crate::tick::retract;
    let shape = Shape::of(&t.config.product.name, release_cycle(t));
    let version = shape.parse_release(tag).ok_or_else(|| {
        format!(
            "{tag} is not a release tag of {} (`release.release_tag`)",
            t.config.product.name
        )
    })?;
    let item = release::find_release_item(t, &shape, version)?
        .ok_or_else(|| format!("no release item of {version}: not a cycle of the bridge's"))?;
    let published = match t.github.release(&t.repo, tag) {
        Ok(r) => Some(r),
        Err(e) if e.is_not_found() => None,
        Err(e) => return Err(format!("the release {tag}: {e}")),
    };
    let sha = match (release::release_tag_commit(t, tag)?, &published) {
        (Some(sha), _) => sha,
        (None, None) => return Ok(format!("{tag}: no release and no tag, nothing to retract")),
        (None, Some(_)) => {
            return Err(format!(
                "{tag} has a release but no tag: no publication run to read; delete the release in GitHub"
            ));
        }
    };
    let workflow = &release_cycle(t).publish_workflow;
    let assessed = retract::assess(t, &sha)?.ok_or_else(|| {
        format!(
            "no run of {workflow} on the release {tag} (at {}): nothing tells that nothing was deployed, so nothing is retracted",
            crate::method::texts::short(&sha)
        )
    })?;
    let why = match assessed.publication {
        Publication::Undeployed { why } => why,
        Publication::Running => {
            return Err(format!(
                "the publication of {tag} is still running ({}): nothing is retracted",
                assessed.run.url
            ));
        }
        Publication::Kept { why } => {
            return Err(format!(
                "{tag} is not retracted: {why} ({}); a release whose publication ran past its verification is never retracted",
                assessed.run.url
            ));
        }
    };
    let mut report = Report::default();
    let by = format!("{who}, with `spl-asdlc release retract`,");
    if retract::retract(
        t,
        log,
        &mut report,
        &item,
        tag,
        &sha,
        published.as_ref(),
        &assessed.run.url,
        &why,
        &by,
    ) {
        Ok(format!(
            "{}: {tag} retracted; the next candidate takes it at its GO",
            item.key
        ))
    } else {
        Err(report.failures.join("; "))
    }
}
