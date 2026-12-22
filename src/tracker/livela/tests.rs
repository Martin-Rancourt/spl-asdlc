//! The Livela adapter on an in-memory store that keeps the contract's
//! rules: projects whose prefix their items' short ids carry, ticket statuses
//! by canonical name, relations held by one side, web links, participants,
//! and a fact signed by the current author for every write, as the core's
//! log does. The glue for the real store is verified against the Livela core
//! (`docs/setup/tracker-livela.md`).

use super::*;
use std::collections::BTreeMap;
use std::rc::Rc;

const STATUSES: [&str; 9] = [
    "Triage",
    "Backlog",
    "Ready",
    "In Progress",
    "In Review",
    "To Deploy",
    "Post Deploy",
    "Done",
    "Canceled",
];

pub(crate) struct MemStore {
    /// `TD` and `QA`, two projects of one store.
    projects: Vec<LivelaProject>,
    items: BTreeMap<String, LivelaItem>,
    participants: BTreeMap<String, String>,
    next: u64,
    author: String,
    /// `(author, write)`, as the core's fact log signs them.
    pub(crate) facts: Vec<(String, String)>,
    /// The priority each ticket was created with.
    priorities: BTreeMap<String, Option<u8>>,
    /// A status the ticket type lacks, for the refusal tests.
    lacks: Option<&'static str>,
    /// Whether it creates milestones and keeps PR reviews (LVL-TCAY).
    milestones: bool,
    /// Whether it creates tasks (ASDLC-TDXM), and the ids of those it did.
    tasks: bool,
    created_tasks: Vec<String>,
    /// The reviews recorded for each `(item id, PR url)`.
    reviews: BTreeMap<(String, String), String>,
    /// Whether it raises decision requests (ASDLC-G8M2), and those raised,
    /// by item id.
    decides: bool,
    decisions: Vec<(String, LivelaDecision)>,
    /// The participants it says are persons; `None`: it does not say.
    humans: Option<Vec<String>>,
    /// Whether it removes no web link, as a runner that does not offer it
    /// yet (ASDLC-85SU).
    keeps_links: bool,
    /// Whether it holds release steps (ASDLC-RM8S), and those created, by
    /// release id.
    steps: bool,
    step_items: Vec<(String, LivelaStep)>,
    /// Whether it creates steps already blocked (ASDLC-AW5J), and the
    /// implementation blockers written with each, by step id.
    blocked_steps: bool,
    step_blockers: BTreeMap<String, Vec<String>>,
    /// Whether its short ids' codes end with a letter (`TD-001T`), as the
    /// core's do, rather than digits only (ASDLC-5YDU).
    letter_codes: bool,
}

impl Default for MemStore {
    fn default() -> Self {
        let project = |prefix: &str, name: &str| LivelaProject {
            id: format!("project-{}", prefix.to_lowercase()),
            prefix: prefix.into(),
            name: name.into(),
        };
        MemStore {
            projects: vec![project("TD", "Delivery"), project("QA", "Quality")],
            items: BTreeMap::new(),
            participants: BTreeMap::new(),
            next: 0,
            author: "runner".into(),
            facts: Vec::new(),
            priorities: BTreeMap::new(),
            lacks: None,
            milestones: false,
            tasks: false,
            created_tasks: Vec::new(),
            reviews: BTreeMap::new(),
            decides: false,
            decisions: Vec::new(),
            humans: None,
            keeps_links: false,
            steps: false,
            step_items: Vec::new(),
            blocked_steps: false,
            step_blockers: BTreeMap::new(),
            letter_codes: false,
        }
    }
}

impl MemStore {
    /// A store whose short ids' codes carry a letter, as the core's do.
    pub(crate) fn with_letter_codes() -> MemStore {
        MemStore {
            letter_codes: true,
            ..MemStore::default()
        }
    }

    fn short_id(&self, prefix: &str, id: &str) -> String {
        if self.letter_codes {
            format!("{prefix}-{}T", &id[5..])
        } else {
            format!("{prefix}-{}", &id[4..])
        }
    }

    fn id(&mut self) -> String {
        self.next += 1;
        format!("{:08}", self.next)
    }

    fn fact(&mut self, what: String) {
        self.facts.push((self.author.clone(), what));
    }
}

