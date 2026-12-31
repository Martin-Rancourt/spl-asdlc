//! The facts the bridge reads on GitHub, and the outcomes of its writes.
//!
//! These are plain data: judging them (green or not, approved or not, a
//! merge-back or not) is the `method` module's job.

use std::collections::BTreeSet;
use std::fmt;

use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// `owner/name` of a repository.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RepoSlug {
    pub owner: String,
    pub name: String,
}

impl RepoSlug {
    pub fn parse(s: &str) -> Option<RepoSlug> {
        let (owner, name) = s.trim().split_once('/')?;
        let ok = |p: &str| {
            !p.is_empty()
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        };
        (ok(owner) && ok(name)).then(|| RepoSlug {
            owner: owner.to_string(),
            name: name.to_string(),
        })
    }
}

impl fmt::Display for RepoSlug {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)
    }
}

/// An instant as GitHub reports it (RFC 3339).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(pub OffsetDateTime);

impl Timestamp {
    pub fn parse(s: &str) -> Option<Timestamp> {
        OffsetDateTime::parse(s, &Rfc3339).ok().map(Timestamp)
    }

    /// GitHub's "not started" placeholder (`0001-01-01T00:00:00Z`) reads as `None`.
    pub fn parse_started(s: &str) -> Option<Timestamp> {
        Timestamp::parse(s).filter(|t| t.0.year() > 1)
    }

    pub fn now() -> Timestamp {
        Timestamp(OffsetDateTime::now_utc())
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0.format(&Rfc3339) {
            Ok(s) => f.write_str(&s),
            Err(_) => write!(f, "{:?}", self.0),
        }
    }
}

/// One of the hourly quotas of the identity the bridge reads with, as
/// `/rate_limit` reports it: `core` (REST calls) or `graphql` (points).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quota {
    pub resource: String,
    pub limit: u64,
    pub remaining: u64,
    /// When `remaining` is back to `limit`.
    pub reset: Timestamp,
}

/// A read that did not return a trustworthy answer is never "nothing there".
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReadError {
    /// GitHub answered 404: the object does not exist (or is invisible to
    /// this identity, which GitHub reports the same way).
    #[error("{what}: not found")]
    NotFound { what: String },
    /// Anything else: an HTTP failure, a malformed answer, a cut list.
    #[error("{what} could not be read: {detail}")]
    Unreadable {
        what: String,
        status: Option<u16>,
        detail: String,
    },
}

impl ReadError {
    pub fn unreadable(what: impl Into<String>, detail: impl Into<String>) -> ReadError {
        ReadError::Unreadable {
            what: what.into(),
            status: None,
            detail: detail.into(),
        }
    }

    pub fn is_not_found(&self) -> bool {
        matches!(self, ReadError::NotFound { .. })
    }
}

pub type Read<T> = Result<T, ReadError>;

/// A write GitHub did not perform, or whose outcome is unknown: with no
/// status (the transport failed after sending) or a 5xx, GitHub may have
/// performed it; the caller re-reads before concluding (REQ-MERGE-058).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{what} refused{}: {detail}", status.map(|s| format!(" (HTTP {s})")).unwrap_or_default())]
pub struct WriteError {
    pub what: String,
    pub status: Option<u16>,
    pub detail: String,
}

pub type Write<T> = Result<T, WriteError>;

/// Who the bridge writes as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Identity {
    /// A GitHub App; writes appear as `<slug>[bot]`.
    App { slug: String, app_id: String },
    /// A personal token's user.
    User { login: String },
}

impl Identity {
    /// The login GitHub shows on what this identity writes.
    pub fn login(&self) -> String {
        match self {
            Identity::App { slug, .. } => format!("{slug}[bot]"),
            Identity::User { login } => login.clone(),
        }
    }
}

