//! An in-memory tracker for tests: items, relations, comments and links held
//! in memory, every write recorded (an archive too), failures injected by
//! write prefix. Like the real adapters, a write of an unchanged value records
//! nothing.

use std::cell::RefCell;
use std::collections::BTreeMap;

use super::*;
use crate::method::vocabulary::StateKind;

#[derive(Debug, Clone)]
struct Stored {
    item: Item,
    comments: Vec<Comment>,
    links: Vec<String>,
    /// The status recorded for each linked PR, by its URL.
    pr_statuses: BTreeMap<String, PrStatus>,
    /// The reviews mirrored for each linked PR, by its URL.
    pr_reviews: BTreeMap<String, PrReviews>,
    /// The priority it was created with.
    priority: Option<Priority>,
    /// The kind it was created as (a ticket for a seeded item).
    kind: ItemKind,
    /// Its decision requests, oldest first.
    decisions: Vec<Decision>,
    /// A release step's description, `None` for any other item.
    step: Option<StepSpec>,
    /// A release step's result writes, newest first.
    step_writes: Vec<StepWrite>,
}

#[derive(Default)]
pub struct FakeState {
    items: BTreeMap<String, Stored>,
    relations: Vec<(String, String, String, RelationKind)>,
    labels: Vec<String>,
    pub users: Vec<User>,
    pub writes: Vec<String>,
    pub failing_writes: Vec<String>,
    pub unreadable: Vec<String>,
    consolidations_served: Vec<String>,
    next: u64,
}

impl FakeState {
    fn servable(&self, key: &str) -> bool {
        let status = |k: &str| self.items.get(k).and_then(|st| st.item.state.status);
        matches!(status(key), Some(Status::Ready | Status::InProgress))
            && self.relations.iter().all(|(_, a, b, kind)| {
                b != key
                    || match kind {
                        RelationKind::Blocks => status(a).is_none_or(Status::is_resolved),
                        RelationKind::BlocksImplementation => status(a).is_none_or(|s| {
                            matches!(s, Status::ToDeploy | Status::PostDeploy) || s.is_resolved()
                        }),
                        _ => true,
                    }
            })
    }

    /// Before each write, what the one before it let an agent be given.
    fn note_served(&mut self) {
        let served: Vec<String> = self
            .items
            .iter()
            .filter(|(_, st)| {
                st.step
                    .as_ref()
                    .is_some_and(|s| s.kind == StepKind::Consolidation)
            })
            .map(|(k, _)| k.clone())
            .filter(|k| self.servable(k) && !self.consolidations_served.contains(k))
            .collect();
        self.consolidations_served.extend(served);
    }

    /// Make `key` a child of `parent` (as the tracker would show it).
    pub fn set_parent(&mut self, key: &str, parent: &str) {
        if let Some(st) = self.items.get_mut(key) {
            st.item.parent = Some(parent.to_string());
        }
    }
}

pub struct FakeTracker {
    pub team: String,
    pub bridge: User,
    /// The team's status names: the canonical ones unless a test removes one.
    pub status_names: Vec<String>,
    /// Whether it archives, as a tracker with an open-item limit does
    /// (true by default); false plays a tracker without one.
    pub archiving: bool,
    /// The tracker's projects, by name; `None` plays a tracker that places
    /// no item in a project (the key is ignored).
    pub projects: Option<Vec<String>>,
    /// Whether it groups a candidate's QA items in a milestone (false by
    /// default, as Linear); true plays Livela.
    pub milestones: bool,
    /// Whether it holds decision requests (false by default, as Linear);
    /// true plays Livela.
    pub decisions: bool,
    /// Whether it holds release steps (false by default, as Linear); true
    /// plays Livela (ASDLC-RM8S).
    pub release_steps: bool,
    /// Whether it creates a step with its blockers in one write and gives a
    /// step the status To Deploy (false by default); true plays a Livela
    /// runner that does (ASDLC-AW5J). As Livela, it then keeps one block per
    /// pair of items: a block laid again with another kind changes its kind.
    pub blocked_steps: bool,
    /// Whether it keeps blocks freed at the blocker's merge (false by
    /// default, as Linear); true plays a Livela that keeps them.
    pub implementation_blocks: bool,
    /// Whether an implementation block is listed among `blocked_by` as well
    /// as `blocked_by_implementation`, under the same relation id (false by
    /// default); true plays Livela, which keeps such a block as a
    /// `blocked_by` entry with a kind (ASDLC-QFSB).
    pub implementation_in_blocked_by: bool,
    /// Whether it removes a PR's link from an item (true by default); false
    /// plays a tracker, or a Livela runner, that cannot.
    pub unlinking: bool,
    pub state: RefCell<FakeState>,
}