impl LivelaStore for MemStore {
    fn bridge_participant(&mut self) -> Result<String, String> {
        if let Some(id) = self.existing_bridge_participant() {
            return Ok(id);
        }
        let id = format!("p-{}", self.id());
        self.participants.insert(id.clone(), PARTICIPANT.into());
        self.fact(format!("participant {id}"));
        Ok(id)
    }
    fn existing_bridge_participant(&self) -> Option<String> {
        self.participants
            .iter()
            .find(|(_, n)| *n == PARTICIPANT)
            .map(|(id, _)| id.clone())
    }
    fn swap_author(&mut self, participant: &str) -> String {
        std::mem::replace(&mut self.author, participant.to_string())
    }
    fn participants_named(&self, name: &str) -> Vec<(String, String)> {
        self.participants
            .iter()
            .filter(|(_, n)| *n == name)
            .map(|(i, n)| (i.clone(), n.clone()))
            .collect()
    }
    fn participant_name(&self, id: &str) -> Option<String> {
        self.participants.get(id).cloned()
    }
    fn participant_is_human(&self, id: &str) -> Option<bool> {
        self.humans.as_ref().map(|h| h.iter().any(|x| x == id))
    }
    fn project(&self, reference: &str) -> Result<Option<LivelaProject>, String> {
        let found: Vec<&LivelaProject> = self
            .projects
            .iter()
            .filter(|p| {
                p.id == reference || p.prefix.eq_ignore_ascii_case(reference) || p.name == reference
            })
            .collect();
        match found.as_slice() {
            [] => Ok(None),
            [p] => Ok(Some((*p).clone())),
            _ => Err(format!("{} projects answer to {reference}", found.len())),
        }
    }
    fn resolve(&self, short_id: &str) -> Result<Option<String>, String> {
        Ok(self
            .items
            .values()
            .find(|i| code_of(&i.short_id).eq_ignore_ascii_case(code_of(short_id)))
            .map(|i| i.id.clone()))
    }
    fn item(&self, id: &str) -> Result<LivelaItem, String> {
        let mut item = self.items.get(id).cloned().ok_or("no such item")?;
        item.blocks = self
            .items
            .values()
            .filter(|o| o.blocked_by.contains(&id.to_string()))
            .map(|o| o.id.clone())
            .collect();
        Ok(item)
    }
    fn items(&self, project: &str, tag: Option<&str>, parent: Option<&str>) -> Vec<LivelaItem> {
        self.items
            .values()
            .filter(|i| i.projects.iter().any(|p| p == project))
            .filter(|i| tag.is_none_or(|t| i.tags.iter().any(|x| x == t)))
            .filter(|i| parent.is_none_or(|p| i.parent.as_deref() == Some(p)))
            .cloned()
            .collect()
    }
    fn duplicates_of(&self, id: &str) -> Vec<String> {
        self.items
            .values()
            .filter(|i| i.duplicate_of.as_deref() == Some(id))
            .map(|i| i.id.clone())
            .collect()
    }
    fn ticket_statuses(&self) -> Vec<String> {
        STATUSES
            .iter()
            .filter(|s| Some(**s) != self.lacks)
            .map(|s| s.to_string())
            .collect()
    }
    fn find_by_web_link(&self, url: &str) -> Vec<String> {
        self.items
            .values()
            .filter(|i| i.web_links.iter().any(|w| w == url))
            .map(|i| i.id.clone())
            .collect()
    }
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
    ) -> Result<String, String> {
        if !STATUSES.contains(&status) {
            return Err(format!("ticket has no status {status}"));
        }
        let prefix = self
            .projects
            .iter()
            .find(|p| p.id == project)
            .map(|p| p.prefix.clone())
            .ok_or(format!("no project {project}"))?;
        let id = self.id();
        self.fact(format!("create {id}"));
        self.priorities.insert(id.clone(), priority);
        let item = LivelaItem {
            id: id.clone(),
            short_id: self.short_id(&prefix, &id),
            title: title.into(),
            description: description.into(),
            status: status.into(),
            tags: tags.to_vec(),
            assignee: assignee.map(str::to_string),
            parent: parent.map(str::to_string),
            projects: vec![project.into()],
            ..LivelaItem::default()
        };
        self.items.insert(id.clone(), item);
        Ok(id)
    }
    fn set_status(&mut self, id: &str, status: &str) -> Result<(), String> {
        if self.created_tasks.iter().any(|t| t == id)
            && !["Ready", "In Progress", "Done", "Canceled"].contains(&status)
        {
            return Err(format!(
                "status \u{201c}{status}\u{201d} is not valid for type \u{201c}task\u{201d}"
            ));
        }
        self.fact(format!("status {id} {status}"));
        let canon = STATUSES
            .iter()
            .find(|s| s.eq_ignore_ascii_case(status))
            .ok_or(format!("ticket has no status {status}"))?;
        self.items.get_mut(id).ok_or("no item")?.status = canon.to_string();
        Ok(())
    }
    fn set_description(&mut self, id: &str, text: &str) -> Result<(), String> {
        self.fact(format!("describe {id}"));
        self.items.get_mut(id).ok_or("no item")?.description = text.into();
        Ok(())
    }
    fn add_tag(&mut self, id: &str, tag: &str) -> Result<(), String> {
        self.fact(format!("tag {id} +{tag}"));
        let i = self.items.get_mut(id).ok_or("no item")?;
        if !i.tags.iter().any(|t| t == tag) {
            i.tags.push(tag.into());
        }
        Ok(())
    }
    fn remove_tag(&mut self, id: &str, tag: &str) -> Result<(), String> {
        self.fact(format!("tag {id} -{tag}"));
        self.items
            .get_mut(id)
            .ok_or("no item")?
            .tags
            .retain(|t| t != tag);
        Ok(())
    }
    fn assign(&mut self, id: &str, participant: Option<&str>) -> Result<(), String> {
        self.fact(format!("assign {id} {participant:?}"));
        self.items.get_mut(id).ok_or("no item")?.assignee = participant.map(str::to_string);
        Ok(())
    }
    fn comment(&mut self, id: &str, author: &str, text: &str) -> Result<String, String> {
        self.fact(format!("comment {id}"));
        let cid = format!("c-{}", self.id());
        self.items.get_mut(id).ok_or("no item")?.comments.push((
            cid.clone(),
            author.into(),
            text.into(),
        ));
        Ok(cid)
    }
    fn log(&mut self, id: &str, author: &str, text: &str) -> Result<String, String> {
        self.fact(format!("log {id}"));
        let lid = format!("l-{}", self.id());
        self.items.get_mut(id).ok_or("no item")?.logs.push((
            lid.clone(),
            author.into(),
            text.into(),
        ));
        Ok(lid)
    }
    fn add_relation(&mut self, id: &str, kind: LivelaRelation, target: &str) -> Result<(), String> {
        if !self.items.contains_key(target) {
            return Err("no target".into());
        }
        self.fact(format!("relate {id} {kind:?} {target}"));
        let i = self.items.get_mut(id).ok_or("no item")?;
        match kind {
            LivelaRelation::BlockedBy => i.blocked_by.push(target.into()),
            LivelaRelation::RelatedTo => i.related_to.push(target.into()),
            LivelaRelation::DuplicateOf => i.duplicate_of = Some(target.into()),
        }
        Ok(())
    }
    fn remove_relation(
        &mut self,
        id: &str,
        kind: LivelaRelation,
        target: &str,
    ) -> Result<(), String> {
        self.fact(format!("unrelate {id} {kind:?} {target}"));
        let i = self.items.get_mut(id).ok_or("no item")?;
        match kind {
            LivelaRelation::BlockedBy => i.blocked_by.retain(|x| x != target),
            LivelaRelation::RelatedTo => i.related_to.retain(|x| x != target),
            LivelaRelation::DuplicateOf => i.duplicate_of = None,
        }
        Ok(())
    }
    fn add_web_link(&mut self, id: &str, url: &str, _title: &str) -> Result<(), String> {
        self.fact(format!("link {id} {url}"));
        self.items
            .get_mut(id)
            .ok_or("no item")?
            .web_links
            .push(url.into());
        Ok(())
    }
    fn removes_web_links(&self) -> bool {
        !self.keeps_links
    }
    fn remove_web_link(&mut self, id: &str, url: &str) -> Result<(), String> {
        self.fact(format!("unlink {id} {url}"));
        self.items
            .get_mut(id)
            .ok_or("no item")?
            .web_links
            .retain(|w| w != url);
        Ok(())
    }
    fn set_pr_status(&mut self, id: &str, url: &str, code: &str) -> Result<(), String> {
        self.fact(format!("pr status {id} {url} {code}"));
        let item = self.items.get_mut(id).ok_or("no item")?;
        item.pr_statuses.retain(|(u, _)| u != url);
        item.pr_statuses.push((url.into(), code.into()));
        Ok(())
    }
    fn creates_milestones(&self) -> bool {
        self.milestones
    }
    fn creates_tasks(&self) -> bool {
        self.tasks
    }
    fn create_task(
        &mut self,
        project: &str,
        title: &str,
        description: &str,
        tags: &[String],
        assignee: Option<&str>,
        parent: Option<&str>,
        priority: Option<u8>,
        status: &str,
    ) -> Result<String, String> {
        // The task type's statuses: no Backlog, no validation group.
        if !["Ready", "In Progress", "Done", "Canceled"].contains(&status) {
            return Err(format!("task has no status {status}"));
        }
        let id = self.create_ticket(
            project,
            title,
            description,
            tags,
            assignee,
            parent,
            priority,
            status,
        )?;
        self.created_tasks.push(id.clone());
        Ok(id)
    }
    fn is_task(&self, id: &str) -> Result<bool, String> {
        Ok(self.created_tasks.iter().any(|t| t == id))
    }
    fn make_ticket(&mut self, id: &str) -> Result<(), String> {
        self.fact(format!("type {id} ticket"));
        self.created_tasks.retain(|t| t != id);
        Ok(())
    }
    fn create_milestone(
        &mut self,
        project: &str,
        title: &str,
        description: &str,
        parent: &str,
    ) -> Result<String, String> {
        if !self.milestones {
            return Err("no milestone".into());
        }
        let prefix = self
            .projects
            .iter()
            .find(|p| p.id == project)
            .map(|p| p.prefix.clone())
            .ok_or(format!("no project {project}"))?;
        let id = self.id();
        self.fact(format!("create milestone {id}"));
        let item = LivelaItem {
            id: id.clone(),
            short_id: self.short_id(&prefix, &id),
            title: title.into(),
            description: description.into(),
            status: "Open".into(),
            parent: Some(parent.into()),
            projects: vec![project.into()],
            ..LivelaItem::default()
        };
        self.items.insert(id.clone(), item);
        Ok(id)
    }
    fn holds_pr_reviews(&self) -> bool {
        self.milestones
    }
    fn pr_reviews(&self, id: &str, url: &str) -> Option<String> {
        self.reviews
            .get(&(id.to_string(), url.to_string()))
            .cloned()
    }
    fn set_pr_reviews(&mut self, id: &str, url: &str, code: &str) -> Result<(), String> {
        self.fact(format!("pr reviews {id} {url} {code}"));
        self.reviews
            .insert((id.to_string(), url.to_string()), code.to_string());
        Ok(())
    }
    fn holds_decisions(&self) -> bool {
        self.decides
    }
    fn holds_release_steps(&self) -> bool {
        self.steps
    }
    fn create_release_step(
        &mut self,
        release: &str,
        step: &StepSpec,
        title: &str,
        description: &str,
        assignee: Option<&str>,
    ) -> Result<String, String> {
        if !self.steps {
            return Err("no release steps".into());
        }
        let project = self.items.get(release).ok_or("no release")?.projects[0].clone();
        let id = self.create_ticket(
            &project,
            title,
            description,
            &[],
            assignee,
            Some(release),
            None,
            "Ready",
        )?;
        let short_id = self.items[&id].short_id.clone();
        self.step_items.push((
            release.to_string(),
            LivelaStep {
                id: id.clone(),
                short_id,
                step: step.clone(),
                writes: Vec::new(),
            },
        ));
        Ok(id)
    }
    fn creates_blocked_steps(&self) -> bool {
        self.blocked_steps
    }
    fn create_blocked_release_step(
        &mut self,
        release: &str,
        step: &StepSpec,
        title: &str,
        description: &str,
        assignee: Option<&str>,
        blockers: &[String],
    ) -> Result<String, String> {
        if !self.blocked_steps {
            return Err("no step already blocked".into());
        }
        if let Some(b) = blockers.iter().find(|b| !self.items.contains_key(*b)) {
            return Err(format!("no item {b}"));
        }
        let id = self.create_release_step(release, step, title, description, assignee)?;
        self.step_blockers.insert(id.clone(), blockers.to_vec());
        Ok(id)
    }
    fn release_steps(&self, release: &str) -> Result<Vec<LivelaStep>, String> {
        Ok(self
            .step_items
            .iter()
            .filter(|(r, _)| r == release)
            .map(|(_, st)| st.clone())
            .collect())
    }
    fn decisions(&self, id: &str) -> Result<Vec<LivelaDecision>, String> {
        Ok(self
            .decisions
            .iter()
            .filter(|(item, _)| item == id)
            .map(|(_, d)| d.clone())
            .collect())
    }
    fn request_decision(
        &mut self,
        id: &str,
        author: &str,
        question: &str,
    ) -> Result<String, String> {
        if !self.items.contains_key(id) {
            return Err("no item".into());
        }
        // The core signs the request with the author it is given.
        assert_eq!(
            author, self.author,
            "a request is signed by the current author"
        );
        self.fact(format!("decision {id}"));
        let rid = format!("c-{}", self.id());
        self.decisions.push((
            id.to_string(),
            LivelaDecision {
                id: rid.clone(),
                author: author.into(),
                question: question.into(),
                answer: None,
                withdrawn: false,
            },
        ));
        Ok(rid)
    }
    fn withdraw_decision(&mut self, request: &str, by: &str) -> Result<(), String> {
        let d = self
            .decisions
            .iter_mut()
            .map(|(_, d)| d)
            .find(|d| d.id == request)
            .ok_or("no such decision request")?;
        if d.answer.is_some() || d.withdrawn {
            return Err("this decision request is already answered or withdrawn".into());
        }
        if d.author != by {
            return Err("only the participant that raised a decision request withdraws it".into());
        }
        d.withdrawn = true;
        self.fact(format!("withdraw {request}"));
        Ok(())
    }
}

/// One store shared by the adapters of its two projects.
type Shared = Rc<RefCell<MemStore>>;

impl LivelaStore for Shared {
    fn holds_release_steps(&self) -> bool {
        self.borrow().holds_release_steps()
    }
    fn create_release_step(
        &mut self,
        release: &str,
        step: &StepSpec,
        title: &str,
        description: &str,
        assignee: Option<&str>,
    ) -> Result<String, String> {
        self.borrow_mut()
            .create_release_step(release, step, title, description, assignee)
    }
    fn release_steps(&self, release: &str) -> Result<Vec<LivelaStep>, String> {
        self.borrow().release_steps(release)
    }
    fn bridge_participant(&mut self) -> Result<String, String> {
        self.borrow_mut().bridge_participant()
    }
    fn existing_bridge_participant(&self) -> Option<String> {
        self.borrow().existing_bridge_participant()
    }
    fn swap_author(&mut self, participant: &str) -> String {
        self.borrow_mut().swap_author(participant)
    }
    fn participants_named(&self, name: &str) -> Vec<(String, String)> {
        self.borrow().participants_named(name)
    }
    fn participant_name(&self, id: &str) -> Option<String> {
        self.borrow().participant_name(id)
    }
    fn project(&self, reference: &str) -> Result<Option<LivelaProject>, String> {
        self.borrow().project(reference)
    }
    fn resolve(&self, short_id: &str) -> Result<Option<String>, String> {
        self.borrow().resolve(short_id)
    }
    fn item(&self, id: &str) -> Result<LivelaItem, String> {
        self.borrow().item(id)
    }
    fn items(&self, project: &str, tag: Option<&str>, parent: Option<&str>) -> Vec<LivelaItem> {
        self.borrow().items(project, tag, parent)
    }
    fn duplicates_of(&self, id: &str) -> Vec<String> {
        self.borrow().duplicates_of(id)
    }
    fn ticket_statuses(&self) -> Vec<String> {
        self.borrow().ticket_statuses()
    }
    fn find_by_web_link(&self, url: &str) -> Vec<String> {
        self.borrow().find_by_web_link(url)
    }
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
    ) -> Result<String, String> {
        self.borrow_mut().create_ticket(
            project,
            title,
            description,
            tags,
            assignee,
            parent,
            priority,
            status,
        )
    }
    fn set_status(&mut self, id: &str, status: &str) -> Result<(), String> {
        LivelaStore::set_status(&mut *self.borrow_mut(), id, status)
    }
    fn set_description(&mut self, id: &str, text: &str) -> Result<(), String> {
        self.borrow_mut().set_description(id, text)
    }
    fn add_tag(&mut self, id: &str, tag: &str) -> Result<(), String> {
        self.borrow_mut().add_tag(id, tag)
    }
    fn remove_tag(&mut self, id: &str, tag: &str) -> Result<(), String> {
        self.borrow_mut().remove_tag(id, tag)
    }
    fn assign(&mut self, id: &str, participant: Option<&str>) -> Result<(), String> {
        LivelaStore::assign(&mut *self.borrow_mut(), id, participant)
    }
    fn comment(&mut self, id: &str, author: &str, text: &str) -> Result<String, String> {
        LivelaStore::comment(&mut *self.borrow_mut(), id, author, text)
    }
    fn log(&mut self, id: &str, author: &str, text: &str) -> Result<String, String> {
        LivelaStore::log(&mut *self.borrow_mut(), id, author, text)
    }
    fn add_relation(&mut self, id: &str, kind: LivelaRelation, target: &str) -> Result<(), String> {
        self.borrow_mut().add_relation(id, kind, target)
    }
    fn remove_relation(
        &mut self,
        id: &str,
        kind: LivelaRelation,
        target: &str,
    ) -> Result<(), String> {
        self.borrow_mut().remove_relation(id, kind, target)
    }
    fn add_web_link(&mut self, id: &str, url: &str, title: &str) -> Result<(), String> {
        self.borrow_mut().add_web_link(id, url, title)
    }
    fn removes_web_links(&self) -> bool {
        self.borrow().removes_web_links()
    }
    fn remove_web_link(&mut self, id: &str, url: &str) -> Result<(), String> {
        self.borrow_mut().remove_web_link(id, url)
    }
    fn set_pr_status(&mut self, id: &str, url: &str, code: &str) -> Result<(), String> {
        self.borrow_mut().set_pr_status(id, url, code)
    }
}