impl fmt::Display for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Identity::App { slug, app_id } => {
                write!(
                    f,
                    "GitHub App {slug} (id {app_id}), writing as {}",
                    self.login()
                )
            }
            Identity::User { login } => write!(f, "personal token of {login}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    pub login: String,
    pub is_bot: bool,
}

/// What a login is compared by: trimmed, case folded, and in the REST
/// spelling, the one the bridge reads every author in (an App is
/// `<slug>[bot]`; GraphQL's bare slug is normalised at read time). The one
/// alias is the `gh` CLI's `app/<slug>`, which is `<slug>[bot]`. A bare
/// login stays bare: it names a person (or a user account), never an App.
pub fn login_key(login: &str) -> String {
    let l = login.trim().to_ascii_lowercase();
    match l.strip_prefix("app/") {
        Some(slug) if slug.ends_with("[bot]") => slug.to_string(),
        Some(slug) if !slug.is_empty() => format!("{slug}[bot]"),
        _ => l,
    }
}

/// Whether a configured login and an author (as read, in the REST
/// spelling) are the same account: exact once both are in [`login_key`]
/// form, so `<slug>[bot]` or `app/<slug>` matches only the App and a bare
/// login only the account of that name, never an App (fail closed: a
/// person who registers an App's slug is not that App). Every match of a
/// review author against a configured list goes through here.
pub fn same_login(configured: &str, author: &str) -> bool {
    let (a, b) = (login_key(configured), login_key(author));
    !a.is_empty() && a == b
}

/// [`same_login`] for a list that can only name Apps
/// (`review.ticketless_authors`): there a
/// bare `<slug>` cannot mean a person, so it is the App `<slug>[bot]`. The
/// caller still refuses an author who is not an App.
pub fn same_app(configured: &str, author: &str) -> bool {
    let c = login_key(configured);
    let c = if c.is_empty() || c.ends_with("[bot]") {
        c
    } else {
        format!("{c}[bot]")
    };
    same_login(&c, author)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectType {
    Commit,
    Tag,
    Other,
}

/// A ref and the object it points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitRef {
    /// Short name: `release/2026-10-05-14-03-utc`, `acme-v1.2.3-rc.1`.
    pub name: String,
    pub sha: String,
    pub object_type: ObjectType,
}

/// An annotated tag object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnotatedTag {
    pub name: String,
    pub message: String,
    pub tagger_date: Option<Timestamp>,
    /// The object the tag points at (a commit for an RC tag).
    pub target_sha: String,
    pub target_type: ObjectType,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub sha: String,
    pub message: String,
    pub committer_date: Option<Timestamp>,
    pub parents: Vec<String>,
}

/// The sha of the last `(cherry picked from commit <sha>)` line of a commit
/// message, as `git cherry-pick -x` writes it.
pub fn picked_from(message: &str) -> Option<String> {
    message.lines().rev().find_map(|l| {
        let sha = l
            .trim()
            .strip_prefix("(cherry picked from commit ")?
            .strip_suffix(')')?;
        (sha.len() >= 7 && sha.chars().all(|c| c.is_ascii_hexdigit())).then(|| sha.to_string())
    })
}