impl Default for FakeTracker {
    fn default() -> Self {
        FakeTracker::new("ABC")
    }
}

impl FakeTracker {
    pub fn new(team: &str) -> FakeTracker {
        FakeTracker {
            team: team.to_string(),
            bridge: User {
                id: "u-bridge".into(),
                name: "spl-asdlc".into(),
            },
            status_names: Status::ALL.iter().map(|s| s.name().to_string()).collect(),
            archiving: true,
            projects: Some(Vec::new()),
            milestones: false,
            decisions: false,
            release_steps: false,
            blocked_steps: false,
            implementation_blocks: false,
            implementation_in_blocked_by: false,
            unlinking: true,
            state: RefCell::new(FakeState::default()),
        }
    }

    /// Create a label as if a person had: no write is recorded.
    pub fn seed_label(&self, name: &str) {
        let mut s = self.state.borrow_mut();
        if !s.labels.iter().any(|l| l == name) {
            s.labels.push(name.to_string());
        }
    }

    /// The angle labels of a configuration, as its bridge's first tick
    /// leaves them (spec 04 §3): a test of a later tick starts with them.
    pub fn seed_angle_labels(&self, config: &crate::config::Config) {
        for a in &config.review.angles {
            self.seed_label(&crate::method::vocabulary::angle_label(&a.key));
        }
    }

    /// Put an item in the tracker as if a person had created it.
    pub fn seed(&self, key: &str, title: &str, description: &str, status: Status, labels: &[&str]) {
        let item = Item {
            id: format!("id-{key}"),
            key: key.to_string(),
            title: title.to_string(),
            description: description.to_string(),
            url: format!("https://tracker.test/{key}"),
            state: ItemState::of(status),
            labels: labels.iter().map(|s| s.to_string()).collect(),
            assignee: None,
            parent: None,
            archived: false,
        };
        self.state.borrow_mut().items.insert(
            key.to_string(),
            Stored {
                item,
                comments: Vec::new(),
                links: Vec::new(),
                pr_statuses: BTreeMap::new(),
                pr_reviews: BTreeMap::new(),
                priority: None,
                kind: ItemKind::Ticket,
                decisions: Vec::new(),
                step: None,
                step_writes: Vec::new(),
            },
        );
    }

    /// Someone writes a release step's result, as through the tracker's
    /// own tool: no write of the bridge is recorded. Newest first.
    pub fn give_step_result(
        &self,
        key: &str,
        author: &User,
        author_kind: Option<AuthorKind>,
        value: serde_json::Value,
    ) {
        let mut s = self.state.borrow_mut();
        s.next += 1;
        let at = s.next as i64;
        let st = s.items.get_mut(key).expect("a release step");
        assert!(st.step.is_some(), "{key} is not a release step");
        st.step_writes.insert(
            0,
            StepWrite {
                value,
                author: author.clone(),
                author_kind,
                at,
            },
        );
    }

    /// A person answers a decision request: no write is recorded.
    pub fn answer_decision(&self, key: &str, request: &str, answer: &str) {
        let mut s = self.state.borrow_mut();
        let st = s.items.get_mut(key).expect("a seeded item");
        let d = st
            .decisions
            .iter_mut()
            .find(|d| d.id == request)
            .expect("a decision request");
        d.answer = Some(answer.to_string());
    }

    /// The decision requests of an item, as stored.
    pub fn decisions_of(&self, key: &str) -> Vec<Decision> {
        self.state.borrow().items[key].decisions.clone()
    }

    pub fn item(&self, key: &str) -> Item {
        self.state.borrow().items[key].item.clone()
    }

    /// The kind the item was created as (a ticket for a seeded item).
    pub fn kind(&self, key: &str) -> ItemKind {
        self.state.borrow().items[key].kind
    }

    /// Make a seeded item a task, as a person may in the tracker.
    pub fn set_kind(&self, key: &str, kind: ItemKind) {
        self.state.borrow_mut().items.get_mut(key).unwrap().kind = kind;
    }

    /// The priority the item was created with (`None` for a seeded item).
    pub fn priority(&self, key: &str) -> Option<Priority> {
        self.state.borrow().items[key].priority
    }

