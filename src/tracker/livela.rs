//! The Livela adapter: in process, on the Livela core's `Store`
//! (`docs/reference/livela-contract.md`, `docs/setup/tracker-livela.md`).
//!
//! The adapter is written against [`LivelaStore`], the slice of the store
//! the contract promises. The Livela runner implements it for its `Store`
//! (a few lines of glue), so this crate needs no dependency on the Livela
//! core and the core needs none on this crate's internals.
//!
//! Mapping: an item's key is its short id; labels are tags; the bridge
//! writes as the `spl-asdlc` agent participant; a relation has no id of its
//! own, so its id is `<kind>:<item>:<target>`.
//!
//! One project (`[tracker] project`): the adapter is built for the Livela
//! project a reference names (its prefix, name or id), resolved on first
//! need. The team key is its prefix, the items the bridge creates land in it,
//! its searches see only its items, and a key of another project's item is
//! not found. While no project answers to the reference, every read and
//! write is unreadable, before any write; [`Tracker::project`] says it is
//! not found.
//!
//! No useless facts (contract, "No heartbeat"): every write first reads the
//! value it would change and writes nothing when the value is already there.
//! Every write is signed by the `spl-asdlc` participant: the adapter sets the
//! store's author for the write and restores the previous author after it,
//! so the runner's other writers keep their own signature.
//!
//! Outside the Livela runner, the program reaches the store through the
//! runner's local socket ([`socket`], contract, "Socket protocol"): the
//! runner stays the store's only owner.
//!
//! Missing from the contract (said, never guessed around): editing a
//! comment. `update_comment` is refused; the caller posts its fact anew.

use std::cell::RefCell;

use super::*;

#[cfg(unix)]
pub mod socket;
use crate::method::vocabulary::StateKind;

/// The name of the bridge's agent participant (contract, item 4).
pub const PARTICIPANT: &str = "spl-asdlc";

/// An item as the Livela core describes it.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct LivelaItem {
    pub id: String,
    pub short_id: String,
    pub title: String,
    pub description: String,
    /// The status label (`To Deploy`).
    pub status: String,
    pub tags: Vec<String>,
    pub assignee: Option<String>,
    pub parent: Option<String>,
    pub blocked_by: Vec<String>,
    pub blocks: Vec<String>,
    pub related_to: Vec<String>,
    pub duplicate_of: Option<String>,
    /// `(comment id, author participant id, text)`, oldest first.
    pub comments: Vec<(String, String, String)>,
    /// `(log id, author participant id, text)`, oldest first: a log entry
    /// written with [`LivelaStore::log`], never among [`Self::comments`].
    pub logs: Vec<(String, String, String)>,
    pub web_links: Vec<String>,
    /// The status the GitHub sync recorded for a linked PR: `(url, code)`,
    /// the code of [`PrStatus::code`].
    pub pr_statuses: Vec<(String, String)>,
    pub deleted: bool,
    /// The ids of the projects it belongs to.
    pub projects: Vec<String>,
}

/// A Livela project: an item of type `project`, whose prefix its items'
/// short ids carry.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct LivelaProject {
    pub id: String,
    pub prefix: String,
    pub name: String,
}

/// A decision request of an item as the Livela core keeps it: a comment of
/// kind `decision_request`, answered by a comment that `resolves` it, or
/// `withdrawn` by its author (`Store::request_decision`).
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct LivelaDecision {
    /// The id of the request (its comment).
    pub id: String,
    /// The participant that raised it.
    pub author: String,
    pub question: String,
    /// The text of the comment that resolves it, once a person answered.
    pub answer: Option<String>,
    pub withdrawn: bool,
}

/// One write of a release step's result as the Livela core keeps it
/// (`StepResultWrite`, LVL-P4WD): `author` is a participant id.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LivelaStepWrite {
    pub value: serde_json::Value,
    pub author: String,
    #[serde(default)]
    pub author_kind: Option<AuthorKind>,
    pub at: i64,
}

/// A release step as the runner's store slice gives it (`BridgeStep`,
/// LVL-P4WD): its description and every write of its result, newest first.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LivelaStep {
    pub id: String,
    pub short_id: String,
    pub step: StepSpec,
    #[serde(default)]
    pub writes: Vec<LivelaStepWrite>,
}

/// The relation kinds the Livela core stores (from the item that holds them).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LivelaRelation {
    BlockedBy,
    RelatedTo,
    DuplicateOf,
}

