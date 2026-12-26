//! A candidate's QA as release steps (ASDLC-RM8S): where the tracker holds
//! them ([`crate::tracker::Tracker::holds_release_steps`]), each offered
//! angle and the consolidation of a candidate is a release-step child item
//! of the release item, and its result is read from that item's field at
//! every pass. No branch, PR, CI run nor merge exists for a step.
//!
//! The GO's rules (`method/release/go.rs`) are unchanged: this module only
//! gives them the angles' states and the verdict from the steps, in place of
//! the angle PRs and the verdict PR.
//!
//! Who may give a result (rule 2W8R): the participant the configuration
//! gives the step to ([`pinned`]: the angle's `assignee`, the
//! `coordinator_assignee`, the `note_writer` or the `note_reviewer`), or a
//! person (the tracker says its author is human) who is the step's
//! assignee, the consolidation step's, the release item's or the configured
//! owner. A step's assignee in the tracker is a field any participant can
//! write, so it never lets an agent's result count (ASDLC-K4WG): an agent
//! that reassigns a step to itself gives no result. Any other write is
//! ignored and its author told once, on the step, why.

use serde_json::json;

use crate::action_log::ActionLog;
use crate::method::release::go::{AngleState, VerdictState};
use crate::method::release::report::{self, Finding};
use crate::method::release::verdict;
use crate::method::texts::{self, AngleLine};
use crate::method::vocabulary::Status;
use crate::tracker::steps::{AuthorKind, NewStep, ReleaseStep, StepKind, StepSpec, StepWrite};
use crate::tracker::{Item, RelationKind, User};

use super::merge::{for_tracker, tracker_said};
use super::release::{Candidate, MergedReport, section};
use super::{Report, Tick, method_texts};
use crate::method::release::shape::Shape;
use crate::method::texts::protocol;

/// Whether this pass runs the candidate's QA as release steps.
pub fn held(t: &Tick) -> bool {
    t.tracker.holds_release_steps()
}

/// The steps of the release item judging `candidate`.
pub fn of_candidate<'a>(steps: &'a [ReleaseStep], candidate: &str) -> Vec<&'a ReleaseStep> {
    steps
        .iter()
        .filter(|s| s.spec.candidate == candidate)
        .collect()
}

fn find<'a>(steps: &'a [ReleaseStep], spec: &StepSpec) -> Option<&'a ReleaseStep> {
    steps.iter().find(|s| &s.spec == spec)
}

/// The people who may give any result beside a step's own assignee: the
/// consolidation step's assignee, the release item's and the configured
/// owner (2W8R).
pub fn owners(t: &Tick, release: &Item, consolidation: Option<&ReleaseStep>) -> Vec<User> {
    let mut owners: Vec<User> = consolidation
        .and_then(|c| c.item.assignee.clone())
        .into_iter()
        .chain(release.assignee.clone())
        .collect();
    if let Ok(owner) = t.tracker.user(&t.config.owner.tracker_user) {
        owners.push(owner);
    }
    owners
}

/// The participant the configuration gives `spec`'s step to, read from the
/// configuration at each pass and never from the tracker: the only author
/// whose result counts whatever its kind (ASDLC-K4WG). `None` when the
/// configuration names nobody, or the tracker does not know who it names.
pub fn pinned(t: &Tick, spec: &StepSpec) -> Option<User> {
    let release = section(t);
    let name = match spec.kind {
        StepKind::Angle => release
            .angles
            .iter()
            .find(|a| Some(&a.key) == spec.angle.as_ref())
            .and_then(|a| a.assignee.as_ref()),
        StepKind::Consolidation => release.coordinator_assignee.as_ref(),
        StepKind::ReleaseNote => release.note_writer.as_ref(),
        StepKind::Review if spec.angle.as_deref() == Some(NOTE_REVIEW) => {
            release.note_reviewer.as_ref()
        }
        StepKind::Review => None,
    }?;
    t.tracker.user(name).ok()
}

/// Why a write of a step's result does not count; `None` when it does.
/// `pinned` is the step's configured writer ([`pinned`]); the step's
/// assignee in the tracker counts only for a person, as the owners do.
pub fn refusal(
    step: &ReleaseStep,
    w: &StepWrite,
    pinned: Option<&User>,
    owners: &[User],
) -> Option<String> {
    if pinned.is_some_and(|p| p.id == w.author.id) {
        return None;
    }
    let assigned = step
        .item
        .assignee
        .as_ref()
        .is_some_and(|a| a.id == w.author.id);
    if assigned || owners.iter().any(|o| o.id == w.author.id) {
        if w.author_kind == Some(AuthorKind::Human) {
            return None;
        }
        return Some(format!(
            "the tracker does not say {} is a person: beside the participant the configuration gives this step to, only a person who is its assignee or owns the release gives a result here",
            w.author.name
        ));
    }
    Some(format!(
        "{} is neither the participant the configuration gives this step to, nor this step's assignee, nor the coordinator, nor the release's owner",
        w.author.name
    ))
}

