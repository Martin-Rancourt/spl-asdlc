//! The tracker behind an interface (`docs/reference/00-overview.md` invariant 8,
//! `07-the-bridge.md`, REQ-REL-098): read an item and its contract, set a
//! status by canonical name, comment, label, relate, link a PR, find by PR
//! URL, create the bridge's items, archive what a closed cycle resolved.
//! Nothing else. Every text is English.
//!
//! Reads distinguish "not found" from "could not read"; writes say whether
//! the tracker refused. The method speaks canonical statuses. A tracker names
//! them exactly so; an adapter that uses backend-specific IDs maps those IDs
//! internally.

pub mod conformance;
pub mod fake;
pub mod linear;
pub mod livela;
pub mod steps;

pub use steps::{AuthorKind, NewStep, ReleaseStep, StepKind, StepSpec, StepWrite};

use std::fmt;

use crate::method::vocabulary::{ItemState, Status};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TrackerError {
    #[error("{what}: not found")]
    NotFound { what: String },
    #[error("{what} could not be read: {detail}")]
    Unreadable { what: String, detail: String },
    #[error("{what} refused: {detail}")]
    Refused { what: String, detail: String },
}

impl TrackerError {
    pub fn unreadable(what: impl Into<String>, detail: impl Into<String>) -> TrackerError {
        TrackerError::Unreadable {
            what: what.into(),
            detail: detail.into(),
        }
    }

    pub fn refused(what: impl Into<String>, detail: impl Into<String>) -> TrackerError {
        TrackerError::Refused {
            what: what.into(),
            detail: detail.into(),
        }
    }

    pub fn is_not_found(&self) -> bool {
        matches!(self, TrackerError::NotFound { .. })
    }
}

pub type TResult<T> = Result<T, TrackerError>;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct User {
    pub id: String,
    pub name: String,
}

impl fmt::Display for User {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

/// An item as the method reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// The backend's internal id.
    pub id: String,
    /// The identifier people use (`ABC-12`).
    pub key: String,
    pub title: String,
    pub description: String,
    pub url: String,
    pub state: ItemState,
    pub labels: Vec<String>,
    pub assignee: Option<User>,
    /// Identifier of the parent item.
    pub parent: Option<String>,
    /// Out of the tracker's open items, still readable: never written to
    /// again by the bridge.
    pub archived: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelationKind {
    /// `a blocks b`: `b` waits on `a`.
    Blocks,
    /// `a blocks b` through its implementation: `b` waits on `a` until `a`
    /// is merged (To Deploy or later), not until its release. Only on a
    /// tracker that keeps such blocks ([`Tracker::implementation_blocks`]).
    BlocksImplementation,
    Related,
    Duplicate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relation {
    pub id: String,
    pub other: String,
}

/// An item's relations, both directions, and whether a page was cut.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Relations {
    /// Items this one blocks.
    pub blocks: Vec<Relation>,
    /// Items that block this one.
    pub blocked_by: Vec<Relation>,
    /// Items that block this one through their implementation only
    /// ([`RelationKind::BlocksImplementation`]): never a blocker of a
    /// release.
    pub blocked_by_implementation: Vec<Relation>,
    pub related: Vec<Relation>,
    /// Items linked by `duplicate`, in either direction.
    pub duplicates: Vec<Relation>,
    /// A relation list was cut by pagination: the answer is partial.
    pub cut: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub id: String,
    pub author: Option<User>,
    /// Written by the bridge's own tracker identity: the only comments whose
    /// markers the bridge trusts.
    pub by_bridge: bool,
    /// Written by a person, as the tracker says (its author is a human, not
    /// an agent, an app or an integration); `false` when the tracker cannot
    /// tell. A verdict given in the tracker counts only from a person
    /// (`crate::tick::tracker_verdict`).
    pub by_person: bool,
    pub body: String,
}

/// A decision request on an item: a question a person answers in the
/// tracker's decisions queue (`Tracker::request_decision`). While it is
/// open, the item waits for that answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub id: String,
    pub question: String,
    /// Raised by the bridge's own tracker identity: the only requests whose
    /// markers the bridge trusts, and the only ones it withdraws.
    pub by_bridge: bool,
    /// The answer, once a person gave it.
    pub answer: Option<String>,
    /// Withdrawn by the participant that raised it.
    pub withdrawn: bool,
}