/// The slice of the Livela `Store` the adapter uses: exactly the contract.
pub trait LivelaStore {
    /// The `spl-asdlc` agent participant, created if absent.
    fn bridge_participant(&mut self) -> Result<String, String>;
    /// The `spl-asdlc` agent participant if it exists (reads create nothing).
    fn existing_bridge_participant(&self) -> Option<String>;
    /// Sign the next writes with this participant; returns the previous
    /// author, which the adapter restores after its write.
    fn swap_author(&mut self, participant: &str) -> String;
    /// Participants answering to a name: `(id, name)`.
    fn participants_named(&self, name: &str) -> Vec<(String, String)>;
    fn participant_name(&self, id: &str) -> Option<String>;
    /// Whether a participant is a person (`ParticipantType::Human`): `None`
    /// when this store does not say. A comment counts as a person's only
    /// when it says so (a verdict given in the tracker, ASDLC-RS9P).
    fn participant_is_human(&self, _id: &str) -> Option<bool> {
        None
    }
    /// The project a reference names (its prefix, name or id); `Ok(None)`
    /// when none does, an error when several do.
    fn project(&self, reference: &str) -> Result<Option<LivelaProject>, String>;
    /// The internal id of a short id; `Ok(None)` when no item has it, an
    /// error when several do.
    fn resolve(&self, short_id: &str) -> Result<Option<String>, String>;
    fn item(&self, id: &str) -> Result<LivelaItem, String>;
    /// Items of this project (its id) with this tag, or children of this
    /// parent.
    fn items(&self, project: &str, tag: Option<&str>, parent: Option<&str>) -> Vec<LivelaItem>;
    /// Items whose `duplicate_of` is this one.
    fn duplicates_of(&self, id: &str) -> Vec<String>;
    /// Status labels of the `ticket` type, in order.
    fn ticket_statuses(&self) -> Vec<String>;
    fn find_by_web_link(&self, url: &str) -> Vec<String>;
    /// A new `ticket` of `project` (its id) in `status` (a label of
    /// [`Self::ticket_statuses`]); `priority` 1 urgent … 4 low. Returns its id.
    #[allow(clippy::too_many_arguments)]
    fn create_ticket(
        &mut self,
        project: &str,
        title: &str,
        description: &str,
        tags: &[String],
        assignee: Option<&str>,
        parent: Option<&str>,
        priority: Option<u8>,
        status: &str,
    ) -> Result<String, String>;
    /// Status by canonical name; an error when the type has no such status.
    fn set_status(&mut self, id: &str, status: &str) -> Result<(), String>;
    fn set_description(&mut self, id: &str, text: &str) -> Result<(), String>;
    fn add_tag(&mut self, id: &str, tag: &str) -> Result<(), String>;
    fn remove_tag(&mut self, id: &str, tag: &str) -> Result<(), String>;
    fn assign(&mut self, id: &str, participant: Option<&str>) -> Result<(), String>;
    fn comment(&mut self, id: &str, author: &str, text: &str) -> Result<String, String>;
    /// Write a log entry on an item (`Store::write_log`): its own kind of
    /// activity, shown in the item's activity feed, never among its
    /// comments — it never raises nor answers a decision request. Returns
    /// the log entry's id.
    fn log(&mut self, id: &str, author: &str, text: &str) -> Result<String, String>;
    fn add_relation(&mut self, id: &str, kind: LivelaRelation, target: &str) -> Result<(), String>;
    fn remove_relation(
        &mut self,
        id: &str,
        kind: LivelaRelation,
        target: &str,
    ) -> Result<(), String>;
    fn add_web_link(&mut self, id: &str, url: &str, title: &str) -> Result<(), String>;
    /// Whether this store removes a web link ([`Self::remove_web_link`]):
    /// until it does, a link the bridge laid stays until a person removes
    /// it (ASDLC-85SU).
    fn removes_web_links(&self) -> bool {
        false
    }
    /// Remove the web link `url` from the item, signed by the current
    /// author; a link not there is a no-op.
    fn remove_web_link(&mut self, _id: &str, url: &str) -> Result<(), String> {
        Err(format!("this Livela removes no web link ({url})"))
    }
    /// Record the status of the PR an item's web link names: `code` is
    /// [`PrStatus::code`] (the GitHub sync, `crate::sync`).
    fn set_pr_status(&mut self, id: &str, url: &str, code: &str) -> Result<(), String>;

    /// Whether this store creates a `task` ([`Self::create_task`]): until it
    /// does, an item the bridge asks as a task is created as a ticket
    /// (ASDLC-TDXM).
    fn creates_tasks(&self) -> bool {
        false
    }
    /// A new `task` of `project` (its id) in `status` (Ready, In Progress,
    /// Done or Canceled), as [`Self::create_ticket`] does for a ticket.
    /// Returns its id.
    #[allow(clippy::too_many_arguments)]
    fn create_task(
        &mut self,
        _project: &str,
        title: &str,
        _description: &str,
        _tags: &[String],
        _assignee: Option<&str>,
        _parent: Option<&str>,
        _priority: Option<u8>,
        _status: &str,
    ) -> Result<String, String> {
        Err(format!("this Livela creates no task (\"{title}\")"))
    }

    /// Whether the item is a `task` (ASDLC-JA74): a store that does not say
    /// keeps every item as it is, and the bridge as it was.
    fn is_task(&self, _id: &str) -> Result<bool, String> {
        Ok(false)
    }
    /// Turn a task into a ticket (`Store::change_type(id, Ticket)`): its
    /// status kept, since every status of a task is a ticket's.
    fn make_ticket(&mut self, _id: &str) -> Result<(), String> {
        Err("this Livela changes no item's type".into())
    }

    /// Whether this store creates a milestone under a release item
    /// ([`Self::create_milestone`]): until it does, a candidate's QA items
    /// are the release item's own children (BR-ASDLC-038).
    fn creates_milestones(&self) -> bool {
        false
    }
    /// A new `milestone` of `project` (its id) under `parent`, with no status
    /// of the bridge's (the core derives it). Returns its id.
    fn create_milestone(
        &mut self,
        _project: &str,
        _title: &str,
        _description: &str,
        _parent: &str,
    ) -> Result<String, String> {
        Err("this Livela creates no milestone".into())
    }
    /// Whether this store keeps the reviews of the PR a web link names
    /// ([`Self::set_pr_reviews`]).
    fn holds_pr_reviews(&self) -> bool {
        false
    }
    /// The reviews recorded for the PR an item's web link names: the code of
    /// [`PrReviews::code`].
    fn pr_reviews(&self, _id: &str, _url: &str) -> Option<String> {
        None
    }
    /// Record the reviews of the PR an item's web link names, read-only in
    /// Livela: `code` is [`PrReviews::code`] (the GitHub sync).
    fn set_pr_reviews(&mut self, _id: &str, _url: &str, _code: &str) -> Result<(), String> {
        Err("this Livela keeps no PR review".into())
    }