impl Commit {
    pub fn subject(&self) -> &str {
        self.message.lines().next().unwrap_or("")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitSummary {
    pub sha: String,
    /// The first parent, even when outside the comparison. Only a root has none.
    pub first_parent: Option<String>,
    pub subject: String,
    /// The commit `git cherry-pick -x` copied, from the last
    /// `(cherry picked from commit <sha>)` line of the message: a patch's
    /// commit maps to the PR merged on the default branch through it. Text
    /// any author can write: the release mapping reads it on a patch cycle's
    /// commits only, and only for a merge on the default branch outside the
    /// range (ASDLC-SK34).
    pub picked_from: Option<String>,
    /// The committer date; `None` when GitHub did not give it.
    pub committed_at: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareStatus {
    /// `head` contains `base` and more.
    Ahead,
    /// `base` contains `head` and more.
    Behind,
    Identical,
    Diverged,
}

/// GitHub's compare lists at most this many files: a list this long may
/// be cut (ASDLC-P3U7).
pub const COMPARE_FILES_CAP: usize = 300;

/// `base...head` as GitHub's compare answers it: its commits complete or
/// refused, its file list complete or marked cut.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparison {
    pub status: CompareStatus,
    pub ahead_by: u64,
    pub behind_by: u64,
    /// Commits of `base..head`, oldest first.
    pub commits: Vec<CommitSummary>,
    /// Files changed between the merge base and `head`: every one, unless
    /// `files_cut`.
    pub files: Vec<String>,
    /// GitHub cut the file list at [`COMPARE_FILES_CAP`]: `files` holds
    /// the first ones only, and the diff may have more. A reader that needs
    /// every path counts a cut list as touching every path it looks for
    /// (rules G7CK, X4PV).
    pub files_cut: bool,
    /// The committer date of `base`'s commit; `None` when GitHub did not
    /// give it.
    pub base_committed_at: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrState {
    Open,
    Closed,
    Merged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mergeable {
    Mergeable,
    Conflicting,
    Unknown,
}

/// One entry of a commit's check rollup: a check run or a commit status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckEntry {
    pub kind: CheckKind,
    /// Check-run name or status context.
    pub name: String,
    /// Workflow of a check run, when it belongs to one.
    pub workflow: Option<String>,
    /// Check-run status (`QUEUED`, `IN_PROGRESS`, `COMPLETED`, …).
    pub status: Option<String>,
    /// Check-run conclusion, or commit-status state.
    pub conclusion: Option<String>,
    pub started_at: Option<Timestamp>,
    pub details_url: Option<String>,
}

/// A check run as the checks API lists it for a commit
/// (`commits/{sha}/check-runs`): what the bridge needs to update its own.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CheckRunInfo {
    pub id: u64,
    pub name: String,
    /// The slug of the App that created it (`github-actions` for a
    /// workflow's job).
    pub app: Option<String>,
    /// Lowercase, as the REST API gives it (`success`, `failure`, …).
    pub conclusion: Option<String>,
    /// The creator's own reference: the bridge writes the verdict's key
    /// there, to know whether the run still says the right thing.
    pub external_id: Option<String>,
}

/// A completed check run the bridge publishes on a commit.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NewCheckRun {
    pub name: String,
    pub head_sha: String,
    /// `success` or `failure`.
    pub conclusion: String,
    pub external_id: String,
    pub title: String,
    /// Markdown.
    pub summary: String,
    pub details_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckKind {
    Run,
    Status,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    /// GitHub's id of the review (REST `id`, GraphQL `databaseId`): what a
    /// dismissal names. `None` when GitHub did not give it.
    pub id: Option<u64>,
    pub author: Option<String>,
    /// The review's own text (an angle names its sub-item there).
    pub body: String,
    /// `APPROVED`, `CHANGES_REQUESTED`, `COMMENTED`, `DISMISSED`, `PENDING`.
    pub state: String,
    pub commit_sha: Option<String>,
    pub submitted_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewThread {
    pub resolved: bool,
    pub outdated: bool,
    pub path: Option<String>,
}

/// A pull request with everything a tick judges it on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequest {
    pub number: u64,
    pub url: String,
    pub title: String,
    pub body: String,
    pub state: PrState,
    pub draft: bool,
    pub author: Option<Actor>,
    pub base_ref: String,
    /// Empty when GitHub did not say (treated as a merge-back by the method).
    pub head_ref: String,
    /// The head branch lives in another repository (a fork). Unknown reads
    /// as true: the bridge never deletes a branch it cannot place.
    pub cross_repository: bool,
    pub head_sha: String,
    pub labels: Vec<String>,
    pub mergeable: Mergeable,
    /// `mergeStateStatus`: `CLEAN`, `BEHIND`, `DIRTY`, `BLOCKED`, `UNSTABLE`, …
    pub merge_state: String,
    pub additions: u64,
    pub deletions: u64,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
    pub merged_at: Option<Timestamp>,
    pub merged_by: Option<Actor>,
    pub merge_commit_sha: Option<String>,
    /// Check rollup of the head commit.
    pub checks: Vec<CheckEntry>,
    pub reviews: Vec<Review>,
    pub threads: Vec<ReviewThread>,
    /// Nested lists GitHub cut (checks, reviews, threads, labels); a judgement
    /// that depends on one of them must read it as unreadable.
    pub truncated: Vec<String>,
}

/// A row of the PR list: what the GitHub sync orders and checkpoints on,
/// before it reads the PR itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRow {
    pub number: u64,
    /// The update time the list gave: a PR updated after the list was read
    /// is read with a later one, and listed again by the next pass.
    pub updated_at: Option<Timestamp>,
}

/// A PR GitHub associates with a commit (`commits/{sha}/pulls`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CommitPull {
    pub number: u64,
    pub url: String,
    pub title: String,
    pub body: String,
    pub merged_at: Option<Timestamp>,
    pub merge_commit_sha: Option<String>,
    pub base_ref: String,
    pub head_ref: String,
}