impl Decision {
    /// Neither answered nor withdrawn.
    pub fn is_open(&self) -> bool {
        self.answer.is_none() && !self.withdrawn
    }
}

/// The canonical priority of an item the bridge creates; the adapter maps
/// it to the tracker's own scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    Urgent,
    High,
    Normal,
    Low,
}

impl Priority {
    /// The level on the common 1 (urgent) … 4 (low) scale, Linear's and
    /// Livela's.
    pub fn level(self) -> u8 {
        match self {
            Priority::Urgent => 1,
            Priority::High => 2,
            Priority::Normal => 3,
            Priority::Low => 4,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Priority::Urgent => "urgent",
            Priority::High => "high",
            Priority::Normal => "normal",
            Priority::Low => "low",
        }
    }
}

impl fmt::Display for Priority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The code of a held PR, before its missing parts.
const HELD: &str = "open:held";
/// The sentence of a held PR, before its missing parts.
const HELD_SENTENCE: &str = "Open, held by its ticket's contract";

/// Where a PR linked to an item stands, as the GitHub sync records it on
/// the item (`crate::sync`): the bridge itself never reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrStatus {
    Draft,
    /// Open and ready, with the rollup of its head's checks.
    Open(Checks),
    /// Open and ready, held by the bridge because its ticket's contract is
    /// incomplete, with what is missing in `contract::Verdict`'s words
    /// (never shown as passing, whatever its checks say).
    Held(Vec<String>),
    /// Merged, in no release tag yet.
    Merged,
    /// Merged, and its merge commit is in this release tag.
    Released(String),
    /// Closed without merge.
    Closed,
}

/// The rollup of a PR head's checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Checks {
    /// No check reported.
    None,
    Pending,
    Failing,
    Passing,
}

impl PrStatus {
    /// The value a tracker stores: `draft`, `open`, `open:pending`,
    /// `open:failing`, `open:passing`, `open:held:<missing>` (the missing
    /// parts one per line), `merged`, `released:<tag>`, `closed`.
    pub fn code(&self) -> String {
        match self {
            PrStatus::Draft => "draft".into(),
            PrStatus::Open(Checks::None) => "open".into(),
            PrStatus::Open(Checks::Pending) => "open:pending".into(),
            PrStatus::Open(Checks::Failing) => "open:failing".into(),
            PrStatus::Open(Checks::Passing) => "open:passing".into(),
            PrStatus::Held(missing) if missing.is_empty() => HELD.into(),
            PrStatus::Held(missing) => format!("{HELD}:{}", missing.join("\n")),
            PrStatus::Merged => "merged".into(),
            PrStatus::Released(tag) => format!("released:{tag}"),
            PrStatus::Closed => "closed".into(),
        }
    }

    /// The status of a stored value; `None` for a value of no known shape.
    pub fn parse(code: &str) -> Option<PrStatus> {
        Some(match code {
            "draft" => PrStatus::Draft,
            "open" => PrStatus::Open(Checks::None),
            "open:pending" => PrStatus::Open(Checks::Pending),
            "open:failing" => PrStatus::Open(Checks::Failing),
            "open:passing" => PrStatus::Open(Checks::Passing),
            "merged" => PrStatus::Merged,
            "closed" => PrStatus::Closed,
            HELD => PrStatus::Held(Vec::new()),
            other if other.starts_with("open:held:") => PrStatus::Held(
                other["open:held:".len()..]
                    .split('\n')
                    .filter(|m| !m.is_empty())
                    .map(str::to_string)
                    .collect(),
            ),
            other => PrStatus::Released(
                other
                    .strip_prefix("released:")
                    .filter(|t| !t.is_empty())?
                    .to_string(),
            ),
        })
    }
}

