//! PR review judgements (`docs/reference/04-pr-review.md`, REQ-MERGE-003..005,
//! 016, 044..055): which PRs the merge pass leaves alone, which angles a
//! review round gets, what holds a PR whatever its approval, whether the
//! coordinator's approval qualifies, and whether the branch is up to date.

use super::glob;
use super::vocabulary::{ANGLE_LABEL_PREFIX, angle_label};
use crate::config;
use crate::github::{Mergeable, PullRequest, Review, login_key, same_login};

/// Head prefixes of the release machinery.
pub const MERGE_BACK_RESOLUTION_PREFIX: &str = "chore/merge-back-";
pub const ANGLE_BRANCH_PREFIX: &str = "qa/";

/// Why the merge pass never touches this PR, if it does not (spec 04 §8):
/// the release machinery is governed by the release cycle. Decided on the
/// head branch, never the base: a PR based on a release branch is an
/// ordinary PR (a hotfix). An unreadable head is treated as a merge-back.
pub fn excluded_from_merge_pass(pr: &PullRequest, branch_prefix: &str) -> Option<&'static str> {
    let head = pr.head_ref.trim();
    if head.is_empty() {
        return Some(
            "the head branch could not be read — refusing to squash what may be a merge back",
        );
    }
    if head.starts_with(MERGE_BACK_RESOLUTION_PREFIX) {
        return Some(
            "resolution of a blocked merge back — the release close merges it, as a merge commit, never squashed",
        );
    }
    if head.starts_with(branch_prefix) {
        return Some(
            "merge back of a release branch — the release close merges it, as a merge commit",
        );
    }
    if head.starts_with(ANGLE_BRANCH_PREFIX) && pr.base_ref.starts_with(branch_prefix) {
        return Some("angle PR of a release QA — the release cycle merges it");
    }
    None
}

/// Whether a merge into `base` counts toward its ticket (spec 04 §10): only
/// a merge into the default branch or a release branch, the bases that the
/// review and the required checks guard. A PR merged into any other branch,
/// which anyone with push can create and merge into unreviewed, moves no
/// ticket and leaves no merge record.
pub fn merge_counts(base: &str, default_branch: &str, release_prefix: &str) -> bool {
    let base = base.trim();
    !base.is_empty()
        && (base == default_branch.trim()
            || (!release_prefix.is_empty() && base.starts_with(release_prefix)))
}

/// Where a PR stands against its base (REQ-MERGE-016).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchState {
    Current,
    Behind,
    Conflicting,
}

/// Conflicting when GitHub says so either way; behind when `BEHIND`;
/// anything else (`CLEAN`, `BLOCKED`, `UNSTABLE`, `UNKNOWN`, …) is current:
/// the merge is pinned to the head and GitHub enforces the rest.
pub fn branch_state(pr: &PullRequest) -> BranchState {
    let state = pr.merge_state.to_ascii_uppercase();
    if pr.mergeable == Mergeable::Conflicting || state == "DIRTY" {
        BranchState::Conflicting
    } else if state == "BEHIND" {
        BranchState::Behind
    } else {
        BranchState::Current
    }
}

/// The facts a review round is planned from.
#[derive(Debug, Clone)]
pub struct ReviewFacts<'a> {
    /// The labels of the PR's ticket: an `angle/<key>` among them asks for
    /// that angle by hand.
    pub labels: &'a [String],
    /// `None` when the file list could not be read.
    pub changed_paths: Option<&'a [String]>,
    pub additions: u64,
    pub deletions: u64,
    /// A required check that was skipped or neutral.
    pub skipped_required: Option<&'a str>,
}

/// What a review round is: its angles, why they were chosen, and what
/// holds the merge whatever the approval says.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReviewPlan {
    /// The angles the ticket's labels ask for first, then the ones the
    /// triggers add (the paths an angle carries, the size), each once.
    pub angles: Vec<String>,
    /// Every trigger that matched, in order of certainty.
    pub reasons: Vec<String>,
    /// Holds no approval lifts: the diff could not be read, a required
    /// check was skipped.
    pub holds: Vec<String>,
    /// The diff was read, so every path trigger ran: the angles are all the
    /// current configuration gives the PR, and an angle missing from them is
    /// one it no longer asks for (spec 04 §11).
    pub diff_read: bool,
}