    /// Whether this store keeps blocks freed once the blocker is merged
    /// (Livela's `block_kind = implementation`): until it does, the bridge
    /// holds such an item in Backlog itself (ASDLC-8SPA).
    fn holds_implementation_blocks(&self) -> bool {
        false
    }
    /// The ids of the items that block this one through their
    /// implementation (`blocked_by` with the implementation kind).
    fn implementation_blockers(&self, _id: &str) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }
    /// `id` blocked by `target` through its implementation: the item waits
    /// until `target` is merged (To Deploy or later), not released.
    fn add_implementation_block(&mut self, _id: &str, _target: &str) -> Result<(), String> {
        Err("this Livela keeps no block freed at the merge".into())
    }

    /// Whether this store raises decision requests
    /// ([`Self::request_decision`], ASDLC-G8M2): until it does, the bridge
    /// asks in a comment.
    /// Whether the store holds release steps (LVL-P4WD); false for a
    /// runner older than them.
    fn holds_release_steps(&self) -> bool {
        false
    }
    /// Create a step under the release item `release` (its id), for
    /// `assignee` or, unassigned, any agent; returns its id.
    fn create_release_step(
        &mut self,
        release: &str,
        _step: &StepSpec,
        _title: &str,
        _description: &str,
        _assignee: Option<&str>,
    ) -> Result<String, String> {
        Err(format!("this runner holds no release steps ({release})"))
    }
    /// Whether this store creates a step with its blockers in one write
    /// ([`Self::create_blocked_release_step`]) and holds a step To Deploy
    /// (ASDLC-AW5J, LVL-955V); false for a runner older than them.
    fn creates_blocked_steps(&self) -> bool {
        false
    }
    /// [`Self::create_release_step`], the step blocked from its creation by
    /// the steps `blockers` (their ids) through their implementation: one
    /// write, never a moment where it is served without its blocks.
    fn create_blocked_release_step(
        &mut self,
        release: &str,
        _step: &StepSpec,
        _title: &str,
        _description: &str,
        _assignee: Option<&str>,
        _blockers: &[String],
    ) -> Result<String, String> {
        Err(format!(
            "this runner creates no step already blocked ({release})"
        ))
    }
    /// The steps of the release item `release` (its id), in creation order.
    fn release_steps(&self, _release: &str) -> Result<Vec<LivelaStep>, String> {
        Ok(Vec::new())
    }
    fn holds_decisions(&self) -> bool {
        false
    }
    /// The decision requests of an item, oldest first, answered and
    /// withdrawn ones included.
    fn decisions(&self, _id: &str) -> Result<Vec<LivelaDecision>, String> {
        Ok(Vec::new())
    }
    /// Raise a decision request on an item (`Store::request_decision(id,
    /// author, question)`); returns its id.
    fn request_decision(
        &mut self,
        _id: &str,
        _author: &str,
        _question: &str,
    ) -> Result<String, String> {
        Err("this Livela raises no decision request".into())
    }
    /// Withdraw an open decision request (`Store::withdraw_decision(request,
    /// by)`): only its author may.
    fn withdraw_decision(&mut self, _request: &str, _by: &str) -> Result<(), String> {
        Err("this Livela raises no decision request".into())
    }
}

pub struct Livela<S: LivelaStore> {
    store: RefCell<S>,
    /// The reference of the project (`[tracker] project`).
    project: String,
    /// The project, once resolved.
    scope: RefCell<Option<LivelaProject>>,
    statuses: StatusTable,
}

/// The code of a short id (`TD-7K3F` → `7K3F`): the core resolves by the
/// code alone, the human prefix may change (Livela contract v4, decision 14).
fn code_of(key: &str) -> &str {
    key.rsplit_once('-').map(|(_, c)| c).unwrap_or(key)
}

/// The core's shortest code.
const MIN_CODE: usize = 4;

fn in_project(item: &LivelaItem, project: &LivelaProject) -> bool {
    item.projects.contains(&project.id)
}

impl<S: LivelaStore> Livela<S> {
    /// The adapter for the project `project` names (its prefix, name or
    /// id), resolved on first need: built even when no project answers yet.
    pub fn new(store: S, project: &str, statuses: StatusTable) -> Livela<S> {
        Livela {
            store: RefCell::new(store),
            project: project.to_string(),
            scope: RefCell::new(None),
            statuses,
        }
    }

    pub fn into_store(self) -> S {
        self.store.into_inner()
    }

    /// A write signed by the `spl-asdlc` participant, the store's previous
    /// author restored after it whatever its outcome.
    fn as_bridge<T>(
        &self,
        what: impl Into<String>,
        f: impl FnOnce(&mut S, &str) -> Result<T, String>,
    ) -> TResult<T> {
        let what = what.into();
        let mut store = self.store.borrow_mut();
        let me = store
            .bridge_participant()
            .map_err(|e| TrackerError::refused("the spl-asdlc participant", e))?;
        let previous = store.swap_author(&me);
        let r = f(&mut store, &me);
        store.swap_author(&previous);
        r.map_err(|e| TrackerError::refused(what, e))
    }