impl PrStatus {
    /// The status a sentence of [`PrStatus`]'s `Display` names; `None` for
    /// any other text (a subtitle another tool wrote).
    pub fn from_sentence(text: &str) -> Option<PrStatus> {
        if let Some(tag) = text.strip_prefix("Released in ").filter(|t| !t.is_empty()) {
            return Some(PrStatus::Released(tag.to_string()));
        }
        if text == HELD_SENTENCE {
            return Some(PrStatus::Held(Vec::new()));
        }
        if let Some(missing) = text
            .strip_prefix(HELD_SENTENCE)
            .and_then(|m| m.strip_prefix(": "))
        {
            return Some(PrStatus::Held(
                missing.split("; ").map(str::to_string).collect(),
            ));
        }
        [
            PrStatus::Draft,
            PrStatus::Open(Checks::None),
            PrStatus::Open(Checks::Pending),
            PrStatus::Open(Checks::Failing),
            PrStatus::Open(Checks::Passing),
            PrStatus::Merged,
            PrStatus::Closed,
        ]
        .into_iter()
        .find(|s| s.to_string() == text)
    }
}

impl fmt::Display for PrStatus {
    /// The sentence a person reads (a Linear attachment's subtitle).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PrStatus::Draft => f.write_str("Draft"),
            PrStatus::Open(Checks::None) => f.write_str("Open"),
            PrStatus::Open(Checks::Pending) => f.write_str("Open, checks pending"),
            PrStatus::Open(Checks::Failing) => f.write_str("Open, checks failing"),
            PrStatus::Open(Checks::Passing) => f.write_str("Open, checks passing"),
            PrStatus::Held(missing) if missing.is_empty() => f.write_str(HELD_SENTENCE),
            PrStatus::Held(missing) => write!(f, "{HELD_SENTENCE}: {}", missing.join("; ")),
            PrStatus::Merged => f.write_str("Merged, not released"),
            PrStatus::Released(tag) => write!(f, "Released in {tag}"),
            PrStatus::Closed => f.write_str("Closed without merge"),
        }
    }
}

/// A reviewer's latest verdict on a PR, as GitHub shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Approved,
    ChangesRequested,
    /// Comments only, with no approval or request for changes.
    Commented,
    /// An approval or request for changes that was dismissed.
    Dismissed,
}

impl Verdict {
    pub fn code(self) -> &'static str {
        match self {
            Verdict::Approved => "approved",
            Verdict::ChangesRequested => "changes_requested",
            Verdict::Commented => "commented",
            Verdict::Dismissed => "dismissed",
        }
    }

    fn parse(code: &str) -> Option<Verdict> {
        [
            Verdict::Approved,
            Verdict::ChangesRequested,
            Verdict::Commented,
            Verdict::Dismissed,
        ]
        .into_iter()
        .find(|v| v.code() == code)
    }
}

/// The reviews of a PR as GitHub holds them, mirrored read-only on the items
/// linked to it (the GitHub sync, `crate::sync`): each reviewer's latest
/// verdict, by login. GitHub is the source; the tracker only shows them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PrReviews(pub Vec<(String, Verdict)>);

impl PrReviews {
    /// Each reviewer's latest verdict, sorted by login (case folded): an
    /// approval or a request for changes, dismissed or not, stands over a
    /// later comment; a pending review counts for nothing. Reviews are
    /// oldest first.
    pub fn of(reviews: &[crate::github::Review]) -> PrReviews {
        let mut latest: Vec<(String, Verdict)> = Vec::new();
        for r in reviews {
            let Some(login) = r.author.as_deref().filter(|l| !l.is_empty()) else {
                continue;
            };
            let verdict = match r.state.to_ascii_uppercase().as_str() {
                "APPROVED" => Verdict::Approved,
                "CHANGES_REQUESTED" => Verdict::ChangesRequested,
                "DISMISSED" => Verdict::Dismissed,
                "COMMENTED" => Verdict::Commented,
                _ => continue,
            };
            match latest
                .iter_mut()
                .find(|(l, _)| l.eq_ignore_ascii_case(login))
            {
                Some(entry) if verdict != Verdict::Commented => entry.1 = verdict,
                Some(_) => {}
                None => latest.push((login.to_string(), verdict)),
            }
        }
        latest.sort_by_key(|(l, _)| l.to_ascii_lowercase());
        PrReviews(latest)
    }