/// The result of a step that counts, each ignored write told once on the
/// step.
fn counted<'a>(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    step: &'a ReleaseStep,
    owners: &[User],
) -> Option<&'a StepWrite> {
    let pinned = pinned(t, &step.spec);
    let pinned = pinned.as_ref();
    let (taken, ignored) = step.counted(|w| refusal(step, w, pinned, owners).is_none());
    for w in ignored {
        let Some(why) = refusal(step, w, pinned, owners) else {
            continue;
        };
        let marker = texts::marker(
            "step-result-ignored",
            &[("step", &step.item.key), ("at", &w.at.to_string())],
        );
        match tracker_said(t, &step.item.key, &marker) {
            Ok(true) => {}
            Ok(false) => {
                let body = for_tracker(
                    t,
                    &format!(
                        "{marker}\nThe bridge ignores the result {} wrote on this step: {why}.",
                        w.author.name
                    ),
                );
                t.act(
                    log,
                    report,
                    &step.item.key,
                    "comment step result ignored",
                    json!({"author": w.author.name, "at": w.at}),
                    || {
                        t.tracker
                            .comment(&step.item.key, &body)
                            .map(|_| ())
                            .map_err(|e| e.to_string())
                    },
                );
            }
            Err(e) => t.unreadable(report, &step.item.key, format!("comments: {e}")),
        }
    }
    taken
}

/// Says once on a step why its counted result is invalid.
fn say_invalid(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    step: &ReleaseStep,
    w: &StepWrite,
    errors: &[String],
) {
    let marker = texts::marker(
        "step-result-invalid",
        &[("step", &step.item.key), ("at", &w.at.to_string())],
    );
    match tracker_said(t, &step.item.key, &marker) {
        Ok(true) => {}
        Ok(false) => {
            let body = for_tracker(
                t,
                &format!(
                    "{marker}\nThe result written on this step is not valid, so it does not count: {}",
                    errors.join("; ")
                ),
            );
            t.act(
                log,
                report,
                &step.item.key,
                "comment step result invalid",
                json!({"errors": errors}),
                || {
                    t.tracker
                        .comment(&step.item.key, &body)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                },
            );
        }
        Err(e) => t.unreadable(report, &step.item.key, format!("comments: {e}")),
    }
}

/// Says once on the note step that the host sets no
/// `SPL_ASDLC_FORBIDDEN_WORDS` (ASDLC-PRNF): its note was checked for the
/// identifier forms only, never for the installation's own words, which
/// `scripts/check-no-instance-names.sh` says in the same case. Not a hold:
/// the list is optional; this is what keeps it from being forgotten
/// silently.
fn say_words_unset(t: &Tick, log: &mut ActionLog, report: &mut Report, step: &ReleaseStep) {
    let marker = texts::marker("note-forbidden-words-unset", &[("step", &step.item.key)]);
    match tracker_said(t, &step.item.key, &marker) {
        Ok(true) => {}
        Ok(false) => {
            let body = for_tracker(
                t,
                &format!(
                    "{marker}\n{} is not set on the bridge's host: only identifier forms were checked in this release note, no forbidden word (BR-ASDLC-001). Set it on the host, the same list as the CI secret or variable of that name (docs/setup/bridge.md).",
                    super::release_note::FORBIDDEN_WORDS_ENV
                ),
            );
            t.act(
                log,
                report,
                &step.item.key,
                "comment note forbidden words unset",
                json!({"env": super::release_note::FORBIDDEN_WORDS_ENV}),
                || {
                    t.tracker
                        .comment(&step.item.key, &body)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                },
            );
        }
        Err(e) => t.unreadable(report, &step.item.key, format!("comments: {e}")),
    }
}

fn create(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    item: &Item,
    step: NewStep,
) -> Option<ReleaseStep> {
    let spec = step.spec.clone();
    t.act(
        log,
        report,
        &item.key,
        &format!("create step \"{}\"", step.title),
        json!({"kind": spec.kind.as_str(), "angle": spec.angle, "candidate": spec.candidate}),
        || {
            t.tracker
                .create_release_step(&item.key, &step)
                .map_err(|e| e.to_string())
        },
    )
    .map(|created| ReleaseStep {
        item: created,
        spec,
        writes: Vec::new(),
    })
}