    /// The project, resolved on first need. While no project answers to the
    /// reference, it is unreadable: never "not found", which a caller would
    /// read as the absence of an item.
    fn scope(&self) -> TResult<LivelaProject> {
        if let Some(p) = self.scope.borrow().as_ref() {
            return Ok(p.clone());
        }
        let what = format!("Livela project {}", self.project);
        match self.store.borrow().project(&self.project) {
            Ok(Some(p)) => {
                *self.scope.borrow_mut() = Some(p.clone());
                Ok(p)
            }
            Ok(None) => Err(TrackerError::unreadable(
                what,
                "no project has this prefix, name or id",
            )),
            Err(e) => Err(TrackerError::unreadable(what, e)),
        }
    }

    /// The item of a key, resolved by its code as the core does; a code
    /// shorter than the core's shortest is no key (it would match by prefix).
    /// A code several items share is unreadable, never a guess. An item of
    /// another project is not found.
    fn raw(&self, key: &str) -> TResult<LivelaItem> {
        let project = self.scope()?;
        let not_found = || TrackerError::NotFound {
            what: key.to_string(),
        };
        if code_of(key).chars().count() < MIN_CODE {
            return Err(not_found());
        }
        let id = match self.store.borrow().resolve(key) {
            Ok(Some(id)) => id,
            Ok(None) => return Err(not_found()),
            Err(e) => return Err(TrackerError::unreadable(key, e)),
        };
        let item = self.raw_id(key, &id)?;
        if !in_project(&item, &project) {
            return Err(not_found());
        }
        Ok(item)
    }

    fn id_of(&self, key: &str) -> TResult<String> {
        self.raw(key).map(|i| i.id)
    }

    /// The project's items with this tag, or children of this parent.
    fn listed(&self, tag: Option<&str>, parent: Option<&str>) -> TResult<Vec<Item>> {
        let project = self.scope()?;
        let items = self.store.borrow().items(&project.id, tag, parent);
        items
            .iter()
            .filter(|i| in_project(i, &project))
            .map(|i| self.item_of(i))
            .collect()
    }

    /// These items, the project's only (a search the store makes in the
    /// whole store).
    fn in_scope(&self, ids: &[String]) -> TResult<Vec<LivelaItem>> {
        let project = self.scope()?;
        let mut out = Vec::new();
        for id in ids {
            let item = self.raw_id(id, id)?;
            if in_project(&item, &project) {
                out.push(item);
            }
        }
        Ok(out)
    }

    fn raw_id(&self, what: &str, id: &str) -> TResult<LivelaItem> {
        self.store
            .borrow()
            .item(id)
            .map_err(|e| TrackerError::unreadable(what, e))
    }

    fn short_of(&self, id: &str) -> TResult<String> {
        self.store
            .borrow()
            .item(id)
            .map(|i| i.short_id)
            .map_err(|e| TrackerError::unreadable(id, e))
    }

    fn user_of(&self, participant: &str) -> User {
        User {
            id: participant.to_string(),
            name: self
                .store
                .borrow()
                .participant_name(participant)
                .unwrap_or_else(|| participant.to_string()),
        }
    }

    fn item_of(&self, i: &LivelaItem) -> TResult<Item> {
        let status = self.statuses.canonical(&i.status);
        Ok(Item {
            id: i.id.clone(),
            key: i.short_id.clone(),
            title: i.title.clone(),
            description: i.description.clone(),
            url: format!("livela://item/{}", i.short_id),
            state: ItemState {
                name: i.status.clone(),
                status,
                kind: status.map(StateKind::of).unwrap_or(StateKind::Unknown),
            },
            labels: i.tags.clone(),
            assignee: i.assignee.as_deref().map(|a| self.user_of(a)),
            parent: i.parent.as_deref().map(|p| self.short_of(p)).transpose()?,
            archived: i.deleted,
        })
    }

    /// The ticket type's status for a canonical one. Livela tickets have no
    /// Triage since triage became an item type of its own: a ticket type
    /// without one takes Triage as its Backlog
    /// (`docs/reference/livela-contract.md` §1).
    fn tracker_status(&self, status: Status) -> TResult<String> {
        let name = self.statuses.tracker_name(status);
        let statuses = self.store.borrow().ticket_statuses();
        let find = |name: &str| {
            statuses
                .iter()
                .find(|s| s.eq_ignore_ascii_case(name))
                .cloned()
        };
        find(name)
            .or_else(|| {
                (status == Status::Triage)
                    .then(|| find(self.statuses.tracker_name(Status::Backlog)))
                    .flatten()
            })
            .ok_or_else(|| {
                TrackerError::refused(
                    format!("status {status}"),
                    format!("the ticket type has no status \"{name}\""),
                )
            })
    }
}

impl<S: LivelaStore> Tracker for Livela<S> {
    /// The participant is created on first need, once.
    fn identity(&self) -> TResult<User> {
        self.scope()?;
        let existing = self.store.borrow().existing_bridge_participant();
        let id = match existing {
            Some(id) => id,
            None => self
                .store
                .borrow_mut()
                .bridge_participant()
                .map_err(|e| TrackerError::refused("the spl-asdlc participant", e))?,
        };
        Ok(self.user_of(&id))
    }