    /// The value a tracker stores: `<login>:<verdict>` pairs separated by a
    /// space (`alice:approved bob:changes_requested`); empty for none.
    pub fn code(&self) -> String {
        self.0
            .iter()
            .map(|(l, v)| format!("{l}:{}", v.code()))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The reviews of a stored value; `None` for a value of no known shape.
    pub fn parse(code: &str) -> Option<PrReviews> {
        code.split_whitespace()
            .map(|pair| {
                let (login, verdict) = pair.rsplit_once(':')?;
                if login.is_empty() {
                    return None;
                }
                Some((login.to_string(), Verdict::parse(verdict)?))
            })
            .collect::<Option<Vec<_>>>()
            .map(PrReviews)
    }
}

/// The kind of item the bridge creates. A tracker with a single kind (Linear
/// issues) creates every item the same way; Livela tells a ticket (a piece of
/// the product, refined and released) from a task (a step of work).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ItemKind {
    #[default]
    Ticket,
    /// A step of work with no release note and no refinement: the review
    /// and consolidation sub-items of a PR (ASDLC-TDXM); its statuses are
    /// [`ItemKind::holds`]'s.
    Task,
}

impl ItemKind {
    /// Whether an item of this kind can be in `status`: a task only goes
    /// Ready, In Progress, Done or Canceled.
    pub fn holds(self, status: Status) -> bool {
        match self {
            ItemKind::Ticket => true,
            ItemKind::Task => matches!(
                status,
                Status::Ready | Status::InProgress | Status::Done | Status::Canceled
            ),
        }
    }
}

/// What the bridge creates: a release item, an angle sub-item, a
/// consolidation item, a finding ticket, the nits ticket, a gate-fix
/// ticket, a validation sub-task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewItem {
    pub title: String,
    pub description: String,
    pub labels: Vec<String>,
    pub status: Status,
    /// Set at creation; `None` leaves the tracker's default.
    pub priority: Option<Priority>,
    pub assignee: Option<User>,
    /// Identifier of the parent.
    pub parent: Option<String>,
    pub kind: ItemKind,
}

/// The tracker operations the bridge needs.
pub trait Tracker {
    /// The service identity the bridge writes as.
    fn identity(&self) -> TResult<User>;
    /// The team's identifier prefix (`ABC`).
    fn team_key(&self) -> TResult<String>;
    /// Tracker status names the team has, to check the status table.
    fn status_names(&self) -> TResult<Vec<String>>;
    /// Resolve a person by id, name or display name (assignee hints).
    fn user(&self, reference: &str) -> TResult<User>;
    /// Resolve the tracker project a reference names (`tracker.project`, its
    /// name or id), by its name. An adapter built with that key creates every
    /// item in that project, a sub-item too: [`NewItem`] does not carry it.
    /// `Ok(None)`: this tracker does not place its items in a project yet,
    /// and the key is ignored.
    fn project(&self, _reference: &str) -> TResult<Option<String>> {
        Ok(None)
    }

    fn get(&self, key: &str) -> TResult<Item>;
    fn relations(&self, key: &str) -> TResult<Relations>;
    /// The whole thread, oldest first.
    fn comments(&self, key: &str) -> TResult<Vec<Comment>>;
    fn children(&self, key: &str) -> TResult<Vec<Item>>;
    /// Every item carrying a label (a list the tracker cuts is unreadable).
    fn list_by_label(&self, label: &str) -> TResult<Vec<Item>>;
    /// Every item in this status, in the bridge's scope (the team, the
    /// project); a list the tracker cuts is unreadable.
    fn list_by_status(&self, status: Status) -> TResult<Vec<Item>>;
    /// Items carrying a label whose description contains `needle` (a
    /// marker's text): a tracker that can search does it on its side, so the
    /// answer does not grow with the label's history. The caller still checks
    /// the marker whole.
    fn find_labelled_containing(&self, label: &str, needle: &str) -> TResult<Vec<Item>> {
        Ok(self
            .list_by_label(label)?
            .into_iter()
            .filter(|i| i.description.contains(needle))
            .collect())
    }
    /// Items whose link (attachment, web link) is this PR URL.
    fn items_linked_to_pr(&self, pr_url: &str) -> TResult<Vec<String>>;