fn push_unique(list: &mut Vec<String>, item: &str) {
    if !list.iter().any(|a| a == item) {
        list.push(item.to_string());
    }
}

/// Whether the labels carry `angle/<key>` (labels compare trimmed and
/// without case, as the trackers compare them).
fn labelled(labels: &[String], key: &str) -> bool {
    let label = angle_label(key);
    labels.iter().any(|l| l.trim().eq_ignore_ascii_case(&label))
}

/// The ticket's `angle/<key>` labels whose key names no configured review
/// angle: reported once on the ticket, they ask for nothing (spec 04 §3).
pub fn unknown_angle_labels(labels: &[String], review: &config::Review) -> Vec<String> {
    let mut unknown = Vec::new();
    for l in labels {
        let label = l.trim();
        let Some((prefix, key)) = label.split_at_checked(ANGLE_LABEL_PREFIX.len()) else {
            continue;
        };
        if prefix.eq_ignore_ascii_case(ANGLE_LABEL_PREFIX)
            && !review
                .angles
                .iter()
                .any(|a| a.key.eq_ignore_ascii_case(key))
        {
            push_unique(&mut unknown, label);
        }
    }
    unknown
}

/// Plan a review round (REQ-MERGE-044..052 as the target defines them). An
/// angle applies when the ticket carries its label (asked by hand) or when
/// the PR touches its paths; an angle with no paths applies only by hand.
pub fn plan(facts: &ReviewFacts<'_>, review: &config::Review) -> ReviewPlan {
    let mut plan = ReviewPlan::default();
    for a in review
        .angles
        .iter()
        .filter(|a| labelled(facts.labels, &a.key))
    {
        plan.reasons.push(format!(
            "its ticket asks for the `{}` angle (`{}`)",
            a.key,
            angle_label(&a.key)
        ));
        push_unique(&mut plan.angles, &a.key);
    }
    // A file list that names nothing while the PR changes lines is two reads
    // that contradict each other: not an answer.
    let paths = match facts.changed_paths {
        Some(p) if p.is_empty() && facts.additions + facts.deletions > 0 => None,
        other => other,
    };
    match paths {
        None => {
            let reason = "the diff could not be read, so the angles' paths could not be matched";
            plan.reasons.push(reason.to_string());
            plan.holds.push(reason.to_string());
            // Fail closed: whether an angle's paths are touched is unknown,
            // so every angle on paths is in the round; the hold keeps the PR
            // waiting until the diff is read.
            for a in review.angles.iter().filter(|a| !a.paths.is_empty()) {
                push_unique(&mut plan.angles, &a.key);
            }
        }
        Some(paths) => {
            plan.diff_read = true;
            for a in review.angles.iter().filter(|a| !a.paths.is_empty()) {
                let hits = glob::hits(paths, &a.paths);
                if hits.is_empty() {
                    continue;
                }
                let shown = hits
                    .iter()
                    .take(5)
                    .map(|p| format!("`{p}`"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let more = hits.len().saturating_sub(5);
                plan.reasons.push(if more > 0 {
                    format!(
                        "it touches the paths of the `{}` angle: {shown} (+{more} more)",
                        a.key
                    )
                } else {
                    format!("it touches the paths of the `{}` angle: {shown}", a.key)
                });
                push_unique(&mut plan.angles, &a.key);
            }
        }
    }
    if let Some(check) = facts.skipped_required {
        let reason =
            format!("the required check `{check}` was skipped, so green does not mean tested");
        plan.reasons.push(reason.clone());
        plan.holds.push(reason);
    }
    let size = facts.additions + facts.deletions;
    let threshold = u64::from(review.diff_size_extra_angle);
    if threshold > 0 && size > threshold {
        plan.reasons.push(format!(
            "it changes {size} lines, over the {threshold}-line review threshold"
        ));
        if let Some(angle) = &review.diff_size_angle {
            push_unique(&mut plan.angles, angle);
        }
    }
    plan
}

impl ReviewPlan {
    /// No angle for this PR: no round, no approval; it merges on its CI and
    /// the other merge conditions (spec 04 §11).
    pub fn unreviewed(&self) -> bool {
        self.angles.is_empty()
    }
}

/// Where the approvals of a PR stand at its head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Approval {
    /// An approver approved the current head.
    Qualified {
        by: String,
    },
    /// A configured login's latest stateful review asks for changes.
    ChangesRequested {
        by: String,
    },
    /// The latest approval is on an older head.
    Stale {
        by: String,
        sha: String,
    },
    Missing,
    /// GitHub cut the review list: a later request for changes may hide.
    Unreadable,
}

/// The approval of a PR at its head; unreadable when its reviews were cut.
pub fn pr_approval(pr: &PullRequest, approvers: &[String]) -> Approval {
    if pr.truncated.iter().any(|t| t == "reviews") {
        return Approval::Unreadable;
    }
    approval(&pr.reviews, approvers, &pr.head_sha)
}

/// The approval state among `approvers` (REQ-MERGE-055, as the owner
/// decided it): per login, only the latest `APPROVED` or `CHANGES_REQUESTED`
/// counts — a `COMMENTED` review never cancels an approval; a standing
/// `CHANGES_REQUESTED` of any approver blocks; an approval qualifies only on
/// the current head. Logins compare as [`same_login`] does (exact but for
/// case: a configured App never matches a person of its name, a bare login
/// never an App); reviews are oldest first.
pub fn approval(reviews: &[Review], approvers: &[String], head_sha: &str) -> Approval {
    let approver = |login: &str| approvers.iter().any(|a| same_login(a, login));
    let mut stale = None;
    let mut qualified = None;
    for r in latest_stateful(reviews) {
        let login = r.author.clone().unwrap_or_default();
        if !approver(&login) {
            continue;
        }
        if r.state.eq_ignore_ascii_case("CHANGES_REQUESTED") {
            return Approval::ChangesRequested { by: login };
        }
        if r.commit_sha.as_deref() == Some(head_sha) {
            qualified = Some(login);
        } else {
            stale = Some((login, r.commit_sha.clone().unwrap_or_default()));
        }
    }
    match (qualified, stale) {
        (Some(by), _) => Approval::Qualified { by },
        (None, Some((by, sha))) => Approval::Stale { by, sha },
        (None, None) => Approval::Missing,
    }
}

/// The latest `APPROVED` or `CHANGES_REQUESTED` review of each login (case
/// folded; an App and a person of its name are two reviewers), in the order
/// the logins first reviewed. Reviews are oldest first.
pub fn latest_stateful(reviews: &[Review]) -> Vec<&Review> {
    let mut latest: Vec<(String, &Review)> = Vec::new();
    for r in reviews {
        let Some(login) = r.author.as_deref().filter(|l| !l.is_empty()) else {
            continue;
        };
        let state = r.state.to_ascii_uppercase();
        if state != "APPROVED" && state != "CHANGES_REQUESTED" {
            continue;
        }
        let key = login_key(login);
        match latest.iter_mut().find(|(k, _)| *k == key) {
            Some(entry) => entry.1 = r,
            None => latest.push((key, r)),
        }
    }
    latest.into_iter().map(|(_, r)| r).collect()
}

/// Who approves the head as it stands, counted or not: the logins whose
/// latest stateful review approves `head_sha`, as GitHub spelt them (what a
/// PR that waits for its approval reports).
pub fn approvals_at_head<'a>(reviews: &'a [Review], head_sha: &str) -> Vec<&'a str> {
    latest_stateful(reviews)
        .into_iter()
        .filter(|r| {
            r.state.eq_ignore_ascii_case("APPROVED") && r.commit_sha.as_deref() == Some(head_sha)
        })
        .filter_map(|r| r.author.as_deref())
        .collect()
}