/// The candidate's QA steps, created when missing: one per offered angle and
/// the consolidation (with `verdict_round`, the consolidation alone, as for
/// a later pass under the lighter policy that frees a blocking finding).
/// The release note's steps are not among them: [`open_note`] opens them,
/// once per release, on the same pass (ASDLC-8DRJ). Never a branch nor a
/// PR.
/// `None` when the steps could not be read.
#[allow(clippy::too_many_arguments)]
pub fn open(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    item: &Item,
    c: &Candidate,
    label: &str,
    offered: &[String],
    verdict_round: bool,
) -> Option<Vec<ReleaseStep>> {
    let release = section(t);
    let mut steps = match t.tracker.release_steps(&item.key) {
        Ok(s) => s,
        Err(e) => {
            t.unreadable(report, &item.key, format!("release steps: {e}"));
            return None;
        }
    };
    // The release's note steps are not the candidate's: they stay open from
    // one candidate to the next (ASDLC-8DRJ), until the publication.
    for old in steps
        .iter()
        .filter(|s| s.spec.candidate != c.tag && !is_note(&s.spec) && !s.item.state.is_resolved())
    {
        t.act(
            log,
            report,
            &old.item.key,
            "status Done (newer candidate)",
            json!({"candidate": c.tag}),
            || {
                t.tracker
                    .set_status(&old.item.key, Status::Done, None)
                    .map_err(|e| e.to_string())
            },
        );
    }
    let product = &t.config.product.name;
    let v = c.version.to_string();
    for angle in &release.angles {
        if !offered.contains(&angle.key) {
            continue;
        }
        let spec = StepSpec::angle(&angle.key, &c.tag);
        if find(&steps, &spec).is_some() {
            continue;
        }
        let pinned =
            match method_texts::texts(t, &c.tag, protocol::Job::ReleaseAngle, Some(&angle.key)) {
                Ok(p) => p,
                Err(e) => {
                    let what = format!("the QA steps of {}", c.tag);
                    method_texts::unreadable(t, log, report, &item.key, &c.tag, &what, &e);
                    return None;
                }
            };
        let line = AngleLine {
            key: angle.key.clone(),
            title: angle.title.clone(),
            assignee: angle.assignee.clone(),
        };
        let new = NewStep {
            spec,
            title: texts::release_angle_title(product, &v, c.rc, &line),
            description: for_tracker(
                t,
                &texts::release_angle_step(&c.tag, &line, label, angle.notes.as_deref(), &pinned),
            ),
            assignee: angle.assignee.as_ref().and_then(|a| t.tracker.user(a).ok()),
            blocked_by: Vec::new(),
        };
        if let Some(s) = create(t, log, report, item, new) {
            steps.push(s);
        }
    }
    let spec = StepSpec::consolidation(&c.tag);
    // The consolidation comes once every angle step exists: one that could
    // not be created now would not block it (ASDLC-AW5J). Retried with it.
    let angles: Vec<ReleaseStep> = offered
        .iter()
        .filter_map(|a| find(&steps, &StepSpec::angle(a, &c.tag)).cloned())
        .collect();
    if angles.len() < offered.len() {
        return Some(steps);
    }
    if (!offered.is_empty() || verdict_round) && find(&steps, &spec).is_none() {
        let job = texts::Consolidating::Candidate.job();
        let pinned = match method_texts::texts(t, &c.tag, job, None) {
            Ok(p) => p,
            Err(e) => {
                let what = format!("the QA steps of {}", c.tag);
                method_texts::unreadable(t, log, report, &item.key, &c.tag, &what, &e);
                return None;
            }
        };
        let title_of = format!("{product} {v} (rc.{})", c.rc);
        let new = NewStep {
            spec,
            title: texts::consolidation_title(&title_of),
            description: for_tracker(t, &texts::consolidation_step(&c.tag, &pinned)),
            assignee: release
                .coordinator_assignee
                .as_ref()
                .and_then(|a| t.tracker.user(a).ok()),
            // Born blocked by every angle, in the write that creates it: an
            // agent that asks for its next item at any moment is never given
            // it (ASDLC-AW5J).
            blocked_by: if t.tracker.creates_blocked_steps() {
                angles.iter().map(|a| a.item.key.clone()).collect()
            } else {
                Vec::new()
            },
        };
        if let Some(s) = create(t, log, report, item, new) {
            // A tracker that cannot: the blocks at once, before anything
            // else this pass does, so that the moment it is served without
            // them is as short as it can be.
            if !t.tracker.creates_blocked_steps() {
                for a in angles.iter().filter(|a| a.result().is_none()) {
                    lay_block(t, log, report, a, &s, RelationKind::Blocks);
                }
            }
            steps.push(s);
        }
    }
    Some(steps)
}

/// The review key of the release note's review step.
const NOTE_REVIEW: &str = "release_note";

/// Whether a step is one of the release's note steps: the writing, or its
/// review.
fn is_note(spec: &StepSpec) -> bool {
    spec.kind == StepKind::ReleaseNote
        || (spec.kind == StepKind::Review && spec.angle.as_deref() == Some(NOTE_REVIEW))
}

/// The rc of a candidate tag (`v1.2.0-rc.3` is 3), 0 when it has none.
fn rc_of(tag: &str) -> u64 {
    tag.rsplit_once("rc.")
        .and_then(|(_, n)| n.parse().ok())
        .unwrap_or(0)
}

/// The release's note step (ASDLC-8DRJ): its writing, or with `review` its
/// review. One per release, whatever the candidate that opened it; when an
/// earlier bridge left one per candidate, the newest candidate's.
pub fn note_step(steps: &[ReleaseStep], review: bool) -> Option<&ReleaseStep> {
    steps
        .iter()
        .filter(|s| is_note(&s.spec) && (s.spec.kind == StepKind::Review) == review)
        .max_by_key(|s| rc_of(&s.spec.candidate))
}

/// What the bridge recorded on the note step for one candidate
/// (ASDLC-8DRJ): the tickets it embarks, and the write of the note from
/// which on a note counts for it (`since`: a note written at or before it
/// was written for other tickets; 0 when every note counts).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteTickets {
    pub candidate: String,
    pub since: i64,
    pub tickets: Vec<String>,
}

const NOTE_TICKETS: &str = "note-tickets";

fn note_tickets_marker(r: &NoteTickets) -> String {
    texts::marker(
        NOTE_TICKETS,
        &[
            ("candidate", &r.candidate),
            ("since", &r.since.to_string()),
            ("tickets", &r.tickets.join(",")),
        ],
    )
}

/// The records a text carries, hidden or visible.
pub fn parse_note_tickets(text: &str) -> Vec<NoteTickets> {
    let token = format!("spl-asdlc:{NOTE_TICKETS} ");
    let mut out = Vec::new();
    for (at, _) in text.match_indices(&token) {
        let rest = &text[at + token.len()..];
        let end = rest.find(['`', '>', '\n']).unwrap_or(rest.len());
        let (mut candidate, mut since, mut tickets) = (None, None, None);
        for field in rest[..end].split_whitespace() {
            match field.split_once('=') {
                Some(("candidate", v)) => candidate = Some(v.to_string()),
                Some(("since", v)) => since = v.parse().ok(),
                Some(("tickets", v)) => {
                    tickets = Some(
                        v.split(',')
                            .filter(|k| !k.is_empty())
                            .map(str::to_string)
                            .collect(),
                    )
                }
                _ => {}
            }
        }
        if let (Some(candidate), Some(since), Some(tickets)) = (candidate, since, tickets) {
            out.push(NoteTickets {
                candidate,
                since,
                tickets,
            });
        }
    }
    out
}