/// The adapter of the `TD` project on its own store.
fn td(store: MemStore) -> Livela<MemStore> {
    Livela::new(store, "TD", StatusTable::identity())
}

fn new_item(title: &str, status: Status) -> NewItem {
    NewItem {
        title: title.into(),
        description: String::new(),
        labels: vec![],
        status,
        priority: None,
        assignee: None,
        parent: None,
        kind: ItemKind::Ticket,
    }
}

#[test]
fn the_livela_adapter_passes_the_conformance_suite_on_two_projects_of_one_store() {
    let shared: Shared = Rc::new(RefCell::new(MemStore::default()));
    let facts = || shared.borrow().facts.len() as u64;
    // The same run id in both: the same label and PR URL, so that the second
    // run's counts (three items by label, one by the PR URL) prove it sees
    // none of the first run's items.
    for prefix in ["TD", "QA"] {
        let t = Livela::new(shared.clone(), prefix, StatusTable::identity());
        let report =
            conformance::run_with(&t, &StatusTable::identity(), "1", Some(&facts)).unwrap();
        assert_eq!(
            report.not_offered,
            vec!["comment edit", "decision request", "task to ticket"],
            "the missing point of the contract, and what a store without decisions or tasks does not do"
        );
        assert!(
            report
                .passed
                .contains(&"unchanged writes record nothing".to_string())
        );
        assert!(
            report.created.iter().all(|k| k.starts_with(prefix)),
            "{prefix}: {:?}",
            report.created
        );
    }
}

#[test]
fn neither_project_sees_the_others_items() {
    let shared: Shared = Rc::new(RefCell::new(MemStore::default()));
    let td = Livela::new(shared.clone(), "TD", StatusTable::identity());
    let qa = Livela::new(shared.clone(), "QA", StatusTable::identity());
    let labelled = |title: &str| NewItem {
        labels: vec!["l".into()],
        ..new_item(title, Status::Ready)
    };
    let a = td.create_item(&labelled("a")).unwrap();
    let child = td
        .create_item(&NewItem {
            parent: Some(a.key.clone()),
            ..labelled("child")
        })
        .unwrap();
    let b = qa.create_item(&labelled("b")).unwrap();
    assert!(a.key.starts_with("TD-") && child.key.starts_with("TD-"));
    assert!(b.key.starts_with("QA-"));
    let url = "https://github.com/o/r/pull/1";
    td.link_pr(&a.key, url, "PR").unwrap();
    qa.link_pr(&b.key, url, "PR").unwrap();

    let keys = |items: Vec<Item>| items.into_iter().map(|i| i.key).collect::<Vec<_>>();
    assert_eq!(
        keys(td.list_by_label("l").unwrap()),
        [a.key.clone(), child.key.clone()]
    );
    assert_eq!(keys(qa.list_by_label("l").unwrap()), vec![b.key.clone()]);
    assert_eq!(
        qa.find_labelled_containing("l", "").unwrap().len(),
        1,
        "the default search goes through list_by_label"
    );
    assert_eq!(td.items_linked_to_pr(url).unwrap(), vec![a.key.clone()]);
    assert_eq!(qa.items_linked_to_pr(url).unwrap(), vec![b.key.clone()]);
    assert!(qa.get(&a.key).unwrap_err().is_not_found());
    assert!(td.get(&b.key).unwrap_err().is_not_found());
    assert!(qa.children(&a.key).unwrap_err().is_not_found());
    assert_eq!(keys(td.children(&a.key).unwrap()), vec![child.key.clone()]);

    // A duplicate laid in the store across projects is not seen from the
    // other one.
    let (a_id, b_id) = (a.id.clone(), b.id.clone());
    shared
        .borrow_mut()
        .add_relation(&b_id, LivelaRelation::DuplicateOf, &a_id)
        .unwrap();
    assert!(td.relations(&a.key).unwrap().duplicates.is_empty());

    // No write reaches the other project's items, and none is recorded.
    let before = shared.borrow().facts.len();
    assert!(
        qa.relate(&b.key, &a.key, RelationKind::Blocks)
            .unwrap_err()
            .is_not_found()
    );
    assert!(qa.comment(&a.key, "x").unwrap_err().is_not_found());
    assert!(
        qa.set_status(&a.key, Status::Done, None)
            .unwrap_err()
            .is_not_found()
    );
    assert!(
        qa.create_item(&NewItem {
            parent: Some(a.key.clone()),
            ..new_item("orphan", Status::Ready)
        })
        .unwrap_err()
        .is_not_found()
    );
    let relation = format!("blocked_by:{a_id}:{b_id}");
    shared
        .borrow_mut()
        .add_relation(&a_id, LivelaRelation::BlockedBy, &b_id)
        .unwrap();
    let before_unrelate = shared.borrow().facts.len();
    assert!(qa.unrelate(&relation).unwrap_err().is_not_found());
    assert_eq!(shared.borrow().facts.len(), before_unrelate);
    assert_eq!(before + 1, before_unrelate, "only the store's own relation");
}

#[test]
fn the_team_key_is_the_projects_prefix_and_its_items_land_in_it() {
    let t = Livela::new(MemStore::default(), "Quality", StatusTable::identity());
    assert_eq!(t.team_key().unwrap(), "QA");
    let a = t.create_item(&new_item("a", Status::Ready)).unwrap();
    let child = t
        .create_item(&NewItem {
            parent: Some(a.key.clone()),
            ..new_item("child", Status::Ready)
        })
        .unwrap();
    let store = t.into_store();
    for id in [&a.id, &child.id] {
        assert_eq!(store.items[id].projects, ["project-qa"]);
    }
}

#[test]
fn a_tracker_project_is_found_by_its_prefix_name_or_id() {
    let t = td(MemStore::default());
    for reference in ["TD", "td", "Delivery", "project-td"] {
        assert_eq!(
            t.project(reference).unwrap().as_deref(),
            Some("Delivery"),
            "{reference}"
        );
    }
    assert!(t.project("ZZ").unwrap_err().is_not_found());
}

#[test]
fn a_project_several_answer_to_is_unreadable() {
    let mut store = MemStore::default();
    store.projects.push(LivelaProject {
        id: "project-x".into(),
        prefix: "XX".into(),
        name: "TD".into(),
    });
    let t = td(store);
    assert!(matches!(
        t.project("TD").unwrap_err(),
        TrackerError::Unreadable { .. }
    ));
    assert!(matches!(
        t.team_key().unwrap_err(),
        TrackerError::Unreadable { .. }
    ));
}

#[test]
fn an_adapter_of_an_unknown_project_is_built_and_writes_nothing() {
    let t = Livela::new(MemStore::default(), "ZZ", StatusTable::identity());
    assert!(t.project("ZZ").unwrap_err().is_not_found());
    let errs = [
        t.identity().map(|_| ()),
        t.team_key().map(|_| ()),
        t.status_names().map(|_| ()),
        t.get("TD-0001").map(|_| ()),
        t.list_by_label("l").map(|_| ()),
        t.items_linked_to_pr("https://github.com/o/r/pull/1")
            .map(|_| ()),
        t.create_item(&new_item("a", Status::Ready)).map(|_| ()),
    ];
    for err in errs {
        let err = err.unwrap_err();
        assert!(matches!(err, TrackerError::Unreadable { .. }), "{err}");
        assert!(err.to_string().contains("Livela project ZZ"), "{err}");
    }
    let store = t.into_store();
    assert!(store.items.is_empty());
    assert!(store.participants.is_empty());
    assert!(store.facts.is_empty());
}

#[test]
fn every_write_is_signed_by_the_bridge_and_the_runner_keeps_its_author() {
    let t = td(MemStore::default());
    let a = t.create_item(&new_item("a", Status::Ready)).unwrap();
    let b = t.create_item(&new_item("b", Status::Ready)).unwrap();
    t.set_status(&a.key, Status::InReview, None).unwrap();
    t.update_description(&a.key, "x").unwrap();
    t.add_label(&a.key, "l").unwrap();
    t.relate(&a.key, &b.key, RelationKind::Blocks).unwrap();
    t.link_pr(&a.key, "https://github.com/o/r/pull/1", "PR")
        .unwrap();
    t.comment(&a.key, "hi").unwrap();
    let me = t.identity().unwrap().id;
    let store = t.into_store();
    assert_eq!(store.author, "runner", "the previous author is restored");
    let unsigned: Vec<_> = store
        .facts
        .iter()
        .filter(|(by, what)| *by != me && !what.starts_with("participant"))
        .collect();
    assert!(unsigned.is_empty(), "{unsigned:?}");
}

#[test]
fn an_urgent_item_is_created_at_the_stores_priority_one() {
    let t = td(MemStore::default());
    let urgent = NewItem {
        priority: Some(Priority::Urgent),
        ..new_item("a", Status::Ready)
    };
    let a = t.create_item(&urgent).unwrap();
    let b = t.create_item(&new_item("b", Status::Ready)).unwrap();
    let store = t.into_store();
    assert_eq!(store.priorities[&a.id], Some(1));
    assert_eq!(store.priorities[&b.id], None, "the store's default");
}

#[test]
fn reads_and_unchanged_writes_leave_no_fact() {
    let t = td(MemStore::default());
    let a = t.create_item(&new_item("a", Status::ToDeploy)).unwrap();
    let before = t.store.borrow().facts.len();
    t.get(&a.key).unwrap();
    t.comments(&a.key).unwrap();
    t.list_by_label("x").unwrap();
    t.set_status(&a.key, Status::ToDeploy, None).unwrap();
    t.update_description(&a.key, "").unwrap();
    t.remove_label(&a.key, "absent").unwrap();
    t.assign(&a.key, None).unwrap();
    assert_eq!(t.store.borrow().facts.len(), before);
}

#[test]
fn a_status_write_can_unassign_and_a_replay_leaves_no_fact() {
    let t = td(MemStore::default());
    let me = t.identity().unwrap();
    let mut item = new_item("a", Status::ToDeploy);
    item.assignee = Some(me);
    let a = t.create_item(&item).unwrap();
    t.set_status(&a.key, Status::InProgress, Some(None))
        .unwrap();
    let back = t.get(&a.key).unwrap();
    assert_eq!(back.state.status, Some(Status::InProgress));
    assert_eq!(back.assignee, None);
    let before = t.store.borrow().facts.len();
    t.set_status(&a.key, Status::InProgress, Some(None))
        .unwrap();
    assert_eq!(t.store.borrow().facts.len(), before);
}

#[test]
fn a_creation_in_an_unknown_status_writes_nothing() {
    let store = MemStore {
        lacks: Some("Ready"),
        ..MemStore::default()
    };
    let t = td(store);
    let err = t.create_item(&new_item("a", Status::Ready)).unwrap_err();
    assert!(matches!(err, TrackerError::Refused { .. }), "{err}");
    assert!(t.store.borrow().items.is_empty());
    assert!(t.store.borrow().facts.is_empty());
}