    /// The project's prefix.
    fn team_key(&self) -> TResult<String> {
        Ok(self.scope()?.prefix)
    }

    /// The ticket type's statuses, and Triage, which a type without one
    /// writes as Backlog.
    fn status_names(&self) -> TResult<Vec<String>> {
        self.scope()?;
        let mut names = self.store.borrow().ticket_statuses();
        let triage = self.statuses.tracker_name(Status::Triage);
        if !names.iter().any(|n| n.eq_ignore_ascii_case(triage))
            && self.tracker_status(Status::Triage).is_ok()
        {
            names.insert(0, triage.to_string());
        }
        Ok(names)
    }

    /// Found: its name. Unknown: not found. Several answer: unreadable.
    fn project(&self, reference: &str) -> TResult<Option<String>> {
        let what = format!("Livela project {reference}");
        match self.store.borrow().project(reference) {
            Ok(Some(p)) => Ok(Some(p.name)),
            Ok(None) => Err(TrackerError::NotFound {
                what: format!("{what}: no project has this prefix, name or id"),
            }),
            Err(e) => Err(TrackerError::unreadable(what, e)),
        }
    }

    fn user(&self, reference: &str) -> TResult<User> {
        self.scope()?;
        if let Some(name) = self.store.borrow().participant_name(reference) {
            return Ok(User {
                id: reference.to_string(),
                name,
            });
        }
        let found = self.store.borrow().participants_named(reference);
        match found.as_slice() {
            [(id, name)] => Ok(User {
                id: id.clone(),
                name: name.clone(),
            }),
            [] => Err(TrackerError::NotFound {
                what: format!("participant {reference}"),
            }),
            _ => Err(TrackerError::unreadable(
                format!("participant {reference}"),
                "several participants answer to this name",
            )),
        }
    }

    fn get(&self, key: &str) -> TResult<Item> {
        let raw = self.raw(key)?;
        self.item_of(&raw)
    }

    fn relations(&self, key: &str) -> TResult<Relations> {
        let raw = self.raw(key)?;
        let rel = |kind: &str, holder: &str, target: &str, other: &str| -> TResult<Relation> {
            Ok(Relation {
                id: format!("{kind}:{holder}:{target}"),
                other: self.short_of(other)?,
            })
        };
        let mut out = Relations::default();
        for b in &raw.blocked_by {
            out.blocked_by.push(rel("blocked_by", &raw.id, b, b)?);
        }
        for b in &raw.blocks {
            // Held by the blocked item as its `blocked_by`.
            out.blocks.push(rel("blocked_by", b, &raw.id, b)?);
        }
        if self.store.borrow().holds_implementation_blocks() {
            let blockers = self
                .store
                .borrow()
                .implementation_blockers(&raw.id)
                .map_err(|e| TrackerError::unreadable(format!("relations of {key}"), e))?;
            for b in &blockers {
                out.blocked_by_implementation.push(rel(
                    "blocked_by_implementation",
                    &raw.id,
                    b,
                    b,
                )?);
            }
        }
        for r in &raw.related_to {
            out.related.push(rel("related_to", &raw.id, r, r)?);
        }
        if let Some(d) = &raw.duplicate_of {
            out.duplicates.push(rel("duplicate_of", &raw.id, d, d)?);
        }
        let dups = self.store.borrow().duplicates_of(&raw.id);
        for d in self.in_scope(&dups)? {
            out.duplicates.push(Relation {
                id: format!("duplicate_of:{}:{}", d.id, raw.id),
                other: d.short_id,
            });
        }
        Ok(out)
    }

    fn comments(&self, key: &str) -> TResult<Vec<Comment>> {
        let me = self.store.borrow().existing_bridge_participant();
        let raw = self.raw(key)?;
        Ok(raw
            .comments
            .iter()
            .map(|(id, author, text)| {
                let by_bridge = me.as_deref() == Some(author.as_str());
                Comment {
                    id: id.clone(),
                    author: Some(self.user_of(author)),
                    by_bridge,
                    by_person: !by_bridge
                        && self.store.borrow().participant_is_human(author) == Some(true),
                    body: text.clone(),
                }
            })
            .collect())
    }

    fn children(&self, key: &str) -> TResult<Vec<Item>> {
        let id = self.id_of(key)?;
        self.listed(None, Some(&id))
    }

    fn list_by_label(&self, label: &str) -> TResult<Vec<Item>> {
        self.listed(Some(label), None)
    }

    /// The project's items, kept by their status before they are read whole.
    fn list_by_status(&self, status: Status) -> TResult<Vec<Item>> {
        let project = self.scope()?;
        let items = self.store.borrow().items(&project.id, None, None);
        items
            .iter()
            .filter(|i| in_project(i, &project))
            .filter(|i| self.statuses.canonical(&i.status) == Some(status))
            .map(|i| self.item_of(i))
            .collect()
    }

    fn items_linked_to_pr(&self, pr_url: &str) -> TResult<Vec<String>> {
        let ids = self.store.borrow().find_by_web_link(pr_url);
        Ok(self
            .in_scope(&ids)?
            .into_iter()
            .map(|i| i.short_id)
            .collect())
    }

    fn label_exists(&self, _name: &str) -> TResult<bool> {
        // Tags exist by being used: any can be added.
        self.scope()?;
        Ok(true)
    }