    /// Whether the label exists, so that adding it to an item would be
    /// accepted (a tracker whose labels exist by being used: always).
    fn label_exists(&self, name: &str) -> TResult<bool>;
    fn ensure_label(&self, name: &str) -> TResult<()>;
    fn create_item(&self, item: &NewItem) -> TResult<Item>;
    fn update_description(&self, key: &str, description: &str) -> TResult<()>;
    fn add_label(&self, key: &str, label: &str) -> TResult<()>;
    fn remove_label(&self, key: &str, label: &str) -> TResult<()>;
    /// Whether the item is a task ([`ItemKind::Task`]): a step of work
    /// whose statuses are [`ItemKind::holds`]'s, which cannot follow a PR
    /// (In Review, To Deploy). A tracker with a single kind: never.
    fn is_task(&self, _key: &str) -> TResult<bool> {
        Ok(false)
    }
    /// Turn a task into a ticket, its status kept (every status of a task is
    /// a ticket's): the item a PR names follows the ticket's cycle
    /// (ASDLC-JA74). A ticket already is one: nothing is written.
    fn make_ticket(&self, key: &str) -> TResult<()> {
        Err(TrackerError::refused(
            format!("type of {key}"),
            "this tracker changes no item's type",
        ))
    }
    /// Set a status by canonical name; `assignee` `Some` changes the
    /// assignee in the same write (`Some(None)` unassigns).
    fn set_status(&self, key: &str, status: Status, assignee: Option<Option<&User>>)
    -> TResult<()>;
    fn assign(&self, key: &str, user: Option<&User>) -> TResult<()>;
    fn comment(&self, key: &str, body: &str) -> TResult<Comment>;
    /// Whether the tracker can edit a comment in place. Without it, the
    /// bridge keeps no rewritten status row (merge Q22): informational facts
    /// stay in its action log, messages that ask someone to act are comments.
    fn can_edit_comments(&self) -> bool {
        true
    }
    fn update_comment(&self, comment_id: &str, body: &str) -> TResult<()>;
    /// `relate(a, b, Blocks)`: `a` blocks `b`. The caller checks for loops.
    fn relate(&self, a: &str, b: &str, kind: RelationKind) -> TResult<()>;
    /// Whether the tracker keeps blocks that free the blocked item once the
    /// blocker is merged ([`RelationKind::BlocksImplementation`]). Without
    /// them, the bridge holds such an item in Backlog itself until its
    /// blockers are merged.
    fn implementation_blocks(&self) -> bool {
        false
    }
    fn unrelate(&self, relation_id: &str) -> TResult<()>;
    /// Attach the PR to the item; a link already there is a no-op. `key` is
    /// the item's key as the tracker reads it back ([`Item::key`]).
    fn link_pr(&self, key: &str, pr_url: &str, title: &str) -> TResult<()>;
    /// Whether the tracker can remove the link of a PR from an item
    /// ([`Tracker::unlink_pr`]). Without it, a link stays until a person
    /// removes it.
    fn unlinks_prs(&self) -> bool {
        false
    }
    /// Remove the PR's link from the item: the GitHub sync drops a link the
    /// bridge laid once the PR no longer names the item (ASDLC-85SU). A link
    /// not there is a no-op.
    fn unlink_pr(&self, key: &str, pr_url: &str) -> TResult<()> {
        Err(TrackerError::refused(
            format!("link of {pr_url} on {key}"),
            "this tracker removes no PR link",
        ))
    }

    /// Whether the tracker holds the status of a linked PR on the item
    /// ([`Tracker::record_pr_status`]).
    fn holds_pr_status(&self) -> bool {
        false
    }
    /// The status of a linked PR recorded on the item; `None` when none is,
    /// or the tracker holds none.
    fn pr_status(&self, _key: &str, _pr_url: &str) -> TResult<Option<PrStatus>> {
        Ok(None)
    }
    /// Record on the item the status of a PR linked to it (the GitHub sync,
    /// `crate::sync`). A value already there records nothing; a PR not
    /// linked to the item, or a tracker that holds no status, writes nothing.
    fn record_pr_status(&self, _key: &str, _pr_url: &str, _status: &PrStatus) -> TResult<()> {
        Ok(())
    }