#[test]
fn the_validation_statuses_are_open_on_livela() {
    let t = td(MemStore::default());
    let a = t.create_item(&new_item("a", Status::PostDeploy)).unwrap();
    assert_eq!(a.state.status, Some(Status::PostDeploy));
    assert!(!a.state.is_resolved());
}

#[test]
fn a_post_deploy_validation_is_created_in_post_deploy_assigned_with_no_label() {
    let t = td(MemStore::default());
    let owner = t.identity().unwrap();
    let item = NewItem {
        title: "Post-deploy validation".into(),
        description: "d".into(),
        labels: vec![],
        status: Status::PostDeploy,
        priority: Some(Priority::Urgent),
        assignee: Some(owner.clone()),
        parent: None,
        kind: ItemKind::Ticket,
    };
    let created = t.create_item(&item).unwrap();
    assert_eq!(created.state.status, Some(Status::PostDeploy));
    assert_eq!(created.assignee, Some(owner));
    assert!(created.labels.is_empty(), "{:?}", created.labels);
}

#[test]
fn a_key_resolves_by_its_code_and_never_by_a_shorter_one() {
    let t = td(MemStore::default());
    let a = t.create_item(&new_item("a", Status::Ready)).unwrap();
    assert!(t.get(&a.key).is_ok());
    let code = a.key.split_once('-').unwrap().1;
    assert!(
        t.get(&format!("XY-{code}")).is_ok(),
        "the human prefix may change"
    );
    assert!(
        t.get(&format!("TD-{}", &code[..3]))
            .unwrap_err()
            .is_not_found(),
        "too short"
    );
}

#[test]
fn a_second_duplicate_target_is_refused_not_overwritten() {
    let t = td(MemStore::default());
    let a = t.create_item(&new_item("a", Status::Triage)).unwrap();
    let b = t.create_item(&new_item("b", Status::Triage)).unwrap();
    let c = t.create_item(&new_item("c", Status::Triage)).unwrap();
    t.relate(&a.key, &b.key, RelationKind::Duplicate).unwrap();
    let err = t
        .relate(&a.key, &c.key, RelationKind::Duplicate)
        .unwrap_err();
    assert!(matches!(err, TrackerError::Refused { .. }));
    assert_eq!(t.relations(&a.key).unwrap().duplicates[0].other, b.key);
}

#[test]
fn a_blocks_relation_reads_from_both_ends_and_unrelates_by_its_id() {
    let t = td(MemStore::default());
    let mk = |title: &str| {
        t.create_item(&NewItem {
            title: title.into(),
            description: String::new(),
            labels: vec![],
            status: Status::Triage,
            priority: None,
            assignee: None,
            parent: None,
            kind: ItemKind::Ticket,
        })
        .unwrap()
    };
    let (release, blocker) = (mk("release"), mk("blocker"));
    t.relate(&blocker.key, &release.key, RelationKind::Blocks)
        .unwrap();
    let r = t.relations(&release.key).unwrap();
    assert_eq!(r.blocked_by[0].other, blocker.key);
    let b = t.relations(&blocker.key).unwrap();
    assert_eq!(b.blocks[0].other, release.key);
    assert_eq!(
        b.blocks[0].id, r.blocked_by[0].id,
        "one relation, one id from either end"
    );
    t.unrelate(&r.blocked_by[0].id).unwrap();
    assert!(t.relations(&release.key).unwrap().blocked_by.is_empty());
}

#[test]
fn duplicates_are_read_in_both_directions() {
    let t = td(MemStore::default());
    let mk = |title: &str| {
        t.create_item(&NewItem {
            title: title.into(),
            description: String::new(),
            labels: vec![],
            status: Status::Triage,
            priority: None,
            assignee: None,
            parent: None,
            kind: ItemKind::Ticket,
        })
        .unwrap()
    };
    let (a, b) = (mk("a"), mk("b"));
    t.relate(&b.key, &a.key, RelationKind::Duplicate).unwrap();
    assert_eq!(t.relations(&a.key).unwrap().duplicates[0].other, b.key);
    assert_eq!(t.relations(&b.key).unwrap().duplicates[0].other, a.key);
}

#[test]
fn an_unknown_short_id_is_not_found_and_a_comment_edit_is_refused() {
    let t = td(MemStore::default());
    assert!(t.get("TD-NOPE").unwrap_err().is_not_found());
    assert!(matches!(
        t.update_comment("c-1", "x").unwrap_err(),
        TrackerError::Refused { .. }
    ));
}

#[test]
fn livela_has_no_open_item_limit_and_archives_nothing() {
    let t = td(MemStore::default());
    let a = t.create_item(&new_item("a", Status::Done)).unwrap();
    let before = t.store.borrow().facts.len();
    assert!(!t.archives(), "the bridge asks Livela for no archive");
    t.archive(&a.key).unwrap();
    assert_eq!(t.store.borrow().facts.len(), before, "no fact recorded");
    assert!(!t.get(&a.key).unwrap().archived);
}

/// A host calls `doctor` with its Livela adapter: the project is reported
/// found, or unknown and invalid with its fix.
#[test]
fn doctor_runs_on_the_livela_adapter_and_names_its_project() {
    use crate::doctor::{self, Verdict};
    use crate::github::RepoSlug;
    use crate::github::fake::FakeGitHub;
    let mut config = crate::config::spec_example::config();
    config.tracker.kind = crate::config::TrackerKind::Livela;
    let github = FakeGitHub::new();
    github.state.borrow_mut().default_branch.insert(
        RepoSlug::parse(&config.product.repository).unwrap(),
        "main".into(),
    );
    let project = |config: &crate::config::Config, reference: &str| {
        let t = Livela::new(MemStore::default(), reference, StatusTable::identity());
        doctor::run_embedded(config, None, &github, &t, "a host", Some("1.4.0"))
            .into_iter()
            .find(|c| c.name == "tracker.project")
            .expect("the project's check")
    };
    config.tracker.project = Some("TD".into());
    let found = project(&config, "TD");
    assert_eq!(found.verdict, Verdict::Ok, "{found}");
    config.tracker.project = Some("NOPE".into());
    let unknown = project(&config, "NOPE");
    assert_eq!(unknown.verdict, Verdict::Invalid, "{unknown}");
    let fix = unknown.fix.expect("its fix");
    assert_eq!(fix.page, "docs/setup/tracker-livela.md");
}

/// A host's gesture with its Livela adapter: the same function the CLI
/// calls.
#[test]
fn a_gesture_runs_on_the_livela_adapter() {
    use crate::github::fake::FakeGitHub;
    use crate::github::{Identity, RepoSlug};
    let mut config = crate::config::spec_example::config();
    config.tracker.kind = crate::config::TrackerKind::Livela;
    let github = FakeGitHub::new();
    let repo = RepoSlug::parse(&config.product.repository).unwrap();
    {
        let mut s = github.state.borrow_mut();
        s.identity = Some(Identity::App {
            slug: "spl-asdlc".into(),
            app_id: "1".into(),
        });
        s.default_branch.insert(repo.clone(), "main".into());
        s.branches.insert(repo.clone(), Vec::new());
        s.tags.insert(repo, Vec::new());
    }
    let t = td(MemStore::default());
    let p = crate::embed::Project::new(&config, &github, &t, None, &|_| None).unwrap();
    let out = p.cut(true, "a person");
    assert!(out.done, "{out:?}");
    let status = p.release_status().unwrap_err();
    assert!(status.contains("no release candidate"), "{status}");
}