    /// The tracker rewrites the markdown it stores (Linear normalises a
    /// `- ` bullet to `* `, for one): the item's description becomes `f` of
    /// it, and no write is recorded.
    pub fn restyle(&self, key: &str, f: impl FnOnce(&str) -> String) {
        let mut s = self.state.borrow_mut();
        let st = s.items.get_mut(key).expect("a seeded item");
        st.item.description = f(&st.item.description);
    }

    /// Someone other than the bridge (the agent served the item, a person)
    /// moves it to `status`: no write of the bridge is recorded.
    pub fn moved_by_someone(&self, key: &str, status: Status) {
        let mut s = self.state.borrow_mut();
        let st = s.items.get_mut(key).expect("a seeded item");
        st.item.state = ItemState::of(status);
    }

    pub fn writes(&self) -> Vec<String> {
        self.state.borrow().writes.clone()
    }

    pub fn fail_writes_starting_with(&self, prefix: &str) {
        self.state
            .borrow_mut()
            .failing_writes
            .push(prefix.to_string());
    }

    pub fn clear_failing_writes(&self) {
        self.state.borrow_mut().failing_writes.clear();
    }

    /// Reads of this key (or lists of this label) answer `Unreadable`.
    pub fn make_unreadable(&self, key: &str) {
        self.state.borrow_mut().unreadable.push(key.to_string());
    }

    /// A comment from someone other than the bridge.
    pub fn human_comment(&self, key: &str, author: &str, body: &str) {
        let mut s = self.state.borrow_mut();
        s.next += 1;
        let id = format!("c{}", s.next);
        if let Some(st) = s.items.get_mut(key) {
            st.comments.push(Comment {
                id,
                author: Some(User {
                    id: format!("u-{author}"),
                    name: author.to_string(),
                }),
                by_bridge: false,
                by_person: true,
                body: body.to_string(),
            });
        }
    }

    /// A comment from an agent (or an app) other than the bridge: no
    /// person's.
    pub fn agent_comment(&self, key: &str, author: &str, body: &str) {
        let mut s = self.state.borrow_mut();
        s.next += 1;
        let id = format!("c{}", s.next);
        if let Some(st) = s.items.get_mut(key) {
            st.comments.push(Comment {
                id,
                author: Some(User {
                    id: format!("u-{author}"),
                    name: author.to_string(),
                }),
                by_bridge: false,
                by_person: false,
                body: body.to_string(),
            });
        }
    }

    pub fn link(&self, key: &str, url: &str) {
        if let Some(st) = self.state.borrow_mut().items.get_mut(key) {
            st.links.push(url.to_string());
        }
    }

    /// A person removes the link of a PR from an item.
    pub fn unlink(&self, key: &str, url: &str) {
        if let Some(st) = self.state.borrow_mut().items.get_mut(key) {
            st.links.retain(|l| l != url);
        }
    }

    /// Whether an agent asking for its next item now is given `key`: Ready
    /// or In Progress, and every block freed.
    pub fn servable(&self, key: &str) -> bool {
        self.state.borrow().servable(key)
    }

    /// The consolidation steps an agent would have been given had it asked
    /// right after any of the writes so far but the last.
    pub fn consolidations_served(&self) -> Vec<String> {
        self.state.borrow().consolidations_served.clone()
    }

    fn record(&self, line: String) -> TResult<()> {
        let mut s = self.state.borrow_mut();
        s.note_served();
        if s.failing_writes
            .iter()
            .any(|p| line.starts_with(p.as_str()))
        {
            s.writes.push(format!("REFUSED {line}"));
            return Err(TrackerError::refused(line, "injected failure"));
        }
        s.writes.push(line);
        Ok(())
    }

    fn read(&self, key: &str) -> TResult<Stored> {
        let s = self.state.borrow();
        if s.unreadable.iter().any(|k| k == key) {
            return Err(TrackerError::unreadable(key, "injected outage"));
        }
        s.items
            .get(key)
            .cloned()
            .ok_or_else(|| TrackerError::NotFound {
                what: key.to_string(),
            })
    }

    fn with<T>(&self, key: &str, f: impl FnOnce(&mut Stored) -> T) -> TResult<T> {
        let mut s = self.state.borrow_mut();
        let st = s.items.get_mut(key).ok_or_else(|| TrackerError::NotFound {
            what: key.to_string(),
        })?;
        Ok(f(st))
    }
}