/// The records the bridge wrote on the note step, from its own comments
/// only: a record a participant pastes counts for nothing.
fn note_records(t: &Tick, step: &ReleaseStep) -> Result<Vec<NoteTickets>, String> {
    Ok(t.tracker
        .comments(&step.item.key)
        .map_err(|e| format!("comments: {e}"))?
        .iter()
        .filter(|c| c.by_bridge)
        .flat_map(|c| parse_note_tickets(&c.body))
        .collect())
}

/// The tickets a candidate embarks, as the note describes them: each
/// ticket's key, a ticket with nothing to deploy included, and `#<n>` for a
/// PR no ticket describes; sorted.
fn ticket_set(t: &Tick, shape: &Shape, c: &Candidate) -> Result<Vec<String>, String> {
    let e = super::release::embarked_items(t, shape, c)?;
    let mut out: Vec<String> = e
        .tickets
        .into_iter()
        .chain(e.delivered)
        .map(|(k, _)| k)
        .chain(e.untracked.iter().map(|u| format!("#{}", u.number)))
        .collect();
    out.sort();
    out.dedup();
    Ok(out)
}

/// The release's note steps (the writing, and its review when
/// `release.note_reviewer` is set), created when missing: one per release,
/// opened with the angle steps of the first candidate whose gate is green
/// (ASDLC-8DRJ), so the note is written while the QA runs. The note stays
/// written once per release (ASDLC-MHAD): a later candidate takes the same
/// steps, and [`sync_tickets`] keeps the note when it embarks the same
/// tickets, or sends it back for update when they changed. Returns `false`
/// when a step could not be created (the caller says so on the release
/// item; the GO keeps waiting for a counted note, as it always did).
pub fn open_note(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    shape: &Shape,
    item: &Item,
    c: &Candidate,
    steps: &mut Vec<ReleaseStep>,
) -> bool {
    let release = section(t);
    let product = &t.config.product.name;
    let v = c.version.to_string();
    let mut all = true;
    if let Some(writer) = &release.note_writer
        && note_step(steps, false).is_none()
    {
        let new = NewStep {
            spec: StepSpec::release_note(&c.tag),
            title: format!("Write the release note of {product} {v}"),
            description: for_tracker(
                t,
                &format!(
                    "## Goal\nWrite the user-facing release note of {product} {v}, for the tickets its candidate embarks (`{}` first).\n\n## Acceptance criteria\n- [ ] The English and French release note is written in this step's result field.\n\nThe note is written while the candidate's QA runs. A later candidate that embarks the same tickets keeps it; one whose tickets changed sends this step back, and only a note written after that counts. No branch, commit or PR belongs to this step.",
                    c.tag
                ),
            ),
            assignee: t.tracker.user(writer).ok(),
            blocked_by: Vec::new(),
        };
        match create(t, log, report, item, new) {
            Some(s) => steps.push(s),
            None => all = false,
        }
    }
    if let Some(reviewer) = &release.note_reviewer
        && note_step(steps, true).is_none()
    {
        let new = NewStep {
            spec: StepSpec::review(NOTE_REVIEW, &c.tag),
            title: format!("Review the release note of {product} {v}"),
            description: for_tracker(
                t,
                &format!(
                    "## Goal\nReview the user-facing release note of {product} {v}, as the step « Write the release note of {product} {v} » holds it now.\n\n## Acceptance criteria\n- [ ] The review result is written in this step's result field: `{{\"approved\": true}}` to approve the note, or `{{\"approved\": false, \"reason\": \"…\"}}` to reject it.\n\nAn approval counts only for the note written before it: a note written again after it is not reviewed, and holds the GO until it is approved again. No branch, commit or PR belongs to this step."
                ),
            ),
            assignee: t.tracker.user(reviewer).ok(),
            blocked_by: Vec::new(),
        };
        match create(t, log, report, item, new) {
            Some(s) => steps.push(s),
            None => all = false,
        }
    }
    if release.note_writer.is_some()
        && let Some(note) = note_step(steps, false).cloned()
    {
        let review = note_step(steps, true).cloned();
        sync_tickets(t, log, report, shape, c, &note, review.as_ref());
    }
    all
}