/// The GitHub sync on the Livela adapter: a PR that names its item by its
/// address is linked, its status recorded, each write signed by the bridge,
/// and a second pass records nothing.
#[test]
fn the_github_sync_links_and_records_on_livela_signed_by_the_bridge() {
    use crate::github::fake::{FakeGitHub, pull_request};
    use crate::github::{Identity, RepoSlug};
    let mut config = crate::config::spec_example::config();
    config.tracker.kind = crate::config::TrackerKind::Livela;
    config.tracker.team_keys.clear();
    let t = td(MemStore::default());
    let a = t.create_item(&new_item("a", Status::InProgress)).unwrap();
    let b = t.create_item(&new_item("b", Status::InProgress)).unwrap();
    let github = FakeGitHub::new();
    let repo = RepoSlug::parse(&config.product.repository).unwrap();
    let by_address = crate::github::PullRequest {
        body: format!("livela://item/{}", a.key),
        updated_at: crate::github::Timestamp::parse("2026-10-25T10:00:00Z"),
        ..pull_request(1)
    };
    let by_title = crate::github::PullRequest {
        title: format!("feat: x ({})", b.key),
        draft: true,
        updated_at: crate::github::Timestamp::parse("2026-10-25T10:01:00Z"),
        ..pull_request(2)
    };
    {
        let mut s = github.state.borrow_mut();
        s.identity = Some(Identity::App {
            slug: "spl-asdlc".into(),
            app_id: "1".into(),
        });
        s.open_pulls
            .insert(repo.clone(), Ok(vec![by_address.clone(), by_title.clone()]));
        s.updated_pulls
            .insert(repo.clone(), Ok(vec![by_address.clone(), by_title.clone()]));
        s.merged_pulls.insert(repo.clone(), Ok(Vec::new()));
        s.closed_pulls.insert(repo, Ok(Vec::new()));
    }
    let dir = std::env::temp_dir().join(format!("spl-asdlc-livela-sync-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let host = crate::job::Host {
        config_path: std::path::Path::new(crate::config::DEFAULT_PATH),
        tracker: &t,
        budget: None,
        log_path: Some(dir.join("acme.jsonl")),
        env: &|_| None,
    };
    let before = t.store.borrow().facts.len();
    let out = crate::sync::pass_with(&host, &config, &github);
    assert!(out.ok, "{out:?}");
    // `a` has no contract: its open PR is recorded held, with the verdict's
    // own missing parts, and reads back whole from the store.
    assert_eq!(
        t.pr_status(&a.key, &by_address.url).unwrap(),
        Some(PrStatus::Held(
            crate::method::contract::Verdict::of(Some(""))
                .missing()
                .to_vec()
        ))
    );
    assert_eq!(
        t.pr_status(&b.key, &by_title.url).unwrap(),
        Some(PrStatus::Draft)
    );
    let after = t.store.borrow().facts.len();
    assert_eq!(after - before, 4, "two links, two statuses");
    let again = crate::sync::pass_with(&host, &config, &github);
    assert!(again.ok, "{again:?}");
    assert_eq!(t.store.borrow().facts.len(), after, "no heartbeat");
    let me = t.identity().unwrap().id;
    let store = t.into_store();
    assert_eq!(store.author, "runner", "the previous author is restored");
    assert!(
        store.facts[before..].iter().all(|(by, _)| *by == me),
        "{:?}",
        &store.facts[before..]
    );
}

/// Livela tickets have no Triage since triage became an item type of its
/// own: the canonical Triage is their Backlog, on two projects of one store.
#[test]
fn a_ticket_type_without_triage_takes_it_as_backlog_and_passes_the_suite() {
    let shared: Shared = Rc::new(RefCell::new(MemStore {
        lacks: Some("Triage"),
        ..MemStore::default()
    }));
    let facts = || shared.borrow().facts.len() as u64;
    for prefix in ["TD", "QA"] {
        let t = Livela::new(shared.clone(), prefix, StatusTable::identity());
        assert!(t.status_names().unwrap().contains(&"Triage".to_string()));
        conformance::run_with(&t, &StatusTable::identity(), "1", Some(&facts)).unwrap();
    }
    let t = Livela::new(shared.clone(), "TD", StatusTable::identity());
    // A non-blocking finding is created in Triage, a requalified one moved
    // there: both land in Backlog, and read as Backlog.
    let finding = t.create_item(&new_item("finding", Status::Triage)).unwrap();
    assert_eq!(finding.state.status, Some(Status::Backlog));
    let fix = t.create_item(&new_item("fix", Status::Ready)).unwrap();
    t.set_status(&fix.key, Status::Triage, Some(None)).unwrap();
    assert_eq!(t.get(&fix.key).unwrap().state.status, Some(Status::Backlog));
    let before = shared.borrow().facts.len();
    t.set_status(&fix.key, Status::Triage, Some(None)).unwrap();
    assert_eq!(shared.borrow().facts.len(), before, "unchanged: no fact");
}

/// A ticket type that still has a Triage status keeps it.
#[test]
fn a_ticket_type_with_triage_keeps_it() {
    let t = td(MemStore::default());
    let a = t.create_item(&new_item("a", Status::Triage)).unwrap();
    assert_eq!(a.state.status, Some(Status::Triage));
    let names = t.status_names().unwrap();
    assert_eq!(names.iter().filter(|n| *n == "Triage").count(), 1);
}

/// A PR names its Livela item by its branch, its title or its address in the
/// body, the address by the short id or by the internal id; an unknown code
/// names nothing (ASDLC-ASB8, ASDLC-VW9U).
#[test]
fn a_pr_names_its_livela_ticket_by_branch_title_or_either_address() {
    use crate::config::LinkFallback;
    use crate::github::fake::pull_request;
    use crate::tick::link::{Linked, ticket_item};
    let mut config = crate::config::spec_example::config().tracker;
    config.team_keys.clear();
    config.link_fallback = LinkFallback::BodyUrl;
    let t = td(MemStore::default());
    let a = t.create_item(&new_item("a", Status::InProgress)).unwrap();
    let raw = t.store.borrow().resolve(&a.key).unwrap().unwrap();
    let code = a.key.rsplit_once('-').unwrap().1.to_ascii_lowercase();
    let found = |branch: String, title: String, body: String| {
        let pr = crate::github::PullRequest {
            head_ref: branch,
            title,
            body,
            ..pull_request(1)
        };
        match ticket_item(&pr, &t, &config).unwrap() {
            Linked::One(i) => Some(i.key),
            Linked::None => None,
            other => panic!("{other:?}"),
        }
    };
    let none = String::new;
    assert_eq!(
        found(
            format!("fix/td-{code}-mcp-settings"),
            format!("fix: settings ({})", a.key),
            none()
        ),
        Some(a.key.clone())
    );
    assert_eq!(
        found(none(), none(), format!("livela://item/{}", a.key)),
        Some(a.key.clone())
    );
    assert_eq!(
        found(none(), none(), format!("livela://item/{raw}")),
        Some(a.key.clone())
    );
    assert_eq!(
        found(
            "fix/td-zzzz-mcp".into(),
            "fix: settings (TD-ZZZZ)".into(),
            none()
        ),
        None
    );
}

#[test]
fn a_task_the_bridge_asks_is_a_task_signed_and_reads_like_a_ticket() {
    let t = td(MemStore {
        tasks: true,
        ..MemStore::default()
    });
    let parent = t
        .create_item(&new_item("ticket", Status::InProgress))
        .unwrap();
    let step = NewItem {
        parent: Some(parent.key.clone()),
        kind: ItemKind::Task,
        ..new_item("Review", Status::Ready)
    };
    let task = t.create_item(&step).unwrap();
    let ticket = t.create_item(&new_item("other", Status::Ready)).unwrap();
    assert_eq!(task.state.status, Some(Status::Ready));
    assert_eq!(task.parent.as_deref(), Some(parent.key.as_str()));
    t.set_status(&task.key, Status::Done, None).unwrap();
    assert_eq!(t.get(&task.key).unwrap().state.status, Some(Status::Done));
    let me = t.identity().unwrap().id;
    let store = t.into_store();
    assert_eq!(store.created_tasks, vec![task.id.clone()]);
    assert!(!store.created_tasks.contains(&ticket.id));
    let unsigned: Vec<_> = store
        .facts
        .iter()
        .filter(|(by, what)| *by != me && !what.starts_with("participant"))
        .collect();
    assert!(unsigned.is_empty(), "{unsigned:?}");
}

/// ASDLC-JA74: a task a PR names is made a ticket, signed by `spl-asdlc`,
/// its status kept; a ticket is left as it is, with no fact. The store
/// passes the suite with it.
#[test]
fn a_task_a_pr_names_is_made_a_ticket_signed_once_and_follows_the_ticket_cycle() {
    let t = td(MemStore {
        tasks: true,
        ..MemStore::default()
    });
    let task = t
        .create_item(&NewItem {
            kind: ItemKind::Task,
            ..new_item("A step", Status::InProgress)
        })
        .unwrap();
    let ticket = t.create_item(&new_item("ticket", Status::Ready)).unwrap();
    assert!(t.is_task(&task.key).unwrap());
    assert!(!t.is_task(&ticket.key).unwrap());
    // The refusal the box's journal showed, before the change.
    assert!(t.set_status(&task.key, Status::InReview, None).is_err());
    let before = t.store.borrow().facts.len();
    t.make_ticket(&ticket.key).unwrap();
    assert_eq!(t.store.borrow().facts.len(), before, "a ticket: no fact");
    t.make_ticket(&task.key).unwrap();
    assert!(!t.is_task(&task.key).unwrap());
    assert_eq!(
        t.get(&task.key).unwrap().state.status,
        Some(Status::InProgress)
    );
    let after = t.store.borrow().facts.len();
    t.make_ticket(&task.key).unwrap();
    assert_eq!(t.store.borrow().facts.len(), after, "once");
    t.set_status(&task.key, Status::InReview, None).unwrap();
    let me = t.identity().unwrap().id;
    let store = t.into_store();
    let typed: Vec<_> = store
        .facts
        .iter()
        .filter(|(_, what)| what.starts_with("type "))
        .collect();
    assert_eq!(typed, vec![&(me, format!("type {} ticket", task.id))]);

    let t = td(MemStore {
        tasks: true,
        ..MemStore::default()
    });
    let facts = || t.store.borrow().facts.len() as u64;
    let report = conformance::run_with(&t, &StatusTable::identity(), "1", Some(&facts)).unwrap();
    assert!(report.passed.contains(&"make ticket".to_string()));
    assert!(!report.not_offered.contains(&"task to ticket".to_string()));
}

#[test]
fn a_prs_link_is_removed_signed_by_the_bridge_and_only_where_the_store_can() {
    let t = td(MemStore::default());
    let item = t.create_item(&new_item("a", Status::InReview)).unwrap();
    let pr = "https://github.com/example-org/acme/pull/9";
    t.link_pr(&item.key, pr, "fix: a").unwrap();
    assert!(t.unlinks_prs());
    t.unlink_pr(&item.key, pr).unwrap();
    assert!(t.items_linked_to_pr(pr).unwrap().is_empty());
    let facts = t.store.borrow().facts.len();
    t.unlink_pr(&item.key, pr).unwrap();
    assert_eq!(t.store.borrow().facts.len(), facts, "gone: no fact");
    let bridge = t.store.borrow().existing_bridge_participant().unwrap();
    assert!(
        t.store
            .borrow()
            .facts
            .iter()
            .any(|(who, what)| *who == bridge && what.starts_with("unlink ")),
        "signed by the bridge"
    );

    // A store that removes no web link: the adapter says so, and the
    // conformance suite does not ask it.
    let t = td(MemStore {
        keeps_links: true,
        ..MemStore::default()
    });
    assert!(!t.unlinks_prs());
    let facts = || t.store.borrow().facts.len() as u64;
    let report = conformance::run_with(&t, &StatusTable::identity(), "1", Some(&facts)).unwrap();
    assert!(report.not_offered.contains(&"PR unlink".to_string()));
}

#[test]
fn a_store_without_tasks_creates_the_task_as_a_ticket() {
    let t = td(MemStore::default());
    let step = NewItem {
        kind: ItemKind::Task,
        ..new_item("Review", Status::Ready)
    };
    let item = t.create_item(&step).unwrap();
    assert_eq!(item.state.status, Some(Status::Ready));
    let store = t.into_store();
    assert!(store.created_tasks.is_empty());
    assert!(store.items.contains_key(&item.id));
}

#[test]
fn a_store_without_milestones_says_so_and_creates_none() {
    let t = td(MemStore::default());
    assert!(!t.candidate_milestones());
    assert!(!t.holds_pr_reviews());
    let release = t
        .create_item(&new_item("release", Status::InProgress))
        .unwrap();
    let err = t
        .create_milestone(&release.key, "v1.0.0-rc.1", "d")
        .unwrap_err();
    assert!(matches!(err, TrackerError::Refused { .. }), "{err}");
    // Reviews to mirror write nothing on a store that keeps none.
    let reviews = PrReviews(vec![("alice".into(), Verdict::Approved)]);
    let before = t.store.borrow().facts.len();
    t.record_pr_reviews(&release.key, "https://github.com/o/r/pull/1", &reviews)
        .unwrap();
    assert_eq!(t.store.borrow().facts.len(), before);
}

#[test]
fn a_milestone_is_created_under_its_parent_signed_and_reads_with_no_status_of_the_method() {
    let t = td(MemStore {
        milestones: true,
        ..MemStore::default()
    });
    assert!(t.candidate_milestones());
    let release = t
        .create_item(&new_item("release", Status::InProgress))
        .unwrap();
    let m = t
        .create_milestone(&release.key, "v1.0.0-rc.1", "the QA")
        .unwrap();
    assert_eq!(m.title, "v1.0.0-rc.1");
    assert_eq!(m.parent.as_deref(), Some(release.key.as_str()));
    assert_eq!(m.state.status, None);
    assert!(!m.state.is_resolved());
    let children = t.children(&release.key).unwrap();
    assert_eq!(
        children.iter().map(|c| &c.key).collect::<Vec<_>>(),
        vec![&m.key]
    );
    let (author, _) = t.store.borrow().facts.last().unwrap().clone();
    assert_eq!(
        t.store
            .borrow()
            .participants
            .get(&author)
            .map(String::as_str),
        Some(PARTICIPANT)
    );
}

#[test]
fn pr_reviews_are_mirrored_on_a_linked_item_once() {
    let t = td(MemStore {
        milestones: true,
        ..MemStore::default()
    });
    let a = t.create_item(&new_item("a", Status::InReview)).unwrap();
    let url = "https://github.com/o/r/pull/1";
    let reviews = PrReviews(vec![
        ("alice".into(), Verdict::Approved),
        ("bob".into(), Verdict::ChangesRequested),
    ]);
    // Not linked: nothing.
    t.record_pr_reviews(&a.key, url, &reviews).unwrap();
    assert_eq!(t.pr_reviews(&a.key, url).unwrap(), None);
    t.link_pr(&a.key, url, "PR").unwrap();
    t.record_pr_reviews(&a.key, url, &reviews).unwrap();
    assert_eq!(t.pr_reviews(&a.key, url).unwrap(), Some(reviews.clone()));
    let before = t.store.borrow().facts.len();
    t.record_pr_reviews(&a.key, url, &reviews).unwrap();
    assert_eq!(t.store.borrow().facts.len(), before);
}

/// ASDLC-G8M2: a store that raises decision requests passes the suite with
/// them, each signed by `spl-asdlc`, and the runner's author restored.
#[test]
fn a_store_with_decisions_passes_the_suite_and_signs_each_request() {
    let t = td(MemStore {
        decides: true,
        ..MemStore::default()
    });
    let facts = || t.store.borrow().facts.len() as u64;
    let report = conformance::run_with(&t, &StatusTable::identity(), "1", Some(&facts)).unwrap();
    assert!(report.passed.contains(&"withdraw decision".to_string()));
    let store = t.into_store();
    let me = store.existing_bridge_participant().unwrap();
    let signed: Vec<_> = store
        .facts
        .iter()
        .filter(|(_, w)| w.starts_with("decision") || w.starts_with("withdraw"))
        .collect();
    assert_eq!(signed.len(), 2, "{signed:?}");
    assert!(signed.iter().all(|(a, _)| *a == me), "{signed:?}");
    assert_eq!(store.author, "runner", "the previous author is restored");
}

/// The answer a person gave reads back on the request; a request someone
/// else raised is not the bridge's, and an answered one withdraws nothing.
#[test]
fn a_decision_reads_its_answer_and_whose_it_is() {
    let t = td(MemStore {
        decides: true,
        ..MemStore::default()
    });
    let a = t.create_item(&new_item("a", Status::InReview)).unwrap();
    let mine = t.request_decision(&a.key, "Which?").unwrap();
    {
        let mut s = t.store.borrow_mut();
        let id = s.items.values().next().unwrap().id.clone();
        s.decisions.push((
            id,
            LivelaDecision {
                id: "c-other".into(),
                author: "someone".into(),
                question: "Theirs?".into(),
                answer: None,
                withdrawn: false,
            },
        ));
        s.decisions[0].1.answer = Some("No new rule.".into());
    }
    let ds = t.decisions(&a.key).unwrap();
    assert_eq!(ds.len(), 2);
    assert!(ds[0].by_bridge && ds[0].answer.as_deref() == Some("No new rule."));
    assert!(!ds[0].is_open());
    assert!(!ds[1].by_bridge && ds[1].is_open());
    let before = t.store.borrow().facts.len();
    t.withdraw_decision(&a.key, &mine).unwrap();
    assert_eq!(
        t.store.borrow().facts.len(),
        before,
        "an answered request records nothing"
    );
}

/// ASDLC-RM8S: a release step is created under its release, signed by the
/// bridge, and reads back with each write of its result, its author named
/// and its kind kept.
#[test]
fn a_release_step_reads_back_with_its_writes_and_their_authors() {
    let t = td(MemStore {
        steps: true,
        ..MemStore::default()
    });
    assert!(t.holds_release_steps());
    let release = t
        .create_item(&new_item("v1.0.0", Status::InProgress))
        .unwrap();
    let step = t
        .create_release_step(
            &release.key,
            &NewStep {
                spec: StepSpec::angle("security", "v1.0.0-rc.1"),
                title: "QA security v1.0.0-rc.1".into(),
                description: "Protocol".into(),
                assignee: None,
                blocked_by: Vec::new(),
            },
        )
        .unwrap();
    assert_eq!(step.parent.as_deref(), Some(release.key.as_str()));
    {
        let mut s = t.store.borrow_mut();
        assert!(
            s.facts.iter().any(|(by, _)| by != "runner"),
            "the step is signed by the bridge"
        );
        s.participants.insert("p-owner".into(), "Owner".into());
        s.step_items[0].1.writes.push(LivelaStepWrite {
            value: serde_json::json!({"ok": true}),
            author: "p-owner".into(),
            author_kind: Some(AuthorKind::Human),
            at: 7,
        });
    }
    let steps = t.release_steps(&release.key).unwrap();
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].item.key, step.key);
    assert_eq!(steps[0].spec, StepSpec::angle("security", "v1.0.0-rc.1"));
    assert_eq!(steps[0].writes[0].author.name, "Owner");
    assert_eq!(steps[0].writes[0].author_kind, Some(AuthorKind::Human));
    assert_eq!(steps[0].result(), Some(&serde_json::json!({"ok": true})));
}