/// A standing request for changes from one of `approvers` on the current
/// head, and whose: the PR stays with its implementer until the head moves.
pub fn changes_requested_at_head(pr: &PullRequest, approvers: &[String]) -> Option<String> {
    latest_stateful(&pr.reviews).into_iter().find_map(|r| {
        let login = r.author.as_deref()?;
        (approvers.iter().any(|a| same_login(a, login))
            && r.state.eq_ignore_ascii_case("CHANGES_REQUESTED")
            && r.commit_sha.as_deref() == Some(pr.head_sha.as_str()))
        .then(|| login.to_string())
    })
}

/// The approvers whose request for changes an angle review of their own
/// withdrew (spec 04 §6), as GitHub spelt them: the login's latest stateful
/// review asks for changes on an older head than `head_sha`, and a
/// `COMMENTED` review it submitted after that request names one of
/// `angle_keys`, the angle sub-items of the PR's current round. An angle
/// comments when it finds no blocker (`docs/agents/review-pr.md` step 6), so
/// that review is the login's current word; GitHub keeps the request standing
/// all the same, as a `COMMENTED` review never clears it. A request at the
/// head is never withdrawn: it is the implementer's turn.
pub fn withdrawn_requests<'a>(
    reviews: &'a [Review],
    approvers: &[String],
    head_sha: &str,
    angle_keys: &[String],
) -> Vec<&'a str> {
    if angle_keys.is_empty() {
        return Vec::new();
    }
    latest_stateful(reviews)
        .into_iter()
        .filter(|r| {
            r.state.eq_ignore_ascii_case("CHANGES_REQUESTED")
                && r.commit_sha.as_deref() != Some(head_sha)
        })
        .filter_map(|r| {
            let login = r.author.as_deref()?;
            if !approvers.iter().any(|a| same_login(a, login)) {
                return None;
            }
            let at = reviews.iter().position(|o| std::ptr::eq(o, r))?;
            let key = login_key(login);
            reviews[at + 1..]
                .iter()
                .any(|o| {
                    o.state.eq_ignore_ascii_case("COMMENTED")
                        && o.author.as_deref().is_some_and(|a| login_key(a) == key)
                        && angle_keys.iter().any(|k| names_key(&o.body, k))
                })
                .then_some(login)
        })
        .collect()
}