impl Tracker for FakeTracker {
    /// Unreadable when `make_unreadable("identity")` (an outage).
    fn identity(&self) -> TResult<User> {
        if self
            .state
            .borrow()
            .unreadable
            .iter()
            .any(|k| k == "identity")
        {
            return Err(TrackerError::unreadable("identity", "injected outage"));
        }
        Ok(self.bridge.clone())
    }

    fn team_key(&self) -> TResult<String> {
        Ok(self.team.clone())
    }

    fn project(&self, reference: &str) -> TResult<Option<String>> {
        let Some(projects) = &self.projects else {
            return Ok(None);
        };
        projects
            .iter()
            .find(|p| p.eq_ignore_ascii_case(reference))
            .map(|p| Some(p.clone()))
            .ok_or_else(|| TrackerError::NotFound {
                what: format!("project {reference} in team {}", self.team),
            })
    }

    fn status_names(&self) -> TResult<Vec<String>> {
        Ok(self.status_names.clone())
    }

    fn user(&self, reference: &str) -> TResult<User> {
        if reference == self.bridge.name || reference == self.bridge.id {
            return Ok(self.bridge.clone());
        }
        self.state
            .borrow()
            .users
            .iter()
            .find(|u| u.id == reference || u.name.eq_ignore_ascii_case(reference))
            .cloned()
            .ok_or_else(|| TrackerError::NotFound {
                what: format!("user {reference}"),
            })
    }

    fn get(&self, key: &str) -> TResult<Item> {
        self.read(key).map(|s| s.item)
    }

    fn relations(&self, key: &str) -> TResult<Relations> {
        self.read(key)?;
        let s = self.state.borrow();
        let mut out = Relations::default();
        for (id, a, b, kind) in &s.relations {
            let rel = |other: &str| Relation {
                id: id.clone(),
                other: other.to_string(),
            };
            match kind {
                RelationKind::Blocks if a == key => out.blocks.push(rel(b)),
                RelationKind::Blocks if b == key => out.blocked_by.push(rel(a)),
                RelationKind::BlocksImplementation if b == key => {
                    out.blocked_by_implementation.push(rel(a));
                    if self.implementation_in_blocked_by {
                        out.blocked_by.push(rel(a));
                    }
                }
                RelationKind::Related if a == key => out.related.push(rel(b)),
                RelationKind::Related if b == key => out.related.push(rel(a)),
                RelationKind::Duplicate if a == key => out.duplicates.push(rel(b)),
                RelationKind::Duplicate if b == key => out.duplicates.push(rel(a)),
                _ => {}
            }
        }
        Ok(out)
    }

    fn comments(&self, key: &str) -> TResult<Vec<Comment>> {
        self.read(key).map(|s| s.comments)
    }

    fn children(&self, key: &str) -> TResult<Vec<Item>> {
        self.read(key)?;
        Ok(self
            .state
            .borrow()
            .items
            .values()
            .filter(|s| s.item.parent.as_deref() == Some(key))
            .map(|s| s.item.clone())
            .collect())
    }

    fn list_by_label(&self, label: &str) -> TResult<Vec<Item>> {
        if self.state.borrow().unreadable.iter().any(|k| k == label) {
            return Err(TrackerError::unreadable(label, "injected outage"));
        }
        Ok(self
            .state
            .borrow()
            .items
            .values()
            .filter(|s| s.item.labels.iter().any(|l| l == label))
            .map(|s| s.item.clone())
            .collect())
    }

    fn list_by_status(&self, status: Status) -> TResult<Vec<Item>> {
        let name = status.to_string();
        if self.state.borrow().unreadable.contains(&name) {
            return Err(TrackerError::unreadable(name, "injected outage"));
        }
        Ok(self
            .state
            .borrow()
            .items
            .values()
            .filter(|s| s.item.state.status == Some(status))
            .map(|s| s.item.clone())
            .collect())
    }

    fn items_linked_to_pr(&self, pr_url: &str) -> TResult<Vec<String>> {
        Ok(self
            .state
            .borrow()
            .items
            .values()
            .filter(|s| s.links.iter().any(|l| l == pr_url))
            .map(|s| s.item.key.clone())
            .collect())
    }

    fn label_exists(&self, name: &str) -> TResult<bool> {
        Ok(self.state.borrow().labels.iter().any(|l| l == name))
    }