/// Records once on the note step the tickets `c` embarks (ASDLC-8DRJ), and
/// from which write on a note counts for it. The same tickets as the
/// candidate before it keep the note as it stands; other tickets (or no
/// record to compare with, on a step an earlier candidate opened) send the
/// note back: only a write after the latest one there is now counts, and
/// the steps are put back In Progress for the writer, then the reviewer, to
/// be served again. A record that cannot be read or written leaves the note
/// uncounted for `c`: the GO waits, and the next pass retries.
fn sync_tickets(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    shape: &Shape,
    c: &Candidate,
    note: &ReleaseStep,
    review: Option<&ReleaseStep>,
) {
    let records = match note_records(t, note) {
        Ok(r) => r,
        Err(e) => {
            t.unreadable(report, &note.item.key, e);
            return;
        }
    };
    if records.iter().any(|r| r.candidate == c.tag) {
        return;
    }
    let tickets = match ticket_set(t, shape, c) {
        Ok(k) => k,
        Err(e) => {
            t.unreadable(
                report,
                &note.item.key,
                format!("the tickets of {}: {e}", c.tag),
            );
            return;
        }
    };
    let previous = records.iter().max_by_key(|r| rc_of(&r.candidate));
    let latest_write = note.writes.first().map(|w| w.at).unwrap_or(0);
    let (since, said, back) = match previous {
        None if note.spec.candidate == c.tag => (
            0,
            format!(
                "The release note is written for the tickets {} embarks: {}.",
                c.tag,
                listed(&tickets)
            ),
            false,
        ),
        Some(p) if p.tickets == tickets => (
            p.since,
            format!(
                "{} embarks the same tickets as {}: the note written for them stands.",
                c.tag, p.candidate
            ),
            false,
        ),
        Some(p) => {
            let added: Vec<String> = tickets
                .iter()
                .filter(|k| !p.tickets.contains(k))
                .cloned()
                .collect();
            let removed: Vec<String> = p
                .tickets
                .iter()
                .filter(|k| !tickets.contains(k))
                .cloned()
                .collect();
            (
                latest_write,
                format!(
                    "{} changes the release's tickets (added: {}; removed: {}): write the note again for the tickets it embarks, {}. A note written before this comment does not count for {}.",
                    c.tag,
                    listed(&added),
                    listed(&removed),
                    listed(&tickets),
                    c.tag
                ),
                true,
            )
        }
        None => (
            latest_write,
            format!(
                "Write the note again for the tickets {} embarks, {}. A note written before this comment does not count for {}.",
                c.tag,
                listed(&tickets),
                c.tag
            ),
            true,
        ),
    };
    let record = NoteTickets {
        candidate: c.tag.clone(),
        since,
        tickets,
    };
    let body = for_tracker(t, &format!("{}\n{said}", note_tickets_marker(&record)));
    let written = t
        .act(
            log,
            report,
            &note.item.key,
            "comment note tickets",
            json!({"candidate": c.tag, "since": since, "back": back}),
            || {
                t.tracker
                    .comment(&note.item.key, &body)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            },
        )
        .is_some();
    if !written || !back {
        return;
    }
    for step in std::iter::once(note).chain(review) {
        if !matches!(
            step.item.state.status,
            Some(Status::Done | Status::ToDeploy)
        ) {
            continue;
        }
        t.act(
            log,
            report,
            &step.item.key,
            "status In Progress (the release's tickets changed)",
            json!({"candidate": c.tag}),
            || {
                t.tracker
                    .set_status(&step.item.key, Status::InProgress, None)
                    .map_err(|e| e.to_string())
            },
        );
    }
}

fn listed(keys: &[String]) -> String {
    if keys.is_empty() {
        "none".to_string()
    } else {
        keys.join(", ")
    }
}

/// From which write on a note counts for `c` (ASDLC-8DRJ), as the bridge
/// recorded it on the note step; `None` while nothing is recorded for `c`
/// (the note then does not count, fail-closed).
fn note_since(t: &Tick, report: &mut Report, c: &Candidate, note: &ReleaseStep) -> Option<i64> {
    match note_records(t, note) {
        Ok(r) => r
            .into_iter()
            .filter(|r| r.candidate == c.tag)
            .map(|r| r.since)
            .max(),
        Err(e) => {
            t.unreadable(report, &note.item.key, e);
            None
        }
    }
}

/// The release published ends every step of the cycle still open, of
/// every candidate: an angle step a forced GO skipped, or one of a
/// candidate the GO did not judge, is otherwise never closed and goes on
/// being served (as each step's text says, it goes Done when the release
/// is published). Steps that cannot be read are reported and retried.
pub fn end_at_publication(t: &Tick, log: &mut ActionLog, report: &mut Report, item: &Item) {
    if !held(t) {
        return;
    }
    let steps = match t.tracker.release_steps(&item.key) {
        Ok(s) => s,
        Err(e) => {
            t.unreadable(report, &item.key, format!("release steps: {e}"));
            return;
        }
    };
    for step in steps.iter().filter(|s| !s.item.state.is_resolved()) {
        t.act(
            log,
            report,
            &step.item.key,
            "status Done (release published)",
            json!({"candidate": step.spec.candidate}),
            || {
                t.tracker
                    .set_status(&step.item.key, Status::Done, None)
                    .map_err(|e| e.to_string())
            },
        );
    }
}

/// What the candidate's steps say, for the GO.
#[derive(Debug, Default)]
pub struct Read {
    /// Each offered angle's state, in the order offered.
    pub states: Vec<(String, AngleState)>,
    /// The valid reports that count; `None` while one that counts could not
    /// be read whole (the verdict then waits).
    pub reports: Option<Vec<MergedReport>>,
    pub verdict: VerdictState,
    /// The verdict taken, for its findings to be filed.
    pub taken: Option<verdict::Verdict>,
    /// The note step has a counted, valid note and, with a reviewer, the
    /// review step approves that very note (written after it, ASDLC-JU5C).
    pub notes_ready: bool,
    /// The note the writing step's counted result carries, once it is a
    /// valid note: what the GO commits (ASDLC-7RBK).
    pub note: Option<super::release_note::Approved>,
}