    fn ensure_label(&self, _name: &str) -> TResult<()> {
        // Tags exist by being used.
        self.scope()?;
        Ok(())
    }

    /// In the project, a sub-item too; a task when the bridge asks one and
    /// the store creates tasks, a ticket otherwise.
    fn create_item(&self, new: &NewItem) -> TResult<Item> {
        // Every check before the first write: a refused creation leaves nothing.
        let project = self.scope()?;
        let status = self.tracker_status(new.status)?;
        let parent = match &new.parent {
            Some(p) => Some(self.id_of(p)?),
            None => None,
        };
        let id = self.as_bridge(format!("creation of \"{}\"", new.title), |s, _| {
            let create = if new.kind == ItemKind::Task && s.creates_tasks() {
                S::create_task
            } else {
                S::create_ticket
            };
            create(
                s,
                &project.id,
                &new.title,
                &new.description,
                &new.labels,
                new.assignee.as_ref().map(|u| u.id.as_str()),
                parent.as_deref(),
                new.priority.map(Priority::level),
                &status,
            )
        })?;
        let raw = self.raw_id(&new.title, &id)?;
        self.item_of(&raw)
    }

    fn update_description(&self, key: &str, description: &str) -> TResult<()> {
        let raw = self.raw(key)?;
        if raw.description == description {
            return Ok(());
        }
        self.as_bridge(format!("description of {key}"), |s, _| {
            s.set_description(&raw.id, description)
        })
    }

    fn add_label(&self, key: &str, label: &str) -> TResult<()> {
        let raw = self.raw(key)?;
        if raw.tags.iter().any(|t| t.eq_ignore_ascii_case(label)) {
            return Ok(());
        }
        self.as_bridge(format!("tag {label} on {key}"), |s, _| {
            s.add_tag(&raw.id, label)
        })
    }

    fn remove_label(&self, key: &str, label: &str) -> TResult<()> {
        let raw = self.raw(key)?;
        if !raw.tags.iter().any(|t| t.eq_ignore_ascii_case(label)) {
            return Ok(());
        }
        self.as_bridge(format!("tag {label} off {key}"), |s, _| {
            s.remove_tag(&raw.id, label)
        })
    }

    fn set_status(
        &self,
        key: &str,
        status: Status,
        assignee: Option<Option<&User>>,
    ) -> TResult<()> {
        let raw = self.raw(key)?;
        let name = self.tracker_status(status)?;
        let move_it = !raw.status.eq_ignore_ascii_case(&name);
        let assign = assignee
            .map(|a| a.map(|u| u.id.as_str()))
            .filter(|a| *a != raw.assignee.as_deref());
        if !move_it && assign.is_none() {
            return Ok(());
        }
        self.as_bridge(format!("status {status} of {key}"), |s, _| {
            if move_it {
                s.set_status(&raw.id, &name)?;
            }
            if let Some(a) = assign {
                s.assign(&raw.id, a)?;
            }
            Ok(())
        })
    }

    fn is_task(&self, key: &str) -> TResult<bool> {
        let raw = self.raw(key)?;
        self.store
            .borrow()
            .is_task(&raw.id)
            .map_err(|e| TrackerError::unreadable(format!("type of {key}"), e))
    }

    fn make_ticket(&self, key: &str) -> TResult<()> {
        if !self.is_task(key)? {
            return Ok(());
        }
        let id = self.id_of(key)?;
        self.as_bridge(format!("type of {key}"), |s, _| s.make_ticket(&id))
    }

    fn assign(&self, key: &str, user: Option<&User>) -> TResult<()> {
        let raw = self.raw(key)?;
        let to = user.map(|u| u.id.as_str());
        if raw.assignee.as_deref() == to {
            return Ok(());
        }
        self.as_bridge(format!("assignee of {key}"), |s, _| s.assign(&raw.id, to))
    }

    fn comment(&self, key: &str, body: &str) -> TResult<Comment> {
        let id = self.id_of(key)?;
        let (cid, me) = self.as_bridge(format!("comment on {key}"), |s, me| {
            s.comment(&id, me, body).map(|c| (c, me.to_string()))
        })?;
        Ok(Comment {
            id: cid,
            author: Some(self.user_of(&me)),
            by_bridge: true,
            by_person: false,
            body: body.to_string(),
        })
    }

    fn can_edit_comments(&self) -> bool {
        false
    }

    fn holds_decisions(&self) -> bool {
        self.store.borrow().holds_decisions()
    }

    fn decisions(&self, key: &str) -> TResult<Vec<Decision>> {
        let raw = self.raw(key)?;
        let me = self.store.borrow().existing_bridge_participant();
        let found = self
            .store
            .borrow()
            .decisions(&raw.id)
            .map_err(|e| TrackerError::unreadable(format!("decisions of {key}"), e))?;
        Ok(found
            .into_iter()
            .map(|d| Decision {
                by_bridge: me.as_deref() == Some(d.author.as_str()),
                id: d.id,
                question: d.question,
                answer: d.answer,
                withdrawn: d.withdrawn,
            })
            .collect())
    }

    fn request_decision(&self, key: &str, question: &str) -> TResult<String> {
        if !self.holds_decisions() {
            return Err(TrackerError::refused(
                format!("decision request on {key}"),
                "this Livela raises no decision request",
            ));
        }
        let id = self.id_of(key)?;
        self.as_bridge(format!("decision request on {key}"), |s, me| {
            s.request_decision(&id, me, question)
        })
    }