    fn ensure_label(&self, name: &str) -> TResult<()> {
        if self.state.borrow().labels.iter().any(|l| l == name) {
            return Ok(());
        }
        self.record(format!("ensure-label {name}"))?;
        self.state.borrow_mut().labels.push(name.to_string());
        Ok(())
    }

    fn create_item(&self, new: &NewItem) -> TResult<Item> {
        self.record(format!("create {} [{}]", new.title, new.status))?;
        let key = {
            let mut s = self.state.borrow_mut();
            s.next += 1;
            format!("{}-{}", self.team, 1000 + s.next)
        };
        self.seed(&key, &new.title, &new.description, new.status, &[]);
        self.with(&key, |st| {
            st.item.labels = new.labels.clone();
            st.item.assignee = new.assignee.clone();
            st.item.parent = new.parent.clone();
            st.priority = new.priority;
            st.kind = new.kind;
        })?;
        Ok(self.item(&key))
    }

    fn candidate_milestones(&self) -> bool {
        self.milestones
    }

    fn holds_release_steps(&self) -> bool {
        self.release_steps
    }

    fn creates_blocked_steps(&self) -> bool {
        self.blocked_steps
    }

    fn create_release_step(&self, release: &str, step: &NewStep) -> TResult<Item> {
        if !self.release_steps {
            return Err(TrackerError::refused(&step.title, "no release steps"));
        }
        self.read(release)?;
        if !step.blocked_by.is_empty() && !self.blocked_steps {
            return Err(TrackerError::refused(
                &step.title,
                "no step created already blocked",
            ));
        }
        for b in &step.blocked_by {
            self.read(b)?;
        }
        let blocked = match step.blocked_by.as_slice() {
            [] => String::new(),
            keys => format!(" blocked by {}", keys.join(", ")),
        };
        self.record(format!(
            "create step {} under {release}{blocked}",
            step.title
        ))?;
        let key = {
            let mut s = self.state.borrow_mut();
            s.next += 1;
            format!("{}-{}", self.team, 1000 + s.next)
        };
        self.seed(&key, &step.title, &step.description, Status::Ready, &[]);
        self.with(&key, |st| {
            st.item.assignee = step.assignee.clone();
            st.item.parent = Some(release.to_string());
            st.kind = ItemKind::Task;
            st.step = Some(step.spec.clone());
        })?;
        let mut s = self.state.borrow_mut();
        for b in &step.blocked_by {
            s.next += 1;
            let id = format!("r{}", s.next);
            s.relations.push((
                id,
                b.clone(),
                key.clone(),
                RelationKind::BlocksImplementation,
            ));
        }
        drop(s);
        Ok(self.item(&key))
    }

    fn release_steps(&self, release: &str) -> TResult<Vec<ReleaseStep>> {
        if !self.release_steps {
            return Ok(Vec::new());
        }
        self.read(release)?;
        let s = self.state.borrow();
        let mut steps: Vec<(u64, ReleaseStep)> = s
            .items
            .values()
            .filter(|st| st.item.parent.as_deref() == Some(release))
            .filter_map(|st| {
                let spec = st.step.clone()?;
                let n = st.item.key.rsplit('-').next()?.parse().ok()?;
                Some((
                    n,
                    ReleaseStep {
                        item: st.item.clone(),
                        spec,
                        writes: st.step_writes.clone(),
                    },
                ))
            })
            .collect();
        steps.sort_by_key(|(n, _)| *n);
        Ok(steps.into_iter().map(|(_, st)| st).collect())
    }

    fn create_milestone(&self, parent: &str, title: &str, description: &str) -> TResult<Item> {
        if !self.milestones {
            return Err(TrackerError::refused(title, "no milestones"));
        }
        self.read(parent)?;
        self.record(format!("create milestone {title} under {parent}"))?;
        let key = {
            let mut s = self.state.borrow_mut();
            s.next += 1;
            format!("{}-{}", self.team, 1000 + s.next)
        };
        self.seed(&key, title, description, Status::Ready, &[]);
        self.with(&key, |st| {
            // Its status is the tracker's, derived: none of the method's.
            st.item.state = ItemState {
                name: "Open".into(),
                status: None,
                kind: StateKind::Unknown,
            };
            st.item.parent = Some(parent.to_string());
        })?;
        Ok(self.item(&key))
    }

    fn update_description(&self, key: &str, description: &str) -> TResult<()> {
        if self.read(key)?.item.description == description {
            return Ok(());
        }
        self.record(format!("describe {key}"))?;
        self.with(key, |st| st.item.description = description.to_string())
    }