/// ASDLC-AW5J: a step born blocked travels to the runner as one call, its
/// blockers by their ids, through the adapter and through the socket.
#[test]
fn a_blocked_release_step_is_created_with_its_blockers_in_one_call() {
    let store = MemStore {
        steps: true,
        blocked_steps: true,
        ..MemStore::default()
    };
    let t = td(store);
    assert!(t.creates_blocked_steps());
    let release = t
        .create_item(&new_item("v1.0.0", Status::InProgress))
        .unwrap();
    let step = |spec: StepSpec, blocked_by: Vec<String>| NewStep {
        title: spec.kind.as_str().into(),
        spec,
        description: String::new(),
        assignee: None,
        blocked_by,
    };
    let angle = t
        .create_release_step(
            &release.key,
            &step(StepSpec::angle("security", "v1.0.0-rc.1"), Vec::new()),
        )
        .unwrap();
    let cons = t
        .create_release_step(
            &release.key,
            &step(
                StepSpec::consolidation("v1.0.0-rc.1"),
                vec![angle.key.clone()],
            ),
        )
        .unwrap();
    assert_eq!(
        t.store.borrow().step_blockers.get(&cons.id),
        Some(&vec![angle.id.clone()])
    );
    // A runner that does not know the call is never sent it, nor given a
    // step without the blocks it was asked with.
    let old = td(MemStore {
        steps: true,
        ..MemStore::default()
    });
    assert!(!old.creates_blocked_steps());
    let release = old
        .create_item(&new_item("v1.0.0", Status::InProgress))
        .unwrap();
    let angle = old
        .create_release_step(
            &release.key,
            &step(StepSpec::angle("security", "v1.0.0-rc.1"), Vec::new()),
        )
        .unwrap();
    assert!(
        old.create_release_step(
            &release.key,
            &step(StepSpec::consolidation("v1.0.0-rc.1"), vec![angle.key]),
        )
        .is_err()
    );
    assert_eq!(old.release_steps(&release.key).unwrap().len(), 1);
}

/// A runner older than release steps holds none and refuses to create one.
#[test]
fn a_runner_without_release_steps_refuses_them() {
    let t = td(MemStore::default());
    assert!(!t.holds_release_steps());
    let release = t
        .create_item(&new_item("v1.0.0", Status::InProgress))
        .unwrap();
    assert!(
        t.create_release_step(
            &release.key,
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
    assert!(t.release_steps(&release.key).unwrap().is_empty());
}

/// ASDLC-F6D6: a log entry lives apart from an item's comments, and never
/// answers an open decision request.
#[test]
fn a_log_entry_is_never_a_comment_nor_an_answer_to_a_decision_request() {
    let t = td(MemStore {
        decides: true,
        ..MemStore::default()
    });
    let a = t.create_item(&new_item("a", Status::InReview)).unwrap();
    let request = t.request_decision(&a.key, "Which?").unwrap();
    t.comment(&a.key, "a comment").unwrap();

    let id = { t.store.borrow().items.values().next().unwrap().id.clone() };
    t.store
        .borrow_mut()
        .log(&id, "runner", "moved to In Review")
        .unwrap();

    assert_eq!(
        t.comments(&a.key).unwrap().len(),
        1,
        "the log did not join the item's comments"
    );
    let logs = { t.store.borrow().items.get(&id).unwrap().logs.clone() };
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].2, "moved to In Review");

    let ds = t.decisions(&a.key).unwrap();
    let d = ds.iter().find(|d| d.id == request).unwrap();
    assert!(
        d.is_open(),
        "the log did not answer nor withdraw the open decision request"
    );
    assert_eq!(d.answer, None);
}

/// A store without decisions refuses a request, before any write.
#[test]
fn a_store_without_decisions_refuses_a_request() {
    let t = td(MemStore::default());
    let a = t.create_item(&new_item("a", Status::InReview)).unwrap();
    let before = t.store.borrow().facts.len();
    assert!(!t.holds_decisions());
    assert!(t.request_decision(&a.key, "Which?").is_err());
    assert!(t.decisions(&a.key).unwrap().is_empty());
    assert_eq!(t.store.borrow().facts.len(), before);
}

/// A comment is a person's only when the store says its author is human:
/// never the bridge's own, never one the store says nothing of
/// (ASDLC-RS9P).
#[test]
fn a_comment_is_a_persons_only_when_the_store_says_its_author_is_human() {
    let t = td(MemStore::default());
    let a = t.create_item(&new_item("a", Status::Ready)).unwrap();
    t.comment(&a.key, "from the bridge").unwrap();
    {
        let mut store = t.store.borrow_mut();
        store.comment(&a.id, "p-person", "from a person").unwrap();
        store.comment(&a.id, "p-agent", "from an agent").unwrap();
    }
    assert!(
        t.comments(&a.key).unwrap().iter().all(|c| !c.by_person),
        "a store that does not say makes no comment a person's"
    );
    t.store.borrow_mut().humans = Some(vec!["p-person".into()]);
    let person: Vec<(String, bool)> = t
        .comments(&a.key)
        .unwrap()
        .into_iter()
        .map(|c| (c.body, c.by_person))
        .collect();
    assert_eq!(
        person,
        [
            ("from the bridge".to_string(), false),
            ("from a person".to_string(), true),
            ("from an agent".to_string(), false),
        ]
    );
}