/// Reads the candidate's angle steps and its consolidation step. An angle
/// with a valid report that counts is `Merged` (its report is in, as a
/// merged angle PR's was), an invalid one `FailedReview`, one with no result
/// that counts `Offered`, one with no step `NotOffered`. The verdict is read
/// only once every offered angle's report is in, and only when
/// `verdict_asked`; it counts only when written after every report it
/// judged (ASDLC-JJZR).
#[allow(clippy::too_many_arguments)]
pub fn read(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    item: &Item,
    c: &Candidate,
    steps: &[ReleaseStep],
    offered: &[String],
    verdict_asked: bool,
) -> Read {
    let consolidation = find(steps, &StepSpec::consolidation(&c.tag));
    let owners = owners(t, item, consolidation);
    let mut states = Vec::new();
    let mut reports = Vec::new();
    // The newest angle report that counts (its angle and write time): the
    // verdict counts only once written after it (ASDLC-JJZR).
    let mut newest: Option<(String, i64)> = None;
    for angle in offered {
        let Some(step) = find(steps, &StepSpec::angle(angle, &c.tag)) else {
            states.push((angle.clone(), AngleState::NotOffered));
            continue;
        };
        let Some(w) = counted(t, log, report, step, &owners) else {
            states.push((angle.clone(), AngleState::Offered));
            continue;
        };
        match report::validate(&w.value.to_string(), &c.tag, angle) {
            Ok(r) => {
                if newest.as_ref().is_none_or(|(_, at)| w.at > *at) {
                    newest = Some((angle.clone(), w.at));
                }
                states.push((angle.clone(), AngleState::Merged));
                reports.push(MergedReport {
                    angle: angle.clone(),
                    pr_url: step.item.url.clone(),
                    path: step.item.key.clone(),
                    report: r,
                });
            }
            Err(errors) => {
                say_invalid(t, log, report, step, w, &errors);
                states.push((angle.clone(), AngleState::FailedReview));
            }
        }
    }
    let mut out = Read {
        states,
        reports: Some(reports),
        verdict: VerdictState::NotNeeded,
        taken: None,
        notes_ready: true,
        note: None,
    };
    let release = section(t);
    let mut note_at = None;
    if release.note_writer.is_some() {
        // The release's one note step (ASDLC-8DRJ): its note counts for `c`
        // only when written after the tickets `c` embarks were last changed.
        let note = note_step(steps, false);
        let since = note.and_then(|n| note_since(t, report, c, n));
        match note
            .and_then(|step| counted(t, log, report, step, &owners).map(|w| (step, w)))
            .filter(|(_, w)| since.is_some_and(|s| w.at > s))
        {
            None => out.notes_ready = false,
            Some((step, w)) => {
                match super::release_note::Approved::parse(&w.value, &t.forbidden_words) {
                    Ok(note) => {
                        if t.forbidden_words.is_empty() {
                            say_words_unset(t, log, report, step);
                        }
                        out.note = Some(note);
                        note_at = Some(w.at);
                    }
                    Err(e) => {
                        say_invalid(t, log, report, step, w, &[e]);
                        out.notes_ready = false;
                    }
                }
            }
        }
    }
    if release.note_reviewer.is_some() && !review_approves(t, log, report, steps, &owners, note_at)
    {
        out.notes_ready = false;
    }
    if !verdict_asked {
        return out;
    }
    out.verdict = VerdictState::Missing;
    let every_in = out.states.iter().all(|(_, s)| *s == AngleState::Merged);
    let (Some(cons), true) = (consolidation, every_in) else {
        return out;
    };
    let Some(w) = counted(t, log, report, cons, &owners) else {
        return out;
    };
    let findings: Vec<(String, Finding)> = out
        .reports
        .iter()
        .flatten()
        .flat_map(|r| {
            r.report
                .findings
                .iter()
                .map(|f| (r.angle.clone(), f.clone()))
        })
        .collect();
    match verdict::validate(&w.value.to_string(), &c.tag, &findings) {
        Ok(_) if newest.as_ref().is_some_and(|(_, at)| w.at <= *at) => {
            let (angle, at) = newest.expect("checked above");
            say_verdict_stale(t, log, report, cons, w, &angle, at);
        }
        Ok(v) => {
            out.verdict = match v.call {
                verdict::Call::Go => VerdictState::Go,
                verdict::Call::Hold => VerdictState::Hold,
            };
            out.taken = Some(v);
        }
        Err(errors) => say_invalid(t, log, report, cons, w, &errors),
    }
    out
}

/// Lays the block of an angle step on the consolidation step.
fn lay_block(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    angle: &ReleaseStep,
    cons: &ReleaseStep,
    kind: RelationKind,
) {
    t.act(
        log,
        report,
        &angle.item.key,
        &format!("relate {kind:?} {} (its report first)", cons.item.key),
        json!({"angle": angle.spec.angle, "consolidation": cons.item.key}),
        || {
            t.tracker
                .relate(&angle.item.key, &cons.item.key, kind)
                .map_err(|e| e.to_string())
        },
    );
}