    fn add_label(&self, key: &str, label: &str) -> TResult<()> {
        if self.read(key)?.item.labels.iter().any(|l| l == label) {
            return Ok(());
        }
        self.record(format!("label {key} +{label}"))?;
        self.with(key, |st| {
            if !st.item.labels.iter().any(|l| l == label) {
                st.item.labels.push(label.to_string());
            }
        })
    }

    fn remove_label(&self, key: &str, label: &str) -> TResult<()> {
        if !self.read(key)?.item.labels.iter().any(|l| l == label) {
            return Ok(());
        }
        self.record(format!("label {key} -{label}"))?;
        self.with(key, |st| st.item.labels.retain(|l| l != label))
    }

    fn is_task(&self, key: &str) -> TResult<bool> {
        self.read(key)?;
        Ok(self.kind(key) == ItemKind::Task)
    }

    fn make_ticket(&self, key: &str) -> TResult<()> {
        if !self.is_task(key)? {
            return Ok(());
        }
        self.record(format!("type {key} ticket"))?;
        self.with(key, |st| st.kind = ItemKind::Ticket)
    }

    fn set_status(
        &self,
        key: &str,
        status: Status,
        assignee: Option<Option<&User>>,
    ) -> TResult<()> {
        let current = self.read(key)?.item;
        // A step born blocked is To Deploy once its report is taken.
        let step = self.blocked_steps
            && status == Status::ToDeploy
            && self
                .state
                .borrow()
                .items
                .get(key)
                .is_some_and(|st| st.step.is_some());
        if self.kind(key) == ItemKind::Task && !ItemKind::Task.holds(status) && !step {
            return Err(TrackerError::refused(
                key,
                format!("a task has no status {status}"),
            ));
        }
        let assignee =
            assignee.filter(|a| a.map(|u| &u.id) != current.assignee.as_ref().map(|u| &u.id));
        if current.state.status == Some(status) && assignee.is_none() {
            return Ok(());
        }
        let who = match assignee {
            None => String::new(),
            Some(None) => " (unassigned)".into(),
            Some(Some(u)) => format!(" (assigned {})", u.name),
        };
        self.record(format!("status {key} {status}{who}"))?;
        self.with(key, |st| {
            st.item.state = ItemState {
                name: status.name().to_string(),
                status: Some(status),
                kind: StateKind::of(status),
            };
            if let Some(a) = assignee {
                st.item.assignee = a.cloned();
            }
        })
    }

    fn assign(&self, key: &str, user: Option<&User>) -> TResult<()> {
        if self.read(key)?.item.assignee.as_ref().map(|u| &u.id) == user.map(|u| &u.id) {
            return Ok(());
        }
        self.record(format!(
            "assign {key} {}",
            user.map(|u| u.name.as_str()).unwrap_or("(nobody)")
        ))?;
        self.with(key, |st| st.item.assignee = user.cloned())
    }

    fn comment(&self, key: &str, body: &str) -> TResult<Comment> {
        self.read(key)?;
        self.record(format!(
            "comment {key} {}",
            body.lines().next().unwrap_or("")
        ))?;
        let id = {
            let mut s = self.state.borrow_mut();
            s.next += 1;
            format!("c{}", s.next)
        };
        let c = Comment {
            id,
            author: Some(self.bridge.clone()),
            by_bridge: true,
            by_person: false,
            body: body.to_string(),
        };
        self.with(key, |st| st.comments.push(c.clone()))?;
        Ok(c)
    }

    fn update_comment(&self, comment_id: &str, body: &str) -> TResult<()> {
        self.record(format!("edit-comment {comment_id}"))?;
        let mut s = self.state.borrow_mut();
        for st in s.items.values_mut() {
            if let Some(c) = st.comments.iter_mut().find(|c| c.id == comment_id) {
                c.body = body.to_string();
                return Ok(());
            }
        }
        Err(TrackerError::NotFound {
            what: format!("comment {comment_id}"),
        })
    }

    fn implementation_blocks(&self) -> bool {
        self.implementation_blocks
    }