    fn withdraw_decision(&self, key: &str, request: &str) -> TResult<()> {
        let open = self
            .decisions(key)?
            .into_iter()
            .find(|d| d.id == request)
            .ok_or_else(|| TrackerError::NotFound {
                what: format!("decision request {request} on {key}"),
            })?;
        if !open.is_open() {
            return Ok(());
        }
        self.as_bridge(format!("withdrawal of {request} on {key}"), |s, me| {
            s.withdraw_decision(request, me)
        })
    }

    fn update_comment(&self, comment_id: &str, _body: &str) -> TResult<()> {
        Err(TrackerError::refused(
            format!("edit of comment {comment_id}"),
            "the Livela core offers no comment edit (docs/reference/livela-contract.md, missing point)",
        ))
    }

    fn relate(&self, a: &str, b: &str, kind: RelationKind) -> TResult<()> {
        let (ra, rb) = (self.raw(a)?, self.raw(b)?);
        let (holder, rel, target) = match kind {
            // `a blocks b` is held by `b`: b is blocked by a.
            RelationKind::Blocks => {
                if rb.blocked_by.contains(&ra.id) {
                    return Ok(());
                }
                (&rb.id, LivelaRelation::BlockedBy, &ra.id)
            }
            RelationKind::Related => {
                if ra.related_to.contains(&rb.id) || rb.related_to.contains(&ra.id) {
                    return Ok(());
                }
                (&ra.id, LivelaRelation::RelatedTo, &rb.id)
            }
            RelationKind::BlocksImplementation => {
                if !self.store.borrow().holds_implementation_blocks() {
                    return Err(TrackerError::refused(
                        format!("relation {a} blocks {b} through its implementation"),
                        "this Livela keeps no block freed at the merge",
                    ));
                }
                let present = self
                    .store
                    .borrow()
                    .implementation_blockers(&rb.id)
                    .map_err(|e| TrackerError::unreadable(format!("relations of {b}"), e))?;
                if present.contains(&ra.id) {
                    return Ok(());
                }
                return self.as_bridge(format!("relation {a} {kind:?} {b}"), |s, _| {
                    s.add_implementation_block(&rb.id, &ra.id)
                });
            }
            RelationKind::Duplicate => match &ra.duplicate_of {
                Some(d) if *d == rb.id => return Ok(()),
                Some(d) => {
                    return Err(TrackerError::refused(
                        format!("relation {a} Duplicate {b}"),
                        format!("{a} is already a duplicate of {}", self.short_of(d)?),
                    ));
                }
                None => (&ra.id, LivelaRelation::DuplicateOf, &rb.id),
            },
        };
        self.as_bridge(format!("relation {a} {kind:?} {b}"), |s, _| {
            s.add_relation(holder, rel, target)
        })
    }

    fn unrelate(&self, relation_id: &str) -> TResult<()> {
        let mut parts = relation_id.splitn(3, ':');
        let (Some(kind), Some(holder), Some(target)) = (parts.next(), parts.next(), parts.next())
        else {
            return Err(TrackerError::refused(
                "unrelate",
                format!("\"{relation_id}\" is not a relation id"),
            ));
        };
        let project = self.scope()?;
        let not_found = || TrackerError::NotFound {
            what: format!("relation {relation_id}"),
        };
        let item = self.store.borrow().item(holder).map_err(|_| not_found())?;
        if !in_project(&item, &project) {
            return Err(not_found());
        }
        let (kind, present) = match kind {
            "blocked_by" => (
                LivelaRelation::BlockedBy,
                item.blocked_by.iter().any(|x| x == target),
            ),
            "related_to" => (
                LivelaRelation::RelatedTo,
                item.related_to.iter().any(|x| x == target),
            ),
            "duplicate_of" => (
                LivelaRelation::DuplicateOf,
                item.duplicate_of.as_deref() == Some(target),
            ),
            other => {
                return Err(TrackerError::refused(
                    "unrelate",
                    format!("unknown relation kind {other}"),
                ));
            }
        };
        if !present {
            return Err(not_found());
        }
        self.as_bridge(format!("removal of {relation_id}"), |s, _| {
            s.remove_relation(holder, kind, target)
        })
    }

    // Livela counts no open items against a limit: nothing to archive
    // (`docs/reference/livela-contract.md` §7).
    fn archives(&self) -> bool {
        false
    }

    fn archive(&self, _key: &str) -> TResult<()> {
        self.scope()?;
        Ok(())
    }

    fn keeps_html_comments(&self) -> bool {
        // The description and comments are stored as written.
        true
    }