/// Holds the candidate's consolidation step until every offered angle has a
/// valid report (BR-ASDLC-020, ASDLC-AW5J): each angle step blocks it
/// through its implementation from its creation on, and the block is freed
/// by the angle step's status, never removed, so the items keep the trace
/// of what the consolidation waited for.
///
/// - An angle whose valid report counts goes To Deploy: its report is taken,
///   nobody is served it again, and its block is freed. It goes Done with
///   the candidate, as every step.
/// - One whose report is missing or invalid, though it is To Deploy or Done,
///   goes back In Progress: it is served again, and its block holds again. A
///   step a person canceled stays canceled.
/// - A missing block is laid, for a consolidation created before the angles
///   blocked it from the start; one laid for the blocker's release is made
///   an implementation block.
///
/// On a tracker that does not create blocked steps
/// ([`crate::tracker::Tracker::creates_blocked_steps`]: a Livela runner
/// older than them, where a step is never To Deploy), [`hold_by_hand`] adds
/// and removes the blocks (ASDLC-NJJX).
pub fn hold_consolidation(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    c: &Candidate,
    steps: &[ReleaseStep],
    states: &[(String, AngleState)],
) {
    let cons = find(steps, &StepSpec::consolidation(&c.tag));
    if !t.tracker.creates_blocked_steps() {
        if let Some(cons) = cons.filter(|c| !c.item.state.is_resolved()) {
            hold_by_hand(t, log, report, c, steps, states, cons);
        }
        return;
    }
    for (angle, state) in states {
        let Some(step) = find(steps, &StepSpec::angle(angle, &c.tag)) else {
            continue;
        };
        let (to, why) = match (state, step.item.state.status) {
            (AngleState::Merged, Some(Status::ToDeploy)) => continue,
            (AngleState::Merged, _) if step.item.state.is_resolved() => continue,
            (AngleState::Merged, _) => (Status::ToDeploy, "its report is taken"),
            (
                AngleState::Offered | AngleState::FailedReview,
                Some(Status::ToDeploy | Status::Done),
            ) => (Status::InProgress, "it has no valid report"),
            _ => continue,
        };
        t.act(
            log,
            report,
            &step.item.key,
            &format!("status {to} ({why})"),
            json!({"angle": angle, "candidate": c.tag}),
            || {
                t.tracker
                    .set_status(&step.item.key, to, None)
                    .map_err(|e| e.to_string())
            },
        );
    }
    let Some(cons) = cons.filter(|c| !c.item.state.is_resolved()) else {
        return;
    };
    let relations = match t.tracker.relations(&cons.item.key) {
        Ok(r) => r,
        Err(e) => {
            t.unreadable(report, &cons.item.key, format!("relations: {e}"));
            return;
        }
    };
    for (angle, _) in states {
        let Some(step) = find(steps, &StepSpec::angle(angle, &c.tag)) else {
            continue;
        };
        if !relations
            .blocked_by_implementation
            .iter()
            .any(|r| r.other.eq_ignore_ascii_case(&step.item.key))
        {
            lay_block(
                t,
                log,
                report,
                step,
                cons,
                RelationKind::BlocksImplementation,
            );
        }
    }
}

/// [`hold_consolidation`] on a tracker whose steps are never To Deploy: an
/// angle step stays open after its report, so its status cannot free the
/// block. The bridge adds it while the report is missing or invalid, and
/// removes it at the pass that finds the valid one (ASDLC-NJJX).
fn hold_by_hand(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    c: &Candidate,
    steps: &[ReleaseStep],
    states: &[(String, AngleState)],
    cons: &ReleaseStep,
) {
    let relations = match t.tracker.relations(&cons.item.key) {
        Ok(r) => r,
        Err(e) => {
            t.unreadable(report, &cons.item.key, format!("relations: {e}"));
            return;
        }
    };
    for (angle, state) in states {
        let Some(step) = find(steps, &StepSpec::angle(angle, &c.tag)) else {
            continue;
        };
        let block = relations
            .blocked_by
            .iter()
            .find(|r| r.other.eq_ignore_ascii_case(&step.item.key));
        match (state, block) {
            (AngleState::Merged, Some(r)) => {
                t.act(
                    log,
                    report,
                    &cons.item.key,
                    &format!("remove the block of {} (its report is in)", step.item.key),
                    json!({"angle": angle, "step": step.item.key}),
                    || t.tracker.unrelate(&r.id).map_err(|e| e.to_string()),
                );
            }
            (AngleState::Offered | AngleState::FailedReview, None) => {
                lay_block(t, log, report, step, cons, RelationKind::Blocks);
            }
            _ => {}
        }
    }
}

/// The review step's result (`{"approved": true|false, "reason": …}`), read
/// strictly: `Err` says why it is not one.
pub fn review_call(value: &serde_json::Value) -> Result<bool, String> {
    value
        .get("approved")
        .and_then(serde_json::Value::as_bool)
        .ok_or_else(|| {
            "the review result has no `approved` (true to approve the note, false to reject it)"
                .to_string()
        })
}

/// Whether the release-note review step approves the note that counts now
/// (ASDLC-JU5C): its counted result says `"approved": true`, and it was
/// written after the counted note (`note_at`), so the approval is bound to
/// the text it reviewed. A rejection, an invalid result, or an approval
/// that predates the note (a note written again after it, or no note yet)
/// approves nothing; an approval that predates the note is said once on the
/// review step.
#[allow(clippy::too_many_arguments)]
fn review_approves(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    steps: &[ReleaseStep],
    owners: &[User],
    note_at: Option<i64>,
) -> bool {
    let Some((step, w)) = note_step(steps, true)
        .and_then(|step| counted(t, log, report, step, owners).map(|w| (step, w)))
    else {
        return false;
    };
    match review_call(&w.value) {
        Err(e) => {
            say_invalid(t, log, report, step, w, &[e]);
            false
        }
        Ok(false) => false,
        Ok(true) => match note_at {
            Some(at) if w.at > at => true,
            Some(at) => {
                say_stale(t, log, report, step, w, at);
                false
            }
            None => false,
        },
    }
}