    fn relate(&self, a: &str, b: &str, kind: RelationKind) -> TResult<()> {
        self.read(a)?;
        self.read(b)?;
        if kind == RelationKind::BlocksImplementation && !self.implementation_blocks {
            return Err(TrackerError::refused(
                format!("relate {a} {kind:?} {b}"),
                "this tracker keeps no block freed at the merge",
            ));
        }
        let exists = self.state.borrow().relations.iter().any(|(_, x, y, k)| {
            *k == kind
                && ((x == a && y == b)
                    || (!matches!(
                        kind,
                        RelationKind::Blocks | RelationKind::BlocksImplementation
                    ) && x == b
                        && y == a))
        });
        if exists {
            return Ok(());
        }
        self.record(format!("relate {a} {kind:?} {b}"))?;
        let mut s = self.state.borrow_mut();
        let block = |k: RelationKind| {
            matches!(k, RelationKind::Blocks | RelationKind::BlocksImplementation)
        };
        if self.blocked_steps
            && block(kind)
            && let Some(r) = s
                .relations
                .iter_mut()
                .find(|(_, x, y, k)| block(*k) && x == a && y == b)
        {
            r.3 = kind;
            return Ok(());
        }
        s.next += 1;
        let id = format!("r{}", s.next);
        s.relations.push((id, a.to_string(), b.to_string(), kind));
        Ok(())
    }

    fn unrelate(&self, relation_id: &str) -> TResult<()> {
        if relation_id.is_empty() {
            return Err(TrackerError::refused("unrelate", "no relation id"));
        }
        if !self
            .state
            .borrow()
            .relations
            .iter()
            .any(|(id, ..)| id == relation_id)
        {
            return Err(TrackerError::NotFound {
                what: format!("relation {relation_id}"),
            });
        }
        self.record(format!("unrelate {relation_id}"))?;
        self.state
            .borrow_mut()
            .relations
            .retain(|(id, ..)| id != relation_id);
        Ok(())
    }

    fn keys_in_text(&self, text: &str) -> Vec<String> {
        let mut keys: Vec<String> = text
            .match_indices("https://tracker.test/")
            .map(|(i, m)| {
                text[i + m.len()..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                    .collect::<String>()
            })
            .filter(|k| !k.is_empty())
            .collect();
        keys.sort();
        keys.dedup();
        keys
    }

    fn archives(&self) -> bool {
        self.archiving
    }

    fn archive(&self, key: &str) -> TResult<()> {
        if !self.archiving || self.read(key)?.item.archived {
            return Ok(());
        }
        self.record(format!("archive {key}"))?;
        self.with(key, |st| st.item.archived = true)
    }

    fn link_pr(&self, key: &str, pr_url: &str, _title: &str) -> TResult<()> {
        if self.read(key)?.links.iter().any(|l| l == pr_url) {
            return Ok(());
        }
        self.record(format!("link {key} {pr_url}"))?;
        self.with(key, |st| {
            if !st.links.iter().any(|l| l == pr_url) {
                st.links.push(pr_url.to_string());
            }
        })
    }

    fn unlinks_prs(&self) -> bool {
        self.unlinking
    }

    fn unlink_pr(&self, key: &str, pr_url: &str) -> TResult<()> {
        if !self.unlinking {
            return Err(TrackerError::refused(
                format!("link of {pr_url} on {key}"),
                "this tracker removes no PR link",
            ));
        }
        if !self.read(key)?.links.iter().any(|l| l == pr_url) {
            return Ok(());
        }
        self.record(format!("unlink {key} {pr_url}"))?;
        self.with(key, |st| st.links.retain(|l| l != pr_url))
    }

    fn holds_pr_status(&self) -> bool {
        true
    }

    fn pr_status(&self, key: &str, pr_url: &str) -> TResult<Option<PrStatus>> {
        Ok(self.read(key)?.pr_statuses.get(pr_url).cloned())
    }

    fn record_pr_status(&self, key: &str, pr_url: &str, status: &PrStatus) -> TResult<()> {
        let st = self.read(key)?;
        if !st.links.iter().any(|l| l == pr_url) || st.pr_statuses.get(pr_url) == Some(status) {
            return Ok(());
        }
        self.record(format!("pr status {key} {pr_url} {}", status.code()))?;
        self.with(key, |st| {
            st.pr_statuses.insert(pr_url.to_string(), status.clone());
        })
    }

    fn holds_pr_reviews(&self) -> bool {
        true
    }

    fn pr_reviews(&self, key: &str, pr_url: &str) -> TResult<Option<PrReviews>> {
        Ok(self.read(key)?.pr_reviews.get(pr_url).cloned())
    }

    fn record_pr_reviews(&self, key: &str, pr_url: &str, reviews: &PrReviews) -> TResult<()> {
        let st = self.read(key)?;
        if !st.links.iter().any(|l| l == pr_url) || st.pr_reviews.get(pr_url) == Some(reviews) {
            return Ok(());
        }
        self.record(format!("pr reviews {key} {pr_url} {}", reviews.code()))?;
        self.with(key, |st| {
            st.pr_reviews.insert(pr_url.to_string(), reviews.clone());
        })
    }

    fn holds_decisions(&self) -> bool {
        self.decisions
    }

    fn decisions(&self, key: &str) -> TResult<Vec<Decision>> {
        Ok(self.read(key)?.decisions)
    }

    fn request_decision(&self, key: &str, question: &str) -> TResult<String> {
        if !self.decisions {
            return Err(TrackerError::refused(
                format!("decision request on {key}"),
                "this tracker has no decision requests",
            ));
        }
        self.read(key)?;
        self.record(format!(
            "decision {key} {}",
            question.lines().next().unwrap_or("")
        ))?;
        let id = {
            let mut s = self.state.borrow_mut();
            s.next += 1;
            format!("d{}", s.next)
        };
        let d = Decision {
            id: id.clone(),
            question: question.to_string(),
            by_bridge: true,
            answer: None,
            withdrawn: false,
        };
        self.with(key, |st| st.decisions.push(d))?;
        Ok(id)
    }

    fn withdraw_decision(&self, key: &str, request: &str) -> TResult<()> {
        if !self.decisions {
            return Err(TrackerError::refused(
                format!("withdraw decision {request} on {key}"),
                "this tracker has no decision requests",
            ));
        }
        let st = self.read(key)?;
        let d = st
            .decisions
            .iter()
            .find(|d| d.id == request)
            .ok_or_else(|| TrackerError::NotFound {
                what: format!("decision {request}"),
            })?;
        if !d.is_open() {
            return Ok(());
        }
        self.record(format!("withdraw decision {key} {request}"))?;
        self.with(key, |st| {
            if let Some(d) = st.decisions.iter_mut().find(|d| d.id == request) {
                d.withdrawn = true;
            }
        })
    }
}

#[cfg(test)]
mod step_tests {
    use super::*;