/// Whether `text` names the item `key`, without regard to case, the key not
/// part of a longer word or id (`ABC-1` is not named by `ABC-12`).
fn names_key(text: &str, key: &str) -> bool {
    let key = key.trim();
    if key.is_empty() {
        return false;
    }
    let hay = text.to_ascii_lowercase();
    let needle = key.to_ascii_lowercase();
    let bytes = hay.as_bytes();
    let word = |i: usize| bytes.get(i).is_some_and(|b| b.is_ascii_alphanumeric());
    hay.match_indices(&needle).any(|(at, m)| {
        (at == 0 || !word(at - 1))
            && !word(at + m.len())
            && !(bytes.get(at + m.len()) == Some(&b'-') && word(at + m.len() + 1))
    })
}

/// A request for changes standing from a reviewer outside the approvers
/// (an angle's reviewer, a passer-by): GitHub keeps it blocking the merge,
/// whatever the head, until it is dismissed or its author reviews again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandingChanges<'a> {
    /// As GitHub spelt it.
    pub login: &'a str,
    /// An App (`<slug>[bot]` once normalised, [`login_key`]): the bridge may
    /// dismiss its review under a coordinator's approval at the head; a
    /// person's, never.
    pub app: bool,
    /// Every `CHANGES_REQUESTED` review of that login still standing (not
    /// dismissed), oldest first.
    pub reviews: Vec<&'a Review>,
}

/// The requests for changes standing besides the approvers' own, which
/// [`approval`] already weighs: one per login whose latest stateful review
/// asks for changes, at any head, in the order the logins first reviewed.
pub fn standing_changes_requested<'a>(
    reviews: &'a [Review],
    approvers: &[String],
) -> Vec<StandingChanges<'a>> {
    latest_stateful(reviews)
        .into_iter()
        .filter(|r| r.state.eq_ignore_ascii_case("CHANGES_REQUESTED"))
        .filter_map(|r| {
            let login = r.author.as_deref()?;
            if approvers.iter().any(|a| same_login(a, login)) {
                return None;
            }
            let key = login_key(login);
            Some(StandingChanges {
                login,
                app: key.ends_with("[bot]"),
                reviews: reviews
                    .iter()
                    .filter(|o| {
                        o.state.eq_ignore_ascii_case("CHANGES_REQUESTED")
                            && o.author.as_deref().is_some_and(|a| login_key(a) == key)
                    })
                    .collect(),
            })
        })
        .collect()
}

/// Review threads still open on the PR; `None` when GitHub cut the list
/// (an unresolved thread may hide in what was not read).
pub fn unresolved_threads(pr: &PullRequest) -> Option<usize> {
    if pr.truncated.iter().any(|t| t == "reviewThreads") {
        return None;
    }
    Some(pr.threads.iter().filter(|t| !t.resolved).count())
}

#[cfg(test)]
mod tests;