/// Says once on the review step that the note was written again after its
/// approval, so the approval no longer counts.
fn say_stale(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    step: &ReleaseStep,
    w: &StepWrite,
    note_at: i64,
) {
    let marker = texts::marker(
        "step-review-stale",
        &[
            ("step", &step.item.key),
            ("at", &w.at.to_string()),
            ("note", &note_at.to_string()),
        ],
    );
    match tracker_said(t, &step.item.key, &marker) {
        Ok(true) => {}
        Ok(false) => {
            let body = for_tracker(
                t,
                &format!(
                    "{marker}\nThe release note was written again after this approval, so the approval does not count: review the note as it is now and write the result again."
                ),
            );
            t.act(
                log,
                report,
                &step.item.key,
                "comment step review stale",
                json!({"review_at": w.at, "note_at": note_at}),
                || {
                    t.tracker
                        .comment(&step.item.key, &body)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                },
            );
        }
        Err(e) => t.unreadable(report, &step.item.key, format!("comments: {e}")),
    }
}

/// Says once on the consolidation step that an angle report was written
/// again after the verdict, so the verdict does not count (ASDLC-JJZR): the
/// coordinator never judged the report as it is now. A step already Done
/// is put back In Progress, for its coordinator to be served it again.
#[allow(clippy::too_many_arguments)]
fn say_verdict_stale(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    step: &ReleaseStep,
    w: &StepWrite,
    angle: &str,
    report_at: i64,
) {
    let marker = texts::marker(
        "step-verdict-stale",
        &[
            ("step", &step.item.key),
            ("at", &w.at.to_string()),
            ("report", &report_at.to_string()),
        ],
    );
    match tracker_said(t, &step.item.key, &marker) {
        Ok(true) => {}
        Ok(false) => {
            let body = for_tracker(
                t,
                &format!(
                    "{marker}\nThe report of the angle `{angle}` was written again after this verdict, so the verdict does not count: judge the reports as they are now and write the verdict again."
                ),
            );
            t.act(
                log,
                report,
                &step.item.key,
                "comment step verdict stale",
                json!({"verdict_at": w.at, "angle": angle, "report_at": report_at}),
                || {
                    t.tracker
                        .comment(&step.item.key, &body)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                },
            );
        }
        Err(e) => t.unreadable(report, &step.item.key, format!("comments: {e}")),
    }
    if step.item.state.is_resolved() {
        t.act(
            log,
            report,
            &step.item.key,
            "status In Progress (verdict stale)",
            json!({"angle": angle}),
            || {
                t.tracker
                    .set_status(&step.item.key, Status::InProgress, None)
                    .map_err(|e| e.to_string())
            },
        );
    }
}

/// The consolidation step Done once its verdict was taken.
pub fn verdict_taken(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    c: &Candidate,
    steps: &[ReleaseStep],
    call: &str,
) {
    let Some(cons) = find(steps, &StepSpec::consolidation(&c.tag)) else {
        return;
    };
    if cons.item.state.is_resolved() {
        return;
    }
    t.act(
        log,
        report,
        &cons.item.key,
        "status Done (verdict taken)",
        json!({"verdict": call}),
        || {
            t.tracker
                .set_status(&cons.item.key, Status::Done, None)
                .map_err(|e| e.to_string())
        },
    );
}

/// Before the tag (the bridge alone checks it): the verdict taken names
/// exactly this candidate and says `go`, and every required angle passed.
/// `Err` says why nothing is tagged.
pub fn check_before_tag(
    c: &Candidate,
    offered: &[String],
    read: &Read,
    verdict_asked: bool,
) -> Result<(), String> {
    for angle in offered {
        match read.states.iter().find(|(a, _)| a == angle) {
            Some((_, AngleState::Merged)) => {}
            Some((_, s)) => {
                return Err(format!(
                    "the angle `{angle}` of {} has not passed ({})",
                    c.tag,
                    s.name()
                ));
            }
            None => return Err(format!("the angle `{angle}` of {} has no step", c.tag)),
        }
    }
    if !verdict_asked {
        return Ok(());
    }
    match &read.taken {
        Some(v) if v.candidate != c.tag => Err(format!(
            "the verdict taken names {}, not {}",
            v.candidate, c.tag
        )),
        Some(v) if v.call == verdict::Call::Go => Ok(()),
        Some(_) => Err(format!("the verdict on {} is not a go", c.tag)),
        None => Err(format!("no verdict on {} counts yet", c.tag)),
    }
}

/// The kinds of step the bridge creates today; the review and the release
/// note follow (ASDLC-RM8S, next lot).
pub const CREATED: [StepKind; 4] = [
    StepKind::Angle,
    StepKind::Review,
    StepKind::Consolidation,
    StepKind::ReleaseNote,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_tickets_record_reads_back_hidden_or_visible() {
        let r = NoteTickets {
            candidate: "v1.2.0-rc.2".into(),
            since: 42,
            tickets: vec!["#7".into(), "ABC-1".into(), "ABC-2".into()],
        };
        let hidden = format!("{}\nThe note stands.", note_tickets_marker(&r));
        assert_eq!(parse_note_tickets(&hidden), vec![r.clone()]);
        let visible = texts::visible_markers(&hidden);
        assert_ne!(visible, hidden);
        assert_eq!(parse_note_tickets(&visible), vec![r]);
        let none = NoteTickets {
            candidate: "v1.2.0-rc.1".into(),
            since: 0,
            tickets: Vec::new(),
        };
        assert_eq!(parse_note_tickets(&note_tickets_marker(&none)), vec![none]);
        assert!(parse_note_tickets("spl-asdlc:note-tickets candidate=x").is_empty());
    }

    #[test]
    fn the_rc_of_a_candidate_tag() {
        assert_eq!(rc_of("v1.2.0-rc.12"), 12);
        assert_eq!(rc_of("acme-v1.2.0-rc.3"), 3);
        assert_eq!(rc_of("v1.2.0"), 0);
    }
}