    /// Whether the tracker holds a PR's reviews on the items linked to it
    /// ([`Tracker::record_pr_reviews`]).
    fn holds_pr_reviews(&self) -> bool {
        false
    }
    /// The reviews of a linked PR mirrored on the item; `None` when none
    /// are, or the tracker holds none.
    fn pr_reviews(&self, _key: &str, _pr_url: &str) -> TResult<Option<PrReviews>> {
        Ok(None)
    }
    /// Mirror on the item the reviews of a PR linked to it, read-only (the
    /// GitHub sync). A value already there records nothing; a PR not linked
    /// to the item, or a tracker that holds no reviews, writes nothing.
    fn record_pr_reviews(&self, _key: &str, _pr_url: &str, _reviews: &PrReviews) -> TResult<()> {
        Ok(())
    }

    /// Whether the tracker holds decision requests: a question on an item
    /// that a person answers in a decisions queue (ASDLC-G8M2). Without
    /// them, the bridge asks in a comment.
    fn holds_decisions(&self) -> bool {
        false
    }
    /// The decision requests of an item, oldest first, answered and
    /// withdrawn ones included; none on a tracker that holds none.
    fn decisions(&self, _key: &str) -> TResult<Vec<Decision>> {
        Ok(Vec::new())
    }
    /// Raise a decision request on the item, signed by the service
    /// identity; returns its id.
    fn request_decision(&self, key: &str, _question: &str) -> TResult<String> {
        Err(TrackerError::refused(
            format!("decision request on {key}"),
            "this tracker has no decision requests",
        ))
    }
    /// Withdraw an open decision request the service identity raised. One
    /// already answered or withdrawn records nothing.
    fn withdraw_decision(&self, key: &str, request: &str) -> TResult<()> {
        Err(TrackerError::refused(
            format!("withdraw decision {request} on {key}"),
            "this tracker has no decision requests",
        ))
    }

    /// Whether the tracker holds release steps (ASDLC-RM8S): a child item
    /// of a release, of a release-step kind, whose result is a field checked
    /// on write and kept with each author. Without them, the bridge cannot
    /// run a release's QA on this tracker.
    fn holds_release_steps(&self) -> bool {
        false
    }
    /// Create a step under the release item `release` (its key); returns
    /// the step's item.
    fn create_release_step(&self, release: &str, step: &NewStep) -> TResult<Item> {
        Err(TrackerError::refused(
            format!("release step {} under {release}", step.title),
            "this tracker has no release steps",
        ))
    }
    /// Whether the tracker creates a step with its blockers in one write
    /// ([`NewStep::blocked_by`]) and gives a step the status To Deploy, which
    /// frees such a block (ASDLC-AW5J). Without it, the bridge lays the blocks
    /// right after it creates the step, and removes each one itself.
    fn creates_blocked_steps(&self) -> bool {
        false
    }
    /// The steps of the release item `release`, in creation order, each
    /// with every write of its result; none on a tracker that holds none.
    fn release_steps(&self, _release: &str) -> TResult<Vec<ReleaseStep>> {
        Ok(Vec::new())
    }

    /// Whether the tracker groups a release candidate's QA items in a
    /// milestone of their own under the release item (BR-ASDLC-038). Without
    /// it they are the release item's own children.
    fn candidate_milestones(&self) -> bool {
        false
    }
    /// A milestone under `parent`, in the project: a grouping whose status
    /// the tracker derives from its children, never set by the bridge.
    fn create_milestone(&self, parent: &str, title: &str, _description: &str) -> TResult<Item> {
        Err(TrackerError::refused(
            format!("milestone {title} under {parent}"),
            "this tracker has no milestones",
        ))
    }

    /// Whether the tracker archives items: one that counts its open items
    /// against a limit (Linear's free plan) archives what a closed cycle
    /// resolved (BR-ASDLC-019); one without a limit does not, and the bridge
    /// then asks it for nothing.
    fn archives(&self) -> bool {
        false
    }
    /// Archive a resolved item: it leaves the open count and stays readable,
    /// searchable and restorable ([`Item::archived`]). An item already
    /// archived records nothing. A tracker that does not archive answers `Ok`
    /// and writes nothing. The caller never archives an open item.
    fn archive(&self, key: &str) -> TResult<()>;