    /// ASDLC-RM8S: the fake holds release steps as Livela does, in
    /// creation order, each with its writes newest first.
    #[test]
    fn the_fake_holds_release_steps_in_creation_order() {
        let t = FakeTracker {
            release_steps: true,
            ..FakeTracker::default()
        };
        t.seed("ABC-1", "v1.0.0", "", Status::InProgress, &[]);
        let new = |spec: StepSpec| NewStep {
            title: format!("{:?}", spec.kind),
            spec,
            description: String::new(),
            assignee: None,
            blocked_by: Vec::new(),
        };
        let a = t
            .create_release_step("ABC-1", &new(StepSpec::angle("qa", "v1.0.0-rc.1")))
            .unwrap();
        let c = t
            .create_release_step("ABC-1", &new(StepSpec::consolidation("v1.0.0-rc.1")))
            .unwrap();
        let owner = User {
            id: "u-owner".into(),
            name: "owner".into(),
        };
        t.give_step_result(
            &c.key,
            &owner,
            Some(AuthorKind::Human),
            serde_json::json!(1),
        );
        t.give_step_result(
            &c.key,
            &owner,
            Some(AuthorKind::Human),
            serde_json::json!(2),
        );
        let steps = t.release_steps("ABC-1").unwrap();
        assert_eq!(
            steps.iter().map(|s| s.item.key.clone()).collect::<Vec<_>>(),
            vec![a.key, c.key]
        );
        assert_eq!(steps[1].result(), Some(&serde_json::json!(2)));
        assert_eq!(steps[1].writes.len(), 2);
    }

    #[test]
    fn a_fake_without_release_steps_refuses_them() {
        let t = FakeTracker::default();
        t.seed("ABC-1", "v1.0.0", "", Status::InProgress, &[]);
        assert!(!t.holds_release_steps());
        assert!(
            t.create_release_step(
                "ABC-1",
                &NewStep {
                    spec: StepSpec::consolidation("v1.0.0-rc.1"),
                    title: "Verdict".into(),
                    description: String::new(),
                    assignee: None,
                    blocked_by: Vec::new(),
                },
            )
            .is_err()
        );
    }
}