    fn keys_in_text(&self, text: &str) -> Vec<String> {
        let mut keys: Vec<String> = text
            .match_indices("livela://item/")
            .map(|(i, m)| {
                text[i + m.len()..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                    .collect::<String>()
            })
            .filter(|k| !k.is_empty())
            // The item's internal id (`livela://item/01a1…`, what an agent
            // copies from Livela) names it as its short id does.
            .map(|k| self.short_of(&k).unwrap_or(k))
            .collect();
        keys.sort();
        keys.dedup();
        keys
    }

    fn link_pr(&self, key: &str, pr_url: &str, title: &str) -> TResult<()> {
        let id = self.id_of(key)?;
        if self.store.borrow().find_by_web_link(pr_url).contains(&id) {
            return Ok(());
        }
        self.as_bridge(format!("link of {pr_url} on {key}"), |s, _| {
            s.add_web_link(&id, pr_url, title)
        })
    }

    fn unlinks_prs(&self) -> bool {
        self.store.borrow().removes_web_links()
    }

    fn unlink_pr(&self, key: &str, pr_url: &str) -> TResult<()> {
        let id = self.id_of(key)?;
        if !self.store.borrow().find_by_web_link(pr_url).contains(&id) {
            return Ok(());
        }
        self.as_bridge(format!("unlink of {pr_url} from {key}"), |s, _| {
            s.remove_web_link(&id, pr_url)
        })
    }

    fn holds_pr_status(&self) -> bool {
        true
    }

    fn pr_status(&self, key: &str, pr_url: &str) -> TResult<Option<PrStatus>> {
        let raw = self.raw(key)?;
        Ok(raw
            .pr_statuses
            .iter()
            .find(|(url, _)| url == pr_url)
            .and_then(|(_, code)| PrStatus::parse(code)))
    }

    fn record_pr_status(&self, key: &str, pr_url: &str, status: &PrStatus) -> TResult<()> {
        let raw = self.raw(key)?;
        let code = status.code();
        if !self
            .store
            .borrow()
            .find_by_web_link(pr_url)
            .contains(&raw.id)
            || raw
                .pr_statuses
                .iter()
                .any(|(url, c)| url == pr_url && *c == code)
        {
            return Ok(());
        }
        self.as_bridge(format!("status of {pr_url} on {key}"), |s, _| {
            s.set_pr_status(&raw.id, pr_url, &code)
        })
    }

    fn holds_pr_reviews(&self) -> bool {
        self.store.borrow().holds_pr_reviews()
    }

    fn pr_reviews(&self, key: &str, pr_url: &str) -> TResult<Option<PrReviews>> {
        let raw = self.raw(key)?;
        let code = self.store.borrow().pr_reviews(&raw.id, pr_url);
        Ok(code.and_then(|c| PrReviews::parse(&c)))
    }

    fn record_pr_reviews(&self, key: &str, pr_url: &str, reviews: &PrReviews) -> TResult<()> {
        if !self.holds_pr_reviews() {
            return Ok(());
        }
        let raw = self.raw(key)?;
        let code = reviews.code();
        let store = self.store.borrow();
        if !store.find_by_web_link(pr_url).contains(&raw.id)
            || store.pr_reviews(&raw.id, pr_url).as_deref() == Some(code.as_str())
        {
            return Ok(());
        }
        drop(store);
        self.as_bridge(format!("reviews of {pr_url} on {key}"), |s, _| {
            s.set_pr_reviews(&raw.id, pr_url, &code)
        })
    }

    fn candidate_milestones(&self) -> bool {
        self.store.borrow().creates_milestones()
    }

    fn implementation_blocks(&self) -> bool {
        self.store.borrow().holds_implementation_blocks()
    }

    fn holds_release_steps(&self) -> bool {
        self.store.borrow().holds_release_steps()
    }

    fn creates_blocked_steps(&self) -> bool {
        self.store.borrow().creates_blocked_steps()
    }

    fn create_release_step(&self, release: &str, step: &NewStep) -> TResult<Item> {
        let parent = self.id_of(release)?;
        let assignee = step.assignee.as_ref().map(|u| u.id.clone());
        let blockers = step
            .blocked_by
            .iter()
            .map(|k| self.id_of(k))
            .collect::<TResult<Vec<String>>>()?;
        let id = self.as_bridge(format!("release step \"{}\"", step.title), |s, _| {
            if !blockers.is_empty() {
                return s.create_blocked_release_step(
                    &parent,
                    &step.spec,
                    &step.title,
                    &step.description,
                    assignee.as_deref(),
                    &blockers,
                );
            }
            s.create_release_step(
                &parent,
                &step.spec,
                &step.title,
                &step.description,
                assignee.as_deref(),
            )
        })?;
        let raw = self.raw_id(&step.title, &id)?;
        self.item_of(&raw)
    }

    fn release_steps(&self, release: &str) -> TResult<Vec<ReleaseStep>> {
        let parent = self.id_of(release)?;
        let steps = self
            .store
            .borrow()
            .release_steps(&parent)
            .map_err(|e| TrackerError::unreadable(format!("steps of {release}"), e))?;
        steps
            .into_iter()
            .map(|st| {
                let raw = self.raw_id(&st.short_id, &st.id)?;
                Ok(ReleaseStep {
                    item: self.item_of(&raw)?,
                    spec: st.step,
                    writes: st
                        .writes
                        .into_iter()
                        .map(|w| StepWrite {
                            author: self.user_of(&w.author),
                            author_kind: w.author_kind,
                            value: w.value,
                            at: w.at,
                        })
                        .collect(),
                })
            })
            .collect()
    }

    /// In the project, under `parent`.
    fn create_milestone(&self, parent: &str, title: &str, description: &str) -> TResult<Item> {
        let project = self.scope()?;
        let parent = self.id_of(parent)?;
        let id = self.as_bridge(format!("milestone \"{title}\""), |s, _| {
            s.create_milestone(&project.id, title, description, &parent)
        })?;
        let raw = self.raw_id(title, &id)?;
        self.item_of(&raw)
    }
}

#[cfg(test)]
pub(crate) mod tests;