    /// Whether HTML comments survive a write: when they do not, the bridge
    /// writes its markers visible (as inline code).
    fn keeps_html_comments(&self) -> bool {
        false
    }

    /// Item identifiers named by tracker URLs in a text (the configured
    /// `link_fallback = "body-url"`); never bare identifiers.
    fn keys_in_text(&self, _text: &str) -> Vec<String> {
        Vec::new()
    }
}

/// The status table of a project: the identity. A tracker names its
/// statuses exactly as the canonical ones (`docs/reference/03-vocabulary.md`);
/// the configuration maps none (`docs/reference/08-configuration.md`). An adapter
/// whose tracker keys statuses by its own ids maps them in its code.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StatusTable;

impl StatusTable {
    pub fn identity() -> StatusTable {
        StatusTable
    }

    pub fn tracker_name(&self, status: Status) -> &'static str {
        status.name()
    }

    /// The canonical status a tracker status names, by its exact name.
    pub fn canonical(&self, tracker_name: &str) -> Option<Status> {
        Status::from_name(tracker_name)
    }

    /// Canonical statuses the team lacks, by their exact name.
    pub fn missing(&self, names: &[String]) -> Vec<Status> {
        Status::ALL
            .into_iter()
            .filter(|s| !names.iter().any(|n| n == s.name()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn review(author: &str, state: &str) -> crate::github::Review {
        crate::github::Review {
            id: None,
            author: Some(author.into()),
            body: String::new(),
            state: state.into(),
            commit_sha: None,
            submitted_at: None,
        }
    }

    /// A held PR's code and sentence carry the contract verdict's missing
    /// parts, and read back as they were written (rule 4HQX).
    #[test]
    fn a_held_pr_status_round_trips_through_its_code_and_its_sentence() {
        let missing = crate::method::contract::Verdict::of(Some(""))
            .missing()
            .to_vec();
        assert_eq!(missing.len(), 3);
        let held = PrStatus::Held(missing.clone());
        assert_eq!(held.code(), format!("open:held:{}", missing.join("\n")));
        assert_eq!(PrStatus::parse(&held.code()), Some(held.clone()));
        assert!(
            held.to_string()
                .starts_with("Open, held by its ticket's contract: ")
        );
        assert_eq!(PrStatus::from_sentence(&held.to_string()), Some(held));
        let bare = PrStatus::Held(Vec::new());
        assert_eq!(bare.code(), "open:held");
        assert_eq!(PrStatus::parse("open:held"), Some(bare.clone()));
        assert_eq!(PrStatus::from_sentence(&bare.to_string()), Some(bare));
        // Never read as passing, nor as a release.
        assert_ne!(
            PrStatus::parse("open:held:x"),
            Some(PrStatus::Open(Checks::Passing))
        );
    }

    #[test]
    fn a_prs_reviews_are_each_reviewers_latest_verdict_and_round_trip() {
        let reviews = PrReviews::of(&[
            review("bob", "CHANGES_REQUESTED"),
            review("alice", "COMMENTED"),
            review("Bob", "APPROVED"),
            review("bob", "COMMENTED"),
            review("carol", "PENDING"),
            review("dave", "APPROVED"),
            review("dave", "DISMISSED"),
        ]);
        assert_eq!(
            reviews.code(),
            "alice:commented bob:approved dave:dismissed"
        );
        assert_eq!(PrReviews::parse(&reviews.code()), Some(reviews));
        assert_eq!(PrReviews::parse(""), Some(PrReviews::default()));
        assert_eq!(PrReviews::parse("alice:shrugged"), None);
        assert_eq!(PrReviews::parse(":approved"), None);
    }

    #[test]
    fn the_status_table_is_the_identity_by_exact_name() {
        let t = StatusTable::identity();
        assert_eq!(t.tracker_name(Status::ToDeploy), "To Deploy");
        assert_eq!(t.canonical("To Deploy"), Some(Status::ToDeploy));
        assert_eq!(t.canonical("To deploy"), None);
        assert_eq!(t.canonical("Shipped"), None);
        let missing = t.missing(&["Done".into(), "To deploy".into()]);
        assert!(missing.contains(&Status::Triage));
        assert!(missing.contains(&Status::ToDeploy));
        assert!(!missing.contains(&Status::Done));
    }
}