/// Required status checks of a branch, from classic protection and rulesets.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RequiredChecks {
    pub contexts: BTreeSet<String>,
    /// "Require branches to be up to date before merging".
    pub strict: bool,
}

/// A ruleset that applies to a repository (its own or an organisation's),
/// as GitHub returns it by id. Its bypass list is read as far as the token
/// may: an App's token sees it empty without admin rights, but GitHub tells
/// that token whether it may bypass the ruleset (`current_user_can_bypass`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ruleset {
    pub id: u64,
    pub name: String,
    /// `branch`, `tag` or `push`.
    pub target: String,
    /// `active`, `evaluate` or `disabled`; only `active` enforces anything.
    pub enforcement: String,
    /// `conditions.ref_name.include`: fnmatch patterns on full refs
    /// (`refs/heads/…`, `refs/tags/…`), `~DEFAULT_BRANCH` or `~ALL`.
    pub include: Vec<String>,
    /// `conditions.ref_name.exclude`, the same syntax.
    pub exclude: Vec<String>,
    /// The type of each rule (`deletion`, `update`, `required_status_checks`, …).
    pub rules: BTreeSet<String>,
    /// The contexts its `required_status_checks` rules require.
    pub required_checks: BTreeSet<String>,
    /// `current_user_can_bypass`: whether the identity that read the ruleset
    /// may bypass it (`always`, `pull_requests_only`, `exempt`, `never`);
    /// `None` when GitHub did not say.
    pub current_user_can_bypass: Option<String>,
    /// `bypass_actors`, empty when the token may not read them.
    pub bypass_actors: Vec<BypassActor>,
}

/// One entry of a ruleset's bypass list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BypassActor {
    /// `Integration` (a GitHub App), `RepositoryRole`, `Team`,
    /// `OrganizationAdmin` or `DeployKey`.
    pub actor_type: String,
    /// The App's id for an `Integration`; `None` when GitHub gives none.
    pub actor_id: Option<u64>,
    /// `always`, `pull_request` or `exempt`.
    pub bypass_mode: String,
}

impl Ruleset {
    pub fn is_active(&self) -> bool {
        self.enforcement == "active"
    }
}