/// The socket protocol (contract, "Socket protocol"): the program's
/// [`socket::SocketStore`] against the fake store served through a real
/// Unix socket.
#[cfg(unix)]
pub(crate) mod over_the_socket {
    use super::*;
    use crate::tracker::livela::socket::{self, MAJOR, SocketStore};
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};

    pub(crate) type Served = Arc<Mutex<MemStore>>;

    /// A short socket path (a Unix socket path is at most 108 bytes).
    fn socket_path() -> std::path::PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("lv-{}-{n}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    /// Serve `connections` connections of a new socket from `store`, as the
    /// runner would, its lock taken one request at a time.
    pub(crate) fn serve(store: &Served, connections: usize) -> std::path::PathBuf {
        let path = socket_path();
        let listener = socket::bind(&path).unwrap();
        let store = store.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(connections) {
                let store = store.clone();
                let stream = stream.unwrap();
                std::thread::spawn(move || {
                    socket::serve_stream_with(stream, |line| {
                        socket::handle(&mut *store.lock().unwrap(), line)
                    })
                    .unwrap();
                });
            }
        });
        path
    }

    #[test]
    fn the_conformance_suite_passes_through_the_runner_socket() {
        let store: Served = Arc::new(Mutex::new(MemStore::default()));
        let path = serve(&store, 2);
        let facts = || store.lock().unwrap().facts.len() as u64;
        for prefix in ["TD", "QA"] {
            let client = SocketStore::connect(&path).unwrap();
            let t = Livela::new(client, prefix, StatusTable::identity());
            let report =
                conformance::run_with(&t, &StatusTable::identity(), "1", Some(&facts)).unwrap();
            assert_eq!(
                report.not_offered,
                vec!["comment edit", "decision request", "task to ticket"]
            );
            assert!(
                report
                    .passed
                    .contains(&"unchanged writes record nothing".to_string())
            );
        }
        let s = store.lock().unwrap();
        let bridge = s.existing_bridge_participant().unwrap();
        assert!(
            s.facts
                .iter()
                .filter(|(_, what)| !what.starts_with("participant "))
                .all(|(author, _)| *author == bridge),
            "every write over the socket is signed spl-asdlc"
        );
        assert_eq!(s.author, "runner", "the runner's author is restored");
        let _ = std::fs::remove_file(&path);
    }

    /// A runner's socket older than this program: the methods it does not
    /// know yet are refused as its own server code refuses them, as a
    /// request it does not understand.
    fn serve_older(store: &Served, unknown: &'static [&'static str]) -> std::path::PathBuf {
        let path = socket_path();
        let listener = UnixListener::bind(&path).unwrap();
        let store = store.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let store = store.clone();
                let stream = stream.unwrap();
                std::thread::spawn(move || {
                    socket::serve_stream_with(stream, |line| {
                        let mut line = line.to_string();
                        for op in unknown {
                            line = line.replace(
                                &format!("\"op\":\"{op}\""),
                                &format!("\"op\":\"{op}_unknown_to_this_runner\""),
                            );
                        }
                        socket::handle(&mut *store.lock().unwrap(), &line)
                    })
                    .unwrap();
                });
            }
        });
        path
    }

    const NEWER: &[&str] = &["removes_web_links", "remove_web_link"];

    /// ASDLC-85SU: a runner that does not know `removes_web_links` yet does
    /// not offer it; the conformance suite goes on and says so.
    #[test]
    fn a_capability_an_older_runner_does_not_know_is_not_offered() {
        let store: Served = Arc::new(Mutex::new(MemStore::default()));
        let path = serve_older(&store, NEWER);
        let client = SocketStore::connect(&path).unwrap();
        let refused = socket::handle(
            &mut *store.lock().unwrap(),
            &socket::encode(&socket::Request {
                major: MAJOR,
                author: None,
                call: socket::Call::RemovesWebLinks,
            })
            .replace(
                "removes_web_links",
                "removes_web_links_unknown_to_this_runner",
            ),
        );
        assert!(
            socket::decode_response(&refused)
                .unwrap()
                .error
                .is_some_and(|e| socket::unknown_method(&e)),
            "{refused}"
        );
        assert!(!client.removes_web_links(), "not offered, no panic");
        let t = Livela::new(client, "TD", StatusTable::identity());
        assert!(!t.unlinks_prs());
        let facts = || store.lock().unwrap().facts.len() as u64;
        let report =
            conformance::run_with(&t, &StatusTable::identity(), "1", Some(&facts)).unwrap();
        assert!(
            report.not_offered.contains(&"PR unlink".to_string()),
            "{:?}",
            report.not_offered
        );
        let _ = std::fs::remove_file(&path);
    }

    /// The GitHub sync through an older runner's socket: a PR renamed so
    /// that it no longer names a ticket keeps the link the bridge laid, as
    /// before, and the pass goes on.
    #[test]
    fn the_sync_through_an_older_runner_keeps_the_link_and_goes_on() {
        use crate::github::fake::{FakeGitHub, pull_request};
        use crate::github::{Identity, PullRequest, RepoSlug, Timestamp};
        let store: Served = Arc::new(Mutex::new(MemStore::default()));
        let path = serve_older(&store, NEWER);
        let t = Livela::new(
            SocketStore::connect(&path).unwrap(),
            "TD",
            StatusTable::identity(),
        );
        let a = t.create_item(&new_item("a", Status::InReview)).unwrap();
        let b = t.create_item(&new_item("b", Status::InProgress)).unwrap();
        let mut config = crate::config::spec_example::config();
        config.tracker.kind = crate::config::TrackerKind::Livela;
        config.tracker.team_keys.clear();
        let repo = RepoSlug::parse(&config.product.repository).unwrap();
        let github = FakeGitHub::new();
        let open = |pr: &PullRequest| {
            let mut s = github.state.borrow_mut();
            s.open_pulls.insert(repo.clone(), Ok(vec![pr.clone()]));
            s.updated_pulls.insert(repo.clone(), Ok(vec![pr.clone()]));
        };
        {
            let mut s = github.state.borrow_mut();
            s.identity = Some(Identity::App {
                slug: "spl-asdlc".into(),
                app_id: "1".into(),
            });
            s.merged_pulls.insert(repo.clone(), Ok(Vec::new()));
            s.closed_pulls.insert(repo.clone(), Ok(Vec::new()));
        }
        let pr = PullRequest {
            title: format!("fix: x, follow-up of {} ({})", b.key, a.key),
            updated_at: Timestamp::parse("2026-10-25T10:00:00Z"),
            ..pull_request(1)
        };
        open(&pr);
        let dir = std::env::temp_dir().join(format!(
            "spl-asdlc-livela-older-sync-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let host = crate::job::Host {
            config_path: std::path::Path::new(crate::config::DEFAULT_PATH),
            tracker: &t,
            budget: None,
            log_path: Some(dir.join("acme.jsonl")),
            env: &|_| None,
        };
        let out = crate::sync::pass_with(&host, &config, &github);
        assert!(out.ok, "{out:?}");
        assert_eq!(t.items_linked_to_pr(&pr.url).unwrap().len(), 2);
        let pr = PullRequest {
            title: format!("fix: x ({})", a.key),
            updated_at: Timestamp::parse("2026-10-25T11:00:00Z"),
            ..pr
        };
        open(&pr);
        let out = crate::sync::pass_with(&host, &config, &github);
        assert!(out.ok, "the pass goes on: {out:?}");
        let mut linked = t.items_linked_to_pr(&pr.url).unwrap();
        linked.sort();
        let mut both = vec![a.key.clone(), b.key.clone()];
        both.sort();
        assert_eq!(linked, both, "the link is kept, as today");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_write_with_no_author_is_signed_spl_asdlc_and_the_author_restored() {
        let mut store = MemStore::default();
        let created = socket::handle(
            &mut store,
            &format!(
                r#"{{"major":{MAJOR},"call":{{"op":"create_ticket","args":{{"project":"project-td","title":"t","description":"","tags":[],"assignee":null,"parent":null,"priority":null,"status":"Backlog"}}}}}}"#
            ),
        );
        let response = socket::decode_response(&created).unwrap();
        assert!(response.error.is_none(), "{created}");
        let bridge = store.existing_bridge_participant().unwrap();
        assert_eq!(store.facts.last().unwrap().0, bridge);
        assert_eq!(store.author, "runner");
    }

    /// ASDLC-F6D6: a log entry travels the wire like any other write, and
    /// never joins the item's comments.
    #[test]
    fn a_log_entry_is_dispatched_over_the_socket_and_never_a_comment() {
        let mut store = MemStore::default();
        let id = store
            .create_ticket("project-td", "t", "", &[], None, None, None, "Backlog")
            .unwrap();
        let bridge = store.bridge_participant().unwrap();
        let line = socket::handle(
            &mut store,
            &format!(
                r#"{{"major":{MAJOR},"author":"{bridge}","call":{{"op":"log","args":{{"id":"{id}","author":"{bridge}","text":"moved on"}}}}}}"#
            ),
        );
        let response = socket::decode_response(&line).unwrap();
        assert!(response.error.is_none(), "{line}");
        let item = store.item(&id).unwrap();
        assert_eq!(item.logs.len(), 1);
        assert_eq!(item.logs[0].2, "moved on");
        assert!(item.comments.is_empty(), "a log never joins the comments");
    }

    /// ASDLC-RM8S: a release step is created and read back through the
    /// runner's socket, with its spec and the writes of its result.
    #[test]
    fn a_release_step_travels_the_socket() {
        let store: Served = Arc::new(Mutex::new(MemStore {
            steps: true,
            ..MemStore::default()
        }));
        let path = serve(&store, 1);
        let t = Livela::new(
            SocketStore::connect(&path).unwrap(),
            "TD",
            StatusTable::identity(),
        );
        assert!(t.holds_release_steps());
        let release = t
            .create_item(&new_item("v1.0.0", Status::InProgress))
            .unwrap();
        let step = t
            .create_release_step(
                &release.key,
                &NewStep {
                    spec: StepSpec::release_note("v1.0.0-rc.1"),
                    title: "Release note".into(),
                    description: String::new(),
                    assignee: None,
                    blocked_by: Vec::new(),
                },
            )
            .unwrap();
        store.lock().unwrap().step_items[0]
            .1
            .writes
            .push(LivelaStepWrite {
                value: serde_json::json!({"en": "x", "fr": "y"}),
                author: "p-agent".into(),
                author_kind: Some(AuthorKind::Agent),
                at: 1,
            });
        let steps = t.release_steps(&release.key).unwrap();
        assert_eq!(steps[0].item.key, step.key);
        assert_eq!(steps[0].spec, StepSpec::release_note("v1.0.0-rc.1"));
        assert_eq!(steps[0].writes[0].author_kind, Some(AuthorKind::Agent));
    }

    /// ASDLC-AW5J: a step born blocked travels the socket whole, and a runner
    /// that does not know the call says it creates none.
    #[test]
    fn a_blocked_release_step_travels_the_socket() {
        let store: Served = Arc::new(Mutex::new(MemStore {
            steps: true,
            blocked_steps: true,
            ..MemStore::default()
        }));
        let path = serve(&store, 1);
        let t = Livela::new(
            SocketStore::connect(&path).unwrap(),
            "TD",
            StatusTable::identity(),
        );
        assert!(t.creates_blocked_steps());
        let release = t
            .create_item(&new_item("v1.0.0", Status::InProgress))
            .unwrap();
        let new = |spec: StepSpec, blocked_by: Vec<String>| NewStep {
            title: spec.kind.as_str().into(),
            spec,
            description: String::new(),
            assignee: None,
            blocked_by,
        };
        let angle = t
            .create_release_step(
                &release.key,
                &new(StepSpec::angle("security", "v1.0.0-rc.1"), Vec::new()),
            )
            .unwrap();
        let cons = t
            .create_release_step(
                &release.key,
                &new(StepSpec::consolidation("v1.0.0-rc.1"), vec![angle.key]),
            )
            .unwrap();
        assert_eq!(
            store.lock().unwrap().step_blockers.get(&cons.id),
            Some(&vec![angle.id])
        );
    }

    /// ASDLC-EVS8, the test `socket: a write request naming another
    /// participant as author (or as the comment's author) is signed by the
    /// spl-asdlc participant or refused`. A write that names a person, as
    /// the request's author or as the author of its comment, log entry or
    /// decision request, is refused, nothing written; a write that names
    /// `spl-asdlc`, or no one, is signed by it. Through a real socket too.
    #[test]
    fn socket_a_write_request_naming_another_participant_as_author_or_as_the_comments_author_is_signed_by_the_spl_asdlc_participant_or_refused()
     {
        let mut store = MemStore {
            decides: true,
            ..MemStore::default()
        };
        let id = store
            .create_ticket("project-td", "t", "", &[], None, None, None, "Backlog")
            .unwrap();
        let bridge = store.bridge_participant().unwrap();
        let person = "p-person".to_string();
        store.participants.insert(person.clone(), "A person".into());
        store.humans = Some(vec![person.clone()]);
        let mine = {
            store.swap_author(&bridge);
            let r = store.request_decision(&id, &bridge, "Which?").unwrap();
            store.swap_author("runner");
            r
        };
        let theirs = {
            store.swap_author(&person);
            let r = store.request_decision(&id, &person, "Theirs?").unwrap();
            store.swap_author("runner");
            r
        };
        let before = store.facts.len();
        let line = |author: Option<&str>, call: String| match author {
            Some(a) => format!(r#"{{"major":{MAJOR},"author":"{a}","call":{call}}}"#),
            None => format!(r#"{{"major":{MAJOR},"call":{call}}}"#),
        };
        let comment = |by: &str| {
            format!(r#"{{"op":"comment","args":{{"id":"{id}","author":"{by}","text":"GO"}}}}"#)
        };
        let refused = [
            line(Some(&person), comment(&bridge)),
            line(None, comment(&person)),
            line(Some(&bridge), comment(&person)),
            line(Some(&person), comment(&person)),
            line(
                None,
                format!(r#"{{"op":"log","args":{{"id":"{id}","author":"{person}","text":"x"}}}}"#),
            ),
            line(
                None,
                format!(
                    r#"{{"op":"request_decision","args":{{"id":"{id}","author":"{person}","question":"q"}}}}"#
                ),
            ),
            line(
                None,
                format!(
                    r#"{{"op":"withdraw_decision","args":{{"request":"{theirs}","by":"{person}"}}}}"#
                ),
            ),
            line(
                Some(&person),
                format!(r#"{{"op":"set_status","args":{{"id":"{id}","status":"Done"}}}}"#),
            ),
        ];
        for request in &refused {
            let response = socket::decode_response(&socket::handle(&mut store, request)).unwrap();
            let error = response.error.expect(request);
            assert!(
                error.starts_with(socket::FOREIGN_AUTHOR)
                    && error.contains(&person)
                    && error.contains(&bridge),
                "{error}"
            );
            assert!(response.ok.is_none());
            assert_eq!(store.facts.len(), before, "nothing written: {request}");
            assert_eq!(store.author, "runner", "the runner's author is restored");
        }
        let item = store.item(&id).unwrap();
        assert!(item.comments.is_empty() && item.logs.is_empty());
        assert_eq!(item.status, "Backlog");

        // Named `spl-asdlc`, or no one: signed by it.
        for request in [
            line(Some(&bridge), comment(&bridge)),
            line(None, comment("")),
            line(
                Some(""),
                format!(r#"{{"op":"withdraw_decision","args":{{"request":"{mine}","by":""}}}}"#),
            ),
        ] {
            let response = socket::decode_response(&socket::handle(&mut store, &request)).unwrap();
            assert!(response.error.is_none(), "{request}: {response:?}");
            assert_eq!(store.facts.last().unwrap().0, bridge, "{request}");
            assert_eq!(store.author, "runner");
        }
        let item = store.item(&id).unwrap();
        assert_eq!(item.comments.len(), 2);
        assert!(item.comments.iter().all(|(_, author, _)| *author == bridge));

        // The program's client, through a real socket: the same refusal.
        let served: Served = Arc::new(Mutex::new(store));
        let path = serve(&served, 1);
        let mut client = SocketStore::connect(&path).unwrap();
        let before = served.lock().unwrap().facts.len();
        client.swap_author(&person);
        let error = client.comment(&id, &person, "GO").unwrap_err();
        assert!(error.starts_with(socket::FOREIGN_AUTHOR), "{error}");
        let error = client.set_status(&id, "Done").unwrap_err();
        assert!(error.starts_with(socket::FOREIGN_AUTHOR), "{error}");
        client.swap_author(&bridge);
        let error = client.comment(&id, &person, "GO").unwrap_err();
        assert!(error.starts_with(socket::FOREIGN_AUTHOR), "{error}");
        assert_eq!(
            served.lock().unwrap().facts.len(),
            before,
            "nothing written"
        );
        client.comment(&id, &bridge, "signed").unwrap();
        let s = served.lock().unwrap();
        assert_eq!(s.facts.last().unwrap().0, bridge);
        assert_eq!(s.facts.len(), before + 1);
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    /// ASDLC-EVS8: a request line longer than `MAX_LINE` is refused and its
    /// connection closed, the rest never read; a line of `MAX_LINE` bytes is
    /// answered. The program refuses to send a longer one.
    #[test]
    fn a_request_line_longer_than_the_cap_is_refused_and_the_connection_closed() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixStream;
        let store: Served = Arc::new(Mutex::new(MemStore::default()));
        let path = serve(&store, 2);
        let stream = UnixStream::connect(&path).unwrap();
        let mut writer = stream.try_clone().unwrap();
        let mut reader = BufReader::new(stream);
        let mut hello = format!(r#"{{"major":{MAJOR},"call":{{"op":"hello"}}}}"#);
        hello.push_str(&" ".repeat(socket::MAX_LINE - hello.len()));
        writer.write_all(hello.as_bytes()).unwrap();
        writer.write_all(b"\n").unwrap();
        let mut response = String::new();
        reader.read_line(&mut response).unwrap();
        assert_eq!(
            socket::decode_response(response.trim_end()).unwrap().ok,
            Some(serde_json::json!(MAJOR)),
            "{response}"
        );
        // One byte over the cap, and no newline: the server reads it all
        // and finds no end to the line.
        let too_long = "x".repeat(socket::MAX_LINE + 1);
        writer.write_all(too_long.as_bytes()).unwrap();
        let mut response = String::new();
        reader.read_line(&mut response).unwrap();
        assert_eq!(
            socket::decode_response(response.trim_end()).unwrap().error,
            Some(socket::too_long())
        );
        let mut rest = String::new();
        match reader.read_line(&mut rest) {
            Ok(0) => {}
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {}
            other => panic!("the connection is closed: {other:?} {rest}"),
        }

        let mut client = SocketStore::connect(&path).unwrap();
        let id = client
            .create_ticket("project-td", "t", "", &[], None, None, None, "Backlog")
            .unwrap();
        let before = store.lock().unwrap().facts.len();
        let error = client
            .set_description(&id, &"x".repeat(socket::MAX_LINE))
            .unwrap_err();
        assert_eq!(error, socket::too_long());
        assert_eq!(store.lock().unwrap().facts.len(), before, "nothing written");
        assert_eq!(
            client.item(&id).unwrap().title,
            "t",
            "the connection goes on"
        );
        let _ = std::fs::remove_file(&path);
    }

    /// ASDLC-EVS8: the socket is created with mode 0600, and its server
    /// answers only a peer of its own user.
    #[test]
    fn the_socket_is_its_users_alone() {
        use std::os::unix::fs::PermissionsExt;
        use std::os::unix::net::UnixStream;
        let path = socket_path();
        std::fs::write(&path, "an old file").unwrap();
        let listener = socket::bind(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{mode:o}");
        drop(listener);
        let _ = std::fs::remove_file(&path);

        let (a, _b) = UnixStream::pair().unwrap();
        let own = socket::own_uid();
        if let Some(peer) = socket::peer_uid(&a).unwrap() {
            assert_eq!(peer, own, "a peer of this process is of its user");
        }
        assert_eq!(socket::peer_refusal(Some(own), own), None);
        assert_eq!(socket::peer_refusal(None, own), None);
        let refusal = socket::peer_refusal(Some(own + 1), own).unwrap();
        assert!(
            refusal.contains(&format!("uid {own}"))
                && refusal.contains(&format!("uid {}", own + 1))
                && refusal.contains("refused"),
            "{refusal}"
        );
    }

    #[test]
    fn a_request_of_another_major_is_refused_never_interpreted() {
        let mut store = MemStore::default();
        let before = store.facts.len();
        // A write the store would do at this major, and an op no major has:
        // both refused by their major alone.
        for call in [
            r#"{"op":"create_ticket","args":{"project":"project-td","title":"t","description":"","tags":[],"assignee":null,"parent":null,"priority":null,"status":"Backlog"}}"#,
            r#"{"op":"drop_everything"}"#,
        ] {
            let other = MAJOR + 1;
            let line = socket::handle(&mut store, &format!(r#"{{"major":{other},"call":{call}}}"#));
            let response = socket::decode_response(&line).unwrap();
            let error = response.error.expect("refused");
            assert!(
                error.contains(&format!("major {MAJOR}"))
                    && error.contains(&format!("major {other}"))
                    && error.contains("not interpreted"),
                "{error}"
            );
            assert!(response.ok.is_none());
            let line = socket::handle(&mut store, &format!(r#"{{"call":{call}}}"#));
            let error = socket::decode_response(&line).unwrap().error.unwrap();
            assert!(error.contains("no major"), "{error}");
        }
        assert_eq!(store.facts.len(), before, "nothing written");
    }

    #[test]
    fn the_program_refuses_a_runner_of_another_major() {
        let line = format!(r#"{{"major":{},"ok":{}}}"#, MAJOR + 1, MAJOR + 1);
        let error = socket::decode_response(&line).unwrap_err();
        assert!(
            error.contains(&format!("this program is major {MAJOR}")),
            "{error}"
        );
    }

    #[test]
    fn a_socket_nobody_serves_is_said_at_connection() {
        let path = socket_path();
        let error = SocketStore::connect(&path).err().unwrap();
        assert!(error.contains("could not be opened"), "{error}");
        assert!(error.contains(&path.display().to_string()), "{error}");
    }

    #[test]
    fn the_host_opens_a_livela_tracker_by_its_socket_and_names_the_missing_key() {
        let mut config = crate::config::spec_example::config();
        config.tracker.kind = crate::config::TrackerKind::Livela;
        config.tracker.project = Some("TD".into());
        config.tracker.socket = None;
        let none = |_: &str| None;
        let error = crate::host::tracker(&config, &none).err().unwrap();
        assert_eq!(error, crate::host::NO_SOCKET);
        assert!(error.contains("socket = "), "it names the key to add");

        let store: Served = Arc::new(Mutex::new(MemStore::default()));
        let path = serve(&store, 1);
        config.tracker.socket = Some(path.display().to_string());
        let tracker = crate::host::tracker(&config, &none).unwrap();
        assert_eq!(tracker.team_key().unwrap(), "TD");
        let _ = std::fs::remove_file(&path);
    }
}

/// Rule FDQ8: outside its tests, the crate holds no store of its own: the
/// only `LivelaStore` it implements is the socket client, so the program
/// reaches the Livela store through the runner's socket alone.
#[test]
fn the_only_livela_store_the_program_holds_is_the_runner_socket() {
    fn walk(dir: &std::path::Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs")
                && !path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .contains("tests")
            {
                let text = std::fs::read_to_string(&path).unwrap();
                for line in text.lines().filter(|l| l.contains("impl LivelaStore for ")) {
                    found.push(format!("{}: {}", path.display(), line.trim()));
                }
            }
        }
    }
    let mut found = Vec::new();
    walk(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut found,
    );
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("socket.rs") && found[0].contains("SocketStore"),
        "{found:?}"
    );
}