/// A repository variable of GitHub Actions (REST `actions/variables`): the
/// bridge reads its pause switch there (`SPL_ASDLC_PAUSED`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variable {
    pub name: String,
    pub value: String,
    /// When it was last set, as GitHub says it; `None` when it did not.
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// GitHub's id of the release, by which it is deleted (a retraction).
    pub id: u64,
    pub tag: String,
    pub url: String,
    pub body: String,
    pub draft: bool,
    pub prerelease: bool,
    pub published_at: Option<Timestamp>,
    /// Who created the release: the bridge's App on its GO, or a person
    /// (spec 09); `None` when GitHub did not say.
    pub author: Option<Actor>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowRun {
    pub id: u64,
    pub head_sha: String,
    pub head_branch: String,
    pub event: String,
    /// The run's name as GitHub shows it (`display_title`): the caller's
    /// `run-name` when it sets one, else the workflow's name for a dispatch.
    /// The only field of a run that can carry a dispatch's inputs.
    pub display_title: String,
    pub status: String,
    /// `None` while the run has not concluded.
    pub conclusion: Option<String>,
    /// The attempt the status and conclusion are of (`run_attempt`): 1, or
    /// more once the run was rerun.
    pub attempt: u64,
    pub url: String,
    pub created_at: Option<Timestamp>,
    /// When GitHub last changed the run (`updated_at`): for a completed
    /// run, when its latest attempt completed.
    pub updated_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub name: String,
    pub conclusion: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artifact {
    pub id: u64,
    pub name: String,
    pub expired: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub id: u64,
    pub author: Option<Actor>,
    pub body: String,
    pub created_at: Option<Timestamp>,
    pub url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeMethod {
    Squash,
    Merge,
}

impl MergeMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            MergeMethod::Squash => "squash",
            MergeMethod::Merge => "merge",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picked_from_reads_the_last_cherry_pick_line() {
        let m = "fix: a (#7)\n\nbody\n\n(cherry picked from commit 0123abcd)\n(cherry picked from commit 89ef4567aa)\n";
        assert_eq!(picked_from(m).as_deref(), Some("89ef4567aa"));
        assert_eq!(picked_from("fix: a (#7)"), None);
        assert_eq!(picked_from("(cherry picked from commit not-a-sha)"), None);
    }

    /// The login REST and the UI show for an App.
    fn bot(slug: &str) -> String {
        format!("{slug}[bot]")
    }

    // Authors are compared as read: an App in the REST spelling (`bot()`),
    // a person bare.

    #[test]
    fn a_configured_app_matches_the_app_and_never_a_person_of_its_name() {
        for configured in [
            bot("coord-app"),
            bot("Coord-App"),
            "app/coord-app".to_string(),
            "APP/Coord-App".to_string(),
            format!("app/{}", bot("coord-app")),
            format!(" {} ", bot("coord-app")),
        ] {
            assert!(same_login(&configured, &bot("coord-app")), "{configured}");
            assert!(same_login(&configured, &bot("COORD-APP")), "{configured}");
            assert!(
                !same_login(&configured, "coord-app"),
                "{configured}: a person who took the App's slug is not the App"
            );
        }
    }

    #[test]
    fn a_bare_login_is_a_person_and_never_an_app() {
        assert!(same_login("coord", "coord"));
        assert!(same_login("Coord", "COORD"), "logins fold case");
        assert!(
            !same_login("coord", &bot("coord")),
            "a bare login never matches an App"
        );
    }

    #[test]
    fn other_logins_stay_other() {
        assert!(!same_login(&bot("coord-app"), &bot("coord-app-2")));
        assert!(!same_login("coord", "coord-2"));
        assert!(!same_login("", ""), "an empty login names nobody");
        assert!(!same_login("app/", &bot("")));
        assert_eq!(login_key("app/Coord-App"), bot("coord-app"));
        assert_eq!(login_key(" Coord "), "coord");
    }

    #[test]
    fn a_list_of_apps_reads_a_bare_slug_as_the_app() {
        for configured in [
            "dependabot".to_string(),
            bot("Dependabot"),
            "app/dependabot".to_string(),
        ] {
            assert!(same_app(&configured, &bot("dependabot")), "{configured}");
            assert!(!same_app(&configured, "dependabot"), "{configured}");
        }
        assert!(!same_app("", &bot("")));
    }
}
