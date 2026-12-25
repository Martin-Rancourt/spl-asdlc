//! The tick against the in-memory GitHub and tracker: the PR pass and the
//! sweep, end to end, and the promise that a second tick on unchanged facts
//! writes nothing, anywhere.

use super::*;
use crate::action_log::Outcome;
use crate::config::Config;
use crate::github::fake::{FakeGitHub, METHOD_REF, METHOD_REPO, pull_request};
use crate::github::{
    Actor, CheckEntry, CheckKind, Identity, PrState, PullRequest, RequiredChecks, Review,
    ReviewThread,
};
use crate::method::texts::{self, BridgeItem};
use crate::method::vocabulary::Status;
use crate::notify::Recorder;
use crate::tracker::ItemKind;
use crate::tracker::fake::FakeTracker;

const COMPLETE: &str = "## Goal\nIt works.\n\n## Acceptance criteria\n- [x] it works\n- [ ] it is fast\n\n## Business rules\nNo new rule.\n";

fn config() -> Config {
    crate::config::spec_example::config()
}

struct World {
    config: Config,
    github: FakeGitHub,
    tracker: FakeTracker,
    signal: Recorder,
    /// The action log the ticks of this world append to, as a host's.
    log_path: std::path::PathBuf,
    /// When its ticks run ([`World::later`] moves it on).
    now: std::cell::Cell<crate::github::Timestamp>,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.log_path);
    }
}

/// A log file no other test writes.
fn log_file() -> std::path::PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!("spl-asdlc-tick-{}-{n}.jsonl", std::process::id()))
}

impl World {
    fn new() -> World {
        let github = FakeGitHub::new();
        github.pin_method(&repo(), METHOD_REF);
        {
            let mut s = github.state.borrow_mut();
            s.identity = Some(Identity::App {
                slug: "spl-asdlc".into(),
                app_id: "1".into(),
            });
            s.open_pulls.insert(repo(), Ok(Vec::new()));
            s.tags.insert(repo(), Vec::new());
            s.branches.insert(repo(), Vec::new());
            s.default_branch.insert(repo(), "main".into());
            s.merged_pulls.insert(repo(), Ok(Vec::new()));
            s.required_checks.insert(
                (repo(), "main".into()),
                Ok(RequiredChecks {
                    contexts: ["required-check".to_string()].into(),
                    strict: false,
                }),
            );
        }
        let tracker = FakeTracker::new("ABC");
        tracker.seed_angle_labels(&config());
        World {
            config: config(),
            github,
            tracker,
            signal: Recorder::default(),
            log_path: log_file(),
            now: std::cell::Cell::new(
                crate::github::Timestamp::parse("2026-10-05T12:00:00Z").unwrap(),
            ),
        }
    }

    /// Its next ticks run `seconds` later.
    fn later(&self, seconds: i64) {
        let now = self.now.get();
        self.now.set(crate::github::Timestamp(
            now.0 + time::Duration::seconds(seconds),
        ));
    }

    fn tick(&self, dry_run: bool) -> (Report, ActionLog) {
        self.tick_with_pin_sync(dry_run, false)
    }

    fn tick_with_pin_sync(&self, dry_run: bool, sync_pins: bool) -> (Report, ActionLog) {
        let t = Tick {
            config: &self.config,
            repo: repo(),
            github: &self.github,
            tracker: &self.tracker,
            signal: &self.signal,
            github_login: bot("spl-asdlc"),
            now: self.now.get(),
            deadline: None,
            dry_run,
            method_texts: Default::default(),
            low_quota: false,
            forbidden_words: Vec::new(),
        };
        // A dry run keeps its log in memory, as the command line does.
        let mut log = if dry_run {
            ActionLog::in_memory()
        } else {
            ActionLog::at(self.log_path.clone())
        };
        let report = run_with_pin_sync(&t, &mut log, sync_pins);
        log.flush().unwrap();
        (report, log)
    }

    fn open(&self, pr: PullRequest) {
        let mut s = self.github.state.borrow_mut();
        s.pull_files
            .insert((repo(), pr.number), Ok(vec!["src/lib.rs".into()]));
        s.comments
            .entry((repo(), pr.number))
            .or_insert_with(|| Ok(Vec::new()));
        if let Some(Ok(list)) = s.open_pulls.get_mut(&repo()) {
            list.retain(|p| p.number != pr.number);
            list.push(pr);
        }
    }

    fn ticket(&self, key: &str, status: Status, pr: &PullRequest) {
        self.tracker.seed(
            key,
            "A ticket",
            &COMPLETE.replace("[ ]", "[x]"),
            status,
            &[],
        );
        self.tracker.link(key, &pr.url);
    }

    /// The open PR `number` as GitHub has it now (the checks the bridge
    /// published on its head included).
    fn open_pr(&self, number: u64) -> Option<PullRequest> {
        match self.github.state.borrow().open_pulls.get(&repo()) {
            Some(Ok(list)) => list.iter().find(|p| p.number == number).cloned(),
            _ => None,
        }
    }

    fn github_writes(&self) -> Vec<String> {
        self.github.writes()
    }
}

fn repo() -> crate::github::RepoSlug {
    crate::github::RepoSlug::parse("example-org/acme").unwrap()
}

fn green(mut pr: PullRequest) -> PullRequest {
    pr.checks = vec![CheckEntry {
        kind: CheckKind::Run,
        name: "required-check".into(),
        workflow: Some("checks".into()),
        status: Some("COMPLETED".into()),
        conclusion: Some("SUCCESS".into()),
        started_at: None,
        details_url: None,
    }];
    pr
}

fn review(author: &str, state: &str, sha: &str, body: &str) -> Review {
    Review {
        id: None,
        author: Some(author.into()),
        body: body.into(),
        state: state.into(),
        commit_sha: Some(sha.into()),
        submitted_at: None,
    }
}

fn children_of(w: &World, key: &str) -> Vec<crate::tracker::Item> {
    crate::tracker::Tracker::children(&w.tracker, key).unwrap()
}

/// The implementer ticks the last box: the ticket's contract is complete.
fn check_every_box(w: &World, key: &str) {
    let all = COMPLETE.replace("- [ ] it is fast", "- [x] it is fast");
    crate::tracker::Tracker::update_description(&w.tracker, key, &all).unwrap();
}

// ---- spec 04 §3: entering In Review ----

#[test]
fn a_green_pr_with_a_complete_contract_opens_a_review_round_then_nothing_more() {
    let w = World::new();
    let pr = green(pull_request(7));
    w.ticket("ABC-1", Status::InProgress, &pr);
    w.open(pr.clone());
    let (report, log) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(w.tracker.item("ABC-1").state.status, Some(Status::InReview));
    let children = children_of(&w, "ABC-1");
    let kinds: Vec<BridgeItem> = children
        .iter()
        .filter_map(|c| texts::bridge_item(&c.description, c.parent.as_deref()))
        .collect();
    let scope = texts::round_scope(&pr.url, &pr.head_sha);
    assert!(kinds.contains(&BridgeItem::Angle {
        scope: scope.clone(),
        angle: "maintainability".into()
    }));
    assert!(kinds.contains(&BridgeItem::Consolidation { scope }));
    let writes = w.tracker.writes();
    assert_eq!(
        writes.first().unwrap(),
        "status ABC-1 In Review",
        "In Review when the PR is opened, before its round: {writes:?}"
    );
    assert_eq!(
        writes.iter().filter(|x| x.contains("In Review")).count(),
        1,
        "{writes:?}"
    );
    assert!(log.entries().iter().all(|e| e.outcome == Outcome::Done));

    // The same facts, a second tick: nothing written; the log notes once
    // why the PR waits.
    quiet(&w);
}

#[test]
fn an_ordinary_pr_creates_every_angle_and_its_consolidation_urgent() {
    let mut w = World::new();
    let mut second = w.config.review.angles[0].clone();
    second.key = "security".into();
    second.notes = None;
    w.config.review.angles.push(second);
    w.tracker.seed_angle_labels(&w.config);
    let pr = green(pull_request(7));
    w.ticket("ABC-1", Status::InProgress, &pr);
    w.open(pr.clone());
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    let children = children_of(&w, "ABC-1");
    assert_eq!(children.len(), 3, "two angles and one consolidation");
    let kinds: Vec<_> = children
        .iter()
        .filter_map(|c| texts::bridge_item(&c.description, c.parent.as_deref()))
        .collect();
    let scope = texts::round_scope(&pr.url, &pr.head_sha);
    for angle in ["maintainability", "security"] {
        assert!(kinds.contains(&BridgeItem::Angle {
            scope: scope.clone(),
            angle: angle.into(),
        }));
    }
    assert!(kinds.contains(&BridgeItem::Consolidation {
        scope: scope.clone()
    }));
    for child in &children {
        assert!(matches!(
            texts::bridge_item(&child.description, child.parent.as_deref()),
            Some(BridgeItem::Angle { scope: s, .. } | BridgeItem::Consolidation { scope: s }) if s == scope
        ));
        assert_eq!(
            w.tracker.priority(&child.key),
            Some(crate::tracker::Priority::Urgent),
            "{} must pass the token guard",
            child.title
        );
    }
    quiet(&w);
}

#[test]
fn a_new_round_supersedes_open_items_and_retries_cancellation_before_angles() {
    for interrupted in [false, true] {
        use crate::tracker::Tracker;
        let w = World::new();
        let mut pr = green(pull_request(7));
        w.ticket("ABC-1", Status::InProgress, &pr);
        w.open(pr.clone());
        assert!(w.tick(false).0.ok());
        let old = children_of(&w, "ABC-1");
        let consolidation = old
            .iter()
            .find(|c| {
                matches!(
                    texts::bridge_item(&c.description, c.parent.as_deref()),
                    Some(BridgeItem::Consolidation { .. })
                )
            })
            .unwrap();
        pr.mergeable = crate::github::Mergeable::Conflicting;
        w.open(pr.clone());
        w.github
            .state
            .borrow_mut()
            .conflict_files
            .insert((repo(), 7), Ok(vec!["src/lib.rs".into()]));
        assert!(w.tick(false).0.ok());
        assert_eq!(
            w.tracker.item("ABC-1").state.status,
            Some(Status::InProgress)
        );
        assert!(w.open_pr(7).unwrap().draft);
        pr.mergeable = crate::github::Mergeable::Mergeable;
        pr.draft = false;
        pr.head_sha = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into();
        w.open(pr.clone());
        if interrupted {
            w.tracker
                .fail_writes_starting_with(&format!("status {} Canceled", consolidation.key));
            assert!(!w.tick(false).0.ok());
            for child in &old {
                assert!(!w.tracker.item(&child.key).state.is_resolved());
            }
            // The next pass may already see the ticket In Review and all new
            // items, even though the opening stopped before its round comment.
            w.tracker
                .set_status("ABC-1", Status::InReview, None)
                .unwrap();
            w.tracker.clear_failing_writes();
        }
        assert!(w.tick(false).0.ok());
        for child in &old {
            assert_eq!(
                w.tracker.item(&child.key).state.status,
                Some(Status::Canceled)
            );
            let comments = w.tracker.comments(&child.key).unwrap();
            let superseded: Vec<_> = comments
                .iter()
                .filter(|c| c.body.contains("spl-asdlc:superseded"))
                .collect();
            assert_eq!(superseded.len(), 1);
            assert!(superseded[0].body.contains("bbbbbbbbbbbb"));
            for new in children_of(&w, "ABC-1")
                .iter()
                .filter(|c| !old.iter().any(|o| o.key == c.key))
            {
                assert!(superseded[0].body.contains(&new.key));
            }
        }
        assert!(
            w.tracker
                .comments("ABC-1")
                .unwrap()
                .iter()
                .any(|c| c.body.contains("Supersedes earlier round items:"))
        );
        quiet(&w);
    }
}

#[test]
fn a_new_round_leaves_resolved_earlier_items_unchanged() {
    use crate::tracker::Tracker;
    let w = World::new();
    let mut pr = green(pull_request(7));
    w.ticket("ABC-1", Status::InProgress, &pr);
    w.open(pr.clone());
    assert!(w.tick(false).0.ok());
    let old = children_of(&w, "ABC-1");
    for (child, status) in old.iter().zip([Status::Done, Status::Canceled]) {
        w.tracker.set_status(&child.key, status, None).unwrap();
    }
    w.tracker
        .set_status("ABC-1", Status::InProgress, None)
        .unwrap();
    let before: Vec<_> = old
        .iter()
        .map(|c| (w.tracker.item(&c.key), w.tracker.comments(&c.key).unwrap()))
        .collect();
    pr.head_sha = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into();
    w.open(pr);
    assert!(w.tick(false).0.ok());
    for (child, (item, comments)) in old.iter().zip(before) {
        assert_eq!(w.tracker.item(&child.key).state.status, item.state.status);
        assert_eq!(
            w.tracker.comments(&child.key).unwrap().len(),
            comments.len()
        );
    }
    quiet(&w);
}

// ---- ASDLC-JA74: the item a PR names is a ticket ----

#[test]
fn a_pr_naming_a_task_makes_it_a_ticket_then_follows_it_without_failing_again() {
    let w = World::new();
    let pr = green(pull_request(7));
    w.ticket("ABC-1", Status::InProgress, &pr);
    w.tracker.set_kind("ABC-1", ItemKind::Task);
    w.open(pr.clone());
    let (report, log) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(w.tracker.kind("ABC-1"), ItemKind::Ticket);
    assert_eq!(w.tracker.item("ABC-1").state.status, Some(Status::InReview));
    let writes = w.tracker.writes();
    assert_eq!(
        &writes[..2],
        ["type ABC-1 ticket", "status ABC-1 In Review"],
        "the type first, then the ticket's cycle: {writes:?}"
    );
    assert!(
        !log.entries()
            .iter()
            .any(|e| matches!(e.outcome, Outcome::Failed(_))),
        "{:?}",
        log.entries()
    );
    // The next passes: no type write, no failure.
    quiet(&w);
    assert_eq!(
        w.tracker
            .writes()
            .iter()
            .filter(|x| x.starts_with("type "))
            .count(),
        1
    );
}

#[test]
fn a_task_whose_type_change_is_refused_is_not_moved_and_is_made_a_ticket_once_it_can() {
    let w = World::new();
    let pr = green(pull_request(7));
    w.ticket("ABC-1", Status::InProgress, &pr);
    w.tracker.set_kind("ABC-1", ItemKind::Task);
    w.open(pr.clone());
    w.tracker.fail_writes_starting_with("type ");
    let (report, _) = w.tick(false);
    assert_eq!(report.failures.len(), 1, "{report:?}");
    assert!(report.failures[0].contains("type ticket"), "{report:?}");
    assert_eq!(
        w.tracker.item("ABC-1").state.status,
        Some(Status::InProgress)
    );
    assert!(
        !w.tracker.writes().iter().any(|x| x.starts_with("status ")),
        "no status write on a task: {:?}",
        w.tracker.writes()
    );
    w.tracker.clear_failing_writes();
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(w.tracker.kind("ABC-1"), ItemKind::Ticket);
    assert_eq!(w.tracker.item("ABC-1").state.status, Some(Status::InReview));
}

#[test]
fn a_dry_run_says_it_would_make_the_task_a_ticket_and_writes_nothing() {
    let w = World::new();
    let pr = green(pull_request(7));
    w.ticket("ABC-1", Status::InProgress, &pr);
    w.tracker.set_kind("ABC-1", ItemKind::Task);
    w.open(pr);
    let intents = crate::dry::Intents::default();
    let gh = crate::dry::DryGitHub {
        inner: &w.github,
        intents: &intents,
    };
    let tr = crate::dry::DryTracker {
        inner: &w.tracker,
        intents: &intents,
    };
    let sig = crate::dry::DrySignal { intents: &intents };
    let t = Tick {
        config: &w.config,
        repo: repo(),
        github: &gh,
        tracker: &tr,
        signal: &sig,
        github_login: bot("spl-asdlc"),
        now: crate::github::Timestamp::parse("2026-10-05T12:00:00Z").unwrap(),
        deadline: None,
        dry_run: true,
        method_texts: Default::default(),
        low_quota: false,
        forbidden_words: Vec::new(),
    };
    let mut log = ActionLog::in_memory();
    let report = run(&t, &mut log);
    assert!(report.ok(), "{report:?}");
    assert!(w.tracker.writes().is_empty());
    assert_eq!(w.tracker.kind("ABC-1"), ItemKind::Task);
    let lines = intents.lines();
    assert_eq!(
        lines.first().map(String::as_str),
        Some("tracker: make ABC-1 a ticket"),
        "{lines:?}"
    );
}

// ---- BR-ASDLC-015: an item carries its protocol, frozen at creation ----

#[test]
fn a_rounds_items_carry_their_protocol_and_one_found_by_its_marker_is_never_rewritten() {
    let w = World::new();
    let pr = green(pull_request(7));
    w.ticket("ABC-1", Status::InProgress, &pr);
    w.open(pr.clone());
    // An angle sub-item of this round, created by an older bridge (its
    // creation answer lost), with another protocol.
    let scope = texts::round_scope(&pr.url, &pr.head_sha);
    let m = texts::marker("angle", &[("scope", &scope), ("angle", "maintainability")]);
    let older = format!(
        "{m}\n\n## Goal\nAn older text.\n\n## Acceptance criteria\n- [ ] it\n\n## Business rules\nNo new rule.\n\n## Protocol\n\nAn older protocol.\n"
    );
    w.tracker.seed(
        "ABC-900",
        "Maintainability review",
        &older,
        Status::Ready,
        &[],
    );
    w.tracker.state.borrow_mut().set_parent("ABC-900", "ABC-1");
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(w.tracker.item("ABC-900").description, older);
    assert!(
        !w.tracker.writes().iter().any(|x| x.starts_with("describe")),
        "{:?}",
        w.tracker.writes()
    );
    let children = children_of(&w, "ABC-1");
    let angles: Vec<_> = children
        .iter()
        .filter(|c| {
            matches!(
                texts::bridge_item(&c.description, c.parent.as_deref()),
                Some(BridgeItem::Angle { .. })
            )
        })
        .collect();
    assert_eq!(angles.len(), 1, "found by its marker, not created again");
    // The item the tick created carries the protocol of this bridge.
    let consolidation = children
        .iter()
        .find(|c| {
            matches!(
                texts::bridge_item(&c.description, c.parent.as_deref()),
                Some(BridgeItem::Consolidation { .. })
            )
        })
        .unwrap();
    assert!(
        consolidation.description.contains(&format!(
            "The method's texts at `{}`, the version of spl-asdlc this project's workflows are pinned on, copied by the bridge (spl-asdlc {})",
            crate::github::fake::METHOD_AT,
            texts::protocol::VERSION
        )) && consolidation.description.contains("### Consolidate"),
        "{}",
        consolidation.description
    );
    quiet(&w);
}

#[test]
fn a_new_angle_sub_item_embeds_the_pr_review_protocol_and_links_the_projects_notes() {
    // The notes come from the example of spec 08, parsed: a review angle's
    // `notes` is read from the file and linked from its sub-item.
    let w = World::new();
    assert_eq!(
        w.config.review.angles[0].notes.as_deref(),
        Some(".spl-asdlc/angles/maintainability.md")
    );
    let pr = green(pull_request(7));
    w.ticket("ABC-1", Status::InProgress, &pr);
    w.open(pr.clone());
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    let angle = children_of(&w, "ABC-1")
        .into_iter()
        .find(|c| {
            matches!(
                texts::bridge_item(&c.description, c.parent.as_deref()),
                Some(BridgeItem::Angle { .. })
            )
        })
        .unwrap();
    let d = &angle.description;
    assert!(d.contains("### Review a PR from one angle"), "{d}");
    assert!(d.contains("### Angle: maintainability"), "{d}");
    assert!(
        d.contains(
            "- Project notes: `.spl-asdlc/angles/maintainability.md`, in the project's repository"
        ),
        "{d}"
    );
    assert!(crate::method::contract::missing_from_contract(d).is_empty());
}

// ---- BR-ASDLC-032: the texts of the version the project is pinned on ----

/// The method's protocols and angle texts at `METHOD_REPO@rev`, each
/// carrying `word`.
fn method_at(w: &World, rev: &str, word: &str) {
    use crate::method::texts::protocol::{Job, angle_path};
    let method = RepoSlug::parse(METHOD_REPO).unwrap();
    let mut s = w.github.state.borrow_mut();
    let mut put = |path: String, text: String| {
        s.files
            .insert((method.clone(), rev.to_string(), path), Ok(text));
    };
    put(
        Job::PrAngle.path().into(),
        format!("# Review a PR from one angle\n\nThe {word} PR-review protocol."),
    );
    put(
        Job::PrConsolidation.path().into(),
        format!("# Consolidate\n\nThe {word} consolidation protocol."),
    );
    for key in ["maintainability", "security"] {
        put(
            angle_path(key),
            format!("# Angle: {key}\n\nThe {word} {key} text."),
        );
    }
}

fn round_items(w: &World, key: &str) -> Vec<crate::tracker::Item> {
    children_of(w, key)
        .into_iter()
        .filter(|c| {
            matches!(
                texts::bridge_item(&c.description, c.parent.as_deref()),
                Some(BridgeItem::Angle { .. } | BridgeItem::Consolidation { .. })
            )
        })
        .collect()
}

#[test]
fn a_rounds_items_carry_the_texts_of_the_version_the_projects_callers_pin() {
    let w = World::new();
    w.github.pin_caller(&repo(), METHOD_REPO, "v1.3.0");
    method_at(&w, "v1.3.0", "pinned");
    let pr = green(pull_request(7));
    w.ticket("ABC-1", Status::InProgress, &pr);
    w.open(pr.clone());
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    let items = round_items(&w, "ABC-1");
    assert_eq!(items.len(), 2, "{items:?}");
    for i in &items {
        let d = &i.description;
        assert!(
            d.contains("The method's texts at `example-org/spl-asdlc@v1.3.0`"),
            "{d}"
        );
        // Never this build's own copy.
        assert!(
            !d.contains("### Review a PR from one angle\n\n**Input**"),
            "{d}"
        );
        assert!(!d.contains("### Consolidate\n\n**Input**"), "{d}");
    }
    let angle = items
        .iter()
        .find(|i| i.title.starts_with("Maintainability review"))
        .unwrap();
    assert!(angle.description.contains("The pinned PR-review protocol."));
    assert!(
        angle
            .description
            .contains("The pinned maintainability text.")
    );
    let consolidation = items
        .iter()
        .find(|i| i.title.starts_with("Consolidation"))
        .unwrap();
    assert!(
        consolidation
            .description
            .contains("The pinned consolidation protocol.")
    );
    // Read with the project's token, from the method's repository the
    // callers name, at their ref.
    let reads = w.github.state.borrow().reads_from.clone();
    assert!(
        reads
            .iter()
            .all(|r| r.starts_with("example-org/spl-asdlc@v1.3.0 ")
                && r.ends_with(" via example-org/acme")),
        "{reads:?}"
    );
}

#[test]
fn two_projects_pinned_on_two_versions_each_get_their_own_texts_read_once_per_tick() {
    use crate::method::texts::protocol::Job;
    let w = World::new();
    let beta = RepoSlug::parse("example-org/beta").unwrap();
    w.github.pin_caller(&repo(), METHOD_REPO, "v1.2.0");
    w.github.pin_caller(&beta, METHOD_REPO, "v1.3.0");
    method_at(&w, "v1.2.0", "older");
    method_at(&w, "v1.3.0", "newer");
    // One bridge, one GitHub client: a tick per repository.
    let tick_of = |r: &RepoSlug| Tick {
        config: &w.config,
        repo: r.clone(),
        github: &w.github,
        tracker: &w.tracker,
        signal: &w.signal,
        github_login: bot("spl-asdlc"),
        now: crate::github::Timestamp::parse("2026-10-05T12:00:00Z").unwrap(),
        deadline: None,
        dry_run: false,
        method_texts: Default::default(),
        low_quota: false,
        forbidden_words: Vec::new(),
    };
    let (acme, b) = (tick_of(&repo()), tick_of(&beta));
    let older = method_texts::texts(&acme, "main", Job::PrAngle, Some("security")).unwrap();
    let newer = method_texts::texts(&b, "main", Job::PrAngle, Some("security")).unwrap();
    assert_eq!(older.at, "example-org/spl-asdlc@v1.2.0");
    assert!(older.protocol.contains("The older PR-review protocol."));
    assert_eq!(
        older.angle.as_deref(),
        Some("# Angle: security\n\nThe older security text.")
    );
    assert_eq!(newer.at, "example-org/spl-asdlc@v1.3.0");
    assert!(newer.protocol.contains("The newer PR-review protocol."));
    assert!(newer.angle.unwrap().contains("The newer security text."));
    // A second item of the same tick reads nothing again; the protocol
    // already read is shared with another angle's.
    assert_eq!(
        method_texts::texts(&acme, "main", Job::PrAngle, Some("security")).unwrap(),
        older
    );
    method_texts::texts(&acme, "main", Job::PrAngle, Some("maintainability")).unwrap();
    let reads = w.github.state.borrow().reads_from.clone();
    let of_acme: Vec<_> = reads
        .iter()
        .filter(|r| r.ends_with("via example-org/acme"))
        .collect();
    assert_eq!(of_acme.len(), 3, "{reads:?}");
    assert!(of_acme.iter().all(|r| r.contains("@v1.2.0 ")), "{reads:?}");
    // An angle the pinned version has no text for: a project's own.
    let own = method_texts::texts(&acme, "main", Job::PrAngle, Some("accessibility")).unwrap();
    assert_eq!((own.angle, own.retired), (None, None));
    // The next tick reads again.
    let again = tick_of(&repo());
    method_texts::texts(&again, "main", Job::PrAngle, Some("security")).unwrap();
    assert_eq!(
        w.github
            .state
            .borrow()
            .reads_from
            .iter()
            .filter(|r| r.ends_with("via example-org/acme"))
            .count(),
        6
    );
}

#[test]
fn texts_that_cannot_be_read_open_no_round_and_are_said_once_never_replaced() {
    let w = World::new();
    // Pinned on a ref the method's repository does not hold (or a private
    // repository the token cannot see: GitHub says 404 for both).
    w.github.pin_caller(&repo(), METHOD_REPO, "v9.9.9");
    let pr = green(pull_request(7));
    w.ticket("ABC-1", Status::InProgress, &pr);
    w.open(pr.clone());
    for _ in 0..2 {
        let (report, _) = w.tick(false);
        assert!(!report.ok(), "{report:?}");
        let said = report.failures.join("; ");
        assert!(
            said.contains("the method's texts for the review round of")
                && said.contains("docs/agents/review-pr.md is not at example-org/spl-asdlc@v9.9.9")
                && said.contains("docs/setup/github-app.md"),
            "{said}"
        );
    }
    assert!(
        round_items(&w, "ABC-1").is_empty(),
        "no item, so no fallback"
    );
    let comments = w.tracker.comments("ABC-1").unwrap();
    let notices: Vec<_> = comments
        .iter()
        .filter(|c| c.body.contains("spl-asdlc:method-texts"))
        .collect();
    assert_eq!(notices.len(), 1, "said once: {comments:?}");
    assert!(
        notices[0]
            .body
            .contains("It never copies other texts instead"),
        "{}",
        notices[0].body
    );
    // Once the texts can be read, the round opens with them.
    method_at(&w, "v9.9.9", "late");
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    let items = round_items(&w, "ABC-1");
    assert_eq!(items.len(), 2);
    assert!(items.iter().all(|i| i.description.contains("@v9.9.9`")));
}

#[test]
fn without_a_caller_of_the_method_no_version_is_told_and_no_round_opens() {
    let w = World::new();
    w.github.state.borrow_mut().everywhere.clear();
    let pr = green(pull_request(7));
    w.ticket("ABC-1", Status::InProgress, &pr);
    w.open(pr.clone());
    let (report, _) = w.tick(false);
    let said = report.failures.join("; ");
    assert!(
        said.contains("calls a reusable workflow of the method"),
        "{said}"
    );
    assert!(round_items(&w, "ABC-1").is_empty());
}

#[test]
fn a_draft_pr_on_a_ticket_nobody_marked_started_writes_nothing() {
    // In Progress is the implementer's: the bridge is no backup for it.
    let w = World::new();
    let mut pr = green(pull_request(7));
    pr.draft = true;
    w.ticket("ABC-1", Status::Ready, &pr);
    w.open(pr);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(w.tracker.item("ABC-1").state.status, Some(Status::Ready));
    assert!(w.tracker.writes().is_empty(), "{:?}", w.tracker.writes());
    assert!(children_of(&w, "ABC-1").is_empty(), "no round for a draft");
    quiet(&w);
}

#[test]
fn a_draft_pr_keeps_its_ticket_in_progress() {
    let w = World::new();
    let mut pr = green(pull_request(7));
    pr.draft = true;
    w.ticket("ABC-1", Status::InProgress, &pr);
    w.open(pr);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(
        w.tracker.item("ABC-1").state.status,
        Some(Status::InProgress)
    );
    assert!(children_of(&w, "ABC-1").is_empty(), "no round for a draft");
    assert!(w.tracker.writes().is_empty(), "{:?}", w.tracker.writes());
    quiet(&w);
}

#[test]
fn an_opened_pr_moves_its_ticket_to_in_review_before_its_ci() {
    let w = World::new();
    let pr = pull_request(7); // no checks yet
    w.ticket("ABC-1", Status::InProgress, &pr);
    w.open(pr.clone());
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(w.tracker.item("ABC-1").state.status, Some(Status::InReview));
    assert!(
        children_of(&w, "ABC-1").is_empty(),
        "the round waits for green CI"
    );
    quiet(&w);
    // CI turns green: the round opens, the ticket is not written In Review again.
    w.open(green(pr));
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(!children_of(&w, "ABC-1").is_empty());
    assert_eq!(
        w.tracker
            .writes()
            .iter()
            .filter(|x| x.contains("In Review"))
            .count(),
        1,
        "{:?}",
        w.tracker.writes()
    );
}

#[test]
fn a_ready_or_backlog_ticket_whose_pr_is_opened_goes_straight_to_in_review() {
    for from in [Status::Ready, Status::Backlog] {
        let w = World::new();
        let pr = pull_request(7);
        w.ticket("ABC-1", from, &pr);
        w.open(pr);
        w.tick(false);
        assert_eq!(
            w.tracker.item("ABC-1").state.status,
            Some(Status::InReview),
            "{from:?}"
        );
        assert_eq!(
            w.tracker.writes(),
            vec!["status ABC-1 In Review"],
            "{from:?}: no In Progress on the way"
        );
        quiet(&w);
    }
}

#[test]
fn a_pr_put_back_in_draft_is_out_of_the_flow_and_writes_nothing() {
    let w = World::new();
    let mut pr = pull_request(7);
    w.ticket("ABC-1", Status::InProgress, &pr);
    w.open(pr.clone());
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-1").state.status, Some(Status::InReview));
    let before = (w.tracker.writes().len(), w.github_writes().len());
    pr.draft = true;
    w.open(pr.clone());
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(
        report.waiting_lines(),
        vec!["waiting: pr#7 it is a draft, out of the flow until it is marked ready"]
    );
    assert_eq!(
        w.tracker.item("ABC-1").state.status,
        Some(Status::InReview),
        "nothing written from a draft"
    );
    assert_eq!(
        (w.tracker.writes().len(), w.github_writes().len()),
        before,
        "{:?}",
        &w.tracker.writes()[before.0..]
    );
    quiet(&w);
    // Ready again: back in the flow, where it left it.
    pr.draft = false;
    w.open(green(pr.clone()));
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(!round(&w, "ABC-1", &pr).is_empty(), "its round opens");
    assert_eq!(w.tracker.item("ABC-1").state.status, Some(Status::InReview));
}

#[test]
fn a_pr_put_in_draft_during_its_round_writes_nothing_and_its_round_goes_on_once_ready() {
    let w = World::new();
    let mut pr = in_review(&w, 7);
    check_every_box(&w, "ABC-7");
    let before = (w.tracker.writes().len(), w.github_writes().len());
    pr.draft = true;
    // A draft's checks are not read: red, conflicting and approved, it is
    // neither told of its conflict nor merged.
    let mut draft = approved(&w, pr.clone());
    let items = round(&w, "ABC-7", &pr);
    draft.checks.clear();
    draft.mergeable = crate::github::Mergeable::Conflicting;
    w.open(draft);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(
        (w.tracker.writes().len(), w.github_writes().len()),
        before,
        "{:?} {:?}",
        &w.tracker.writes()[before.0..],
        &w.github_writes()[before.1..]
    );
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::InReview));
    assert_eq!(round(&w, "ABC-7", &pr), items, "its round stays as it is");
    // Marked ready: the round goes on and the PR merges.
    pr.draft = false;
    w.open(approved(&w, pr.clone()));
    w.tick(false);
    assert!(
        w.github_writes()
            .contains(&"merge example-org/acme#7 at head-7 squash".to_string())
    );
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::ToDeploy));
}

#[test]
fn a_draft_pr_on_a_ticket_past_the_merge_leaves_it_where_it_is() {
    for status in [Status::ToDeploy, Status::Done] {
        let w = World::new();
        let all = COMPLETE.replace("- [ ] it is fast", "- [x] it is fast");
        w.tracker.seed("ABC-7", "A ticket", &all, status, &[]);
        let mut pr = green(pull_request(8));
        pr.draft = true;
        w.tracker.link("ABC-7", &pr.url);
        w.open(pr);
        let (report, _) = w.tick(false);
        assert!(report.ok(), "{report:?}");
        assert_eq!(w.tracker.item("ABC-7").state.status, Some(status));
        assert!(w.tracker.writes().is_empty(), "{:?}", w.tracker.writes());
        assert!(w.github_writes().is_empty(), "{:?}", w.github_writes());
    }
}

#[test]
fn a_draft_pr_counts_for_nothing_among_its_tickets_prs() {
    // BR-ASDLC-008: the merge of the ticket's other PR, every box ticked,
    // puts it To Deploy; a draft PR of the ticket does not hold it.
    let w = World::new();
    let pr = in_review(&w, 7);
    check_every_box(&w, "ABC-7");
    let mut draft = green(pull_request(8));
    draft.draft = true;
    w.tracker.link("ABC-7", &draft.url);
    w.open(draft);
    w.open(approved(&w, pr.clone()));
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::ToDeploy));
    assert!(merge_comment(&w, "ABC-7", &pr).contains("state: To Deploy"));
}

/// One run of `name` in the `pr` workflow, completed with `conclusion`.
fn pr_run(name: &str, conclusion: &str, started: &str) -> CheckEntry {
    CheckEntry {
        kind: CheckKind::Run,
        name: name.into(),
        workflow: Some("pr".into()),
        status: Some("COMPLETED".into()),
        conclusion: Some(conclusion.into()),
        started_at: crate::github::Timestamp::parse(started),
        details_url: None,
    }
}

#[test]
fn a_ready_pr_whose_required_check_is_the_draft_runs_skipped_one_waits_then_merges() {
    // On a draft no job runs: GitHub reports every job skipped, and a
    // skipped job passes a required check. Marked ready, the PR waits for
    // the ready run's own success on the same head.
    let mut w = World::new();
    no_review(&mut w);
    let mut pr = ready_pr(&w);
    pr.checks = vec![
        pr_run("guards", "SKIPPED", "2026-10-15T10:00:00Z"),
        pr_run("required-check", "SKIPPED", "2026-10-15T10:00:00Z"),
    ];
    w.open(pr.clone());
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(!merged(&w), "{:?}", w.github_writes());
    assert_eq!(
        report.waiting_lines(),
        vec![
            "waiting: pr#7 the required check `required-check` was skipped at head-7: only a success counts"
        ]
    );
    // The ready run's first job succeeded; its required-check has not.
    pr.checks
        .push(pr_run("guards", "SUCCESS", "2026-10-15T10:05:00Z"));
    w.open(pr.clone());
    w.tick(false);
    assert!(!merged(&w), "{:?}", w.github_writes());
    // The ready run's required-check succeeded: the PR merges.
    pr.checks
        .push(pr_run("required-check", "SUCCESS", "2026-10-15T10:06:00Z"));
    w.open(pr);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(merged(&w), "{:?}", w.github_writes());
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::ToDeploy));
}

#[test]
fn a_ready_pr_whose_checks_never_ran_is_marked_ready_again_once_then_reported() {
    // ASDLC-GSTY: a push in draft and the PR marked ready right after gave a
    // single run with the draft's payload, every job skipped, and the event
    // that marked the PR ready ran nothing. Once the head has been quiet,
    // the bridge returns the PR to draft and marks it ready, once per head.
    let mut w = World::new();
    no_review(&mut w);
    let mut pr = ready_pr(&w);
    pr.checks = vec![
        pr_run("guards", "SKIPPED", "2026-10-15T10:00:00Z"),
        pr_run("required-check", "SKIPPED", "2026-10-15T10:00:00Z"),
    ];
    pr.updated_at = crate::github::Timestamp::parse("2026-10-15T10:00:00Z");
    w.open(pr.clone());
    // Two minutes later: the checks may still come.
    w.now
        .set(crate::github::Timestamp::parse("2026-10-15T10:02:00Z").unwrap());
    w.tick(false);
    assert!(
        !w.github_writes()
            .iter()
            .any(|l| l.starts_with("ready-pull")),
        "{:?}",
        w.github_writes()
    );
    // An hour later, still nothing ran: draft, then ready, and one comment.
    w.now
        .set(crate::github::Timestamp::parse("2026-10-15T11:00:00Z").unwrap());
    let (report, _) = w.tick(false);
    let writes = w.github_writes();
    let draft = writes
        .iter()
        .position(|l| l == "draft-pull example-org/acme#7")
        .expect("returned to draft");
    let ready = writes
        .iter()
        .position(|l| l == "ready-pull example-org/acme#7")
        .expect("marked ready");
    assert!(draft < ready, "{writes:?}");
    assert_eq!(
        writes
            .iter()
            .filter(|l| l.starts_with("comment example-org/acme#7 At head-7"))
            .count(),
        1,
        "{writes:?}"
    );
    assert_eq!(
        report.waiting_lines(),
        vec![
            "waiting: pr#7 the required check `required-check` was skipped at head-7: the bridge ran its checks again"
        ]
    );
    assert!(!merged(&w), "{writes:?}");
    // Still nothing ran: no second round trip, one report for a person.
    w.open(pr.clone());
    w.now
        .set(crate::github::Timestamp::parse("2026-10-15T12:00:00Z").unwrap());
    w.tick(false);
    w.tick(false);
    let writes = w.github_writes();
    assert_eq!(
        writes
            .iter()
            .filter(|l| l.starts_with("ready-pull"))
            .count(),
        1,
        "{writes:?}"
    );
    assert_eq!(
        writes
            .iter()
            .filter(|l| l
                .starts_with("comment example-org/acme#7 The bridge ran this PR's checks again"))
            .count(),
        1,
        "{writes:?}"
    );
    // The ready run succeeds: the PR merges as any green PR.
    pr.checks
        .push(pr_run("required-check", "SUCCESS", "2026-10-15T12:05:00Z"));
    pr.checks
        .push(pr_run("guards", "SUCCESS", "2026-10-15T12:05:00Z"));
    w.open(pr);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(merged(&w), "{:?}", w.github_writes());
}

#[test]
fn an_incomplete_contract_is_said_once_on_the_pr() {
    let w = World::new();
    let pr = green(pull_request(7));
    w.tracker
        .seed("ABC-1", "A ticket", "## Goal\nx\n", Status::InProgress, &[]);
    w.tracker.link("ABC-1", &pr.url);
    w.open(pr);
    w.tick(false);
    w.tick(false);
    let comments: Vec<String> = w
        .github_writes()
        .into_iter()
        .filter(|l| l.starts_with("comment"))
        .collect();
    assert_eq!(comments.len(), 1, "{comments:?}");
    assert!(comments[0].contains("The contract of ABC-1 is incomplete"));
    assert_eq!(
        w.tracker.item("ABC-1").state.status,
        Some(Status::InReview),
        "opened: In Review, the round waiting for the contract"
    );
}

/// SID-1222: the hold is said on the ticket too, once per set of missing
/// parts, and nothing more once the contract is complete.
#[test]
fn an_incomplete_contract_is_said_once_on_the_ticket_too() {
    let w = World::new();
    let pr = green(pull_request(7));
    w.tracker
        .seed("ABC-1", "A ticket", "## Goal\nx\n", Status::InProgress, &[]);
    w.tracker.link("ABC-1", &pr.url);
    w.open(pr);
    let held = |w: &World| -> Vec<String> {
        w.tracker
            .comments("ABC-1")
            .unwrap()
            .into_iter()
            .filter(|c| c.body.contains("PR #7 is held"))
            .map(|c| c.body)
            .collect()
    };
    w.tick(false);
    w.tick(false);
    let said = held(&w);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].contains("the contract of this ticket is incomplete"),
        "{}",
        said[0]
    );
    assert!(
        said[0].contains("spl-asdlc ticket check ABC-1"),
        "{}",
        said[0]
    );
    // What is missing changes: said again, once.
    w.tracker
        .update_description(
            "ABC-1",
            "## Goal\nx\n\n## Acceptance criteria\n- [x] done\n",
        )
        .unwrap();
    w.tick(false);
    w.tick(false);
    assert_eq!(held(&w).len(), 2, "{:?}", held(&w));
    // Complete: nothing more is said on the ticket.
    w.tracker
        .update_description(
            "ABC-1",
            "## Goal\nx\n\n## Acceptance criteria\n- [x] done\n\n## Business rules\nNone.\n",
        )
        .unwrap();
    w.tick(false);
    w.tick(false);
    assert_eq!(held(&w).len(), 2, "{:?}", held(&w));
}

#[test]
fn a_pr_without_a_ticket_is_told_once_and_left_alone() {
    let w = World::new();
    w.open(green(pull_request(7)));
    w.tick(false);
    w.tick(false);
    let comments: Vec<String> = w
        .github_writes()
        .into_iter()
        .filter(|l| l.starts_with("comment"))
        .collect();
    assert_eq!(comments.len(), 1);
    assert!(w.tracker.writes().is_empty());
}

/// A PR whose branch names its ticket (`<type>/<ticket-id>-<description>`,
/// any case) is linked to it with no tracker link: the ticket goes In Review
/// and the bridge lays the tracker's link once (ASDLC-VW9U).
#[test]
fn a_pr_named_by_its_branch_is_linked_and_its_ticket_goes_in_review() {
    let w = World::new();
    w.tracker.seed(
        "ABC-12",
        "A ticket",
        &COMPLETE.replace("[ ]", "[x]"),
        Status::InProgress,
        &[],
    );
    let mut pr = pull_request(7);
    pr.head_ref = "fix/abc-12-mcp-settings".into();
    pr.title = "fix(mcp): settings (ABC-12)".into();
    w.open(pr.clone());
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(
        w.tracker.item("ABC-12").state.status,
        Some(Status::InReview)
    );
    assert_eq!(
        w.tracker.items_linked_to_pr(&pr.url).unwrap(),
        vec!["ABC-12"]
    );
    assert!(
        !w.github_writes().iter().any(|l| l.starts_with("comment")),
        "no « no ticket » comment: {:?}",
        w.github_writes()
    );
    let links = |w: &World| {
        w.tracker
            .writes()
            .iter()
            .filter(|x| x.contains("link"))
            .count()
    };
    let laid = links(&w);
    w.tick(false);
    assert_eq!(links(&w), laid, "the link is laid once");
    // The action log says the bridge laid it, on the ticket: the GitHub sync
    // reads it back to drop the link once the PR no longer names the ticket
    // (ASDLC-85SU).
    let (entries, _) = ActionLog::read(&w.log_path).unwrap();
    assert!(
        entries.iter().any(|e| e.object == "ABC-12"
            && super::link::link_action_url(&e.action) == Some(pr.url.as_str())
            && e.outcome == crate::action_log::Outcome::Done),
        "{entries:?}"
    );
}

#[test]
fn a_behind_branch_is_brought_up_to_date_before_the_round() {
    let w = World::new();
    let mut pr = green(pull_request(7));
    pr.merge_state = "BEHIND".into();
    w.ticket("ABC-1", Status::InProgress, &pr);
    w.open(pr);
    w.tick(false);
    assert_eq!(
        w.github_writes(),
        vec!["update-branch example-org/acme#7 at head-7"]
    );
    assert_eq!(w.tracker.item("ABC-1").state.status, Some(Status::InReview));
    assert!(children_of(&w, "ABC-1").is_empty(), "no round yet");
}

// ---- spec 04 §4-6: reviews, approval, merge ----

fn in_review(w: &World, number: u64) -> PullRequest {
    let pr = green(pull_request(number));
    w.ticket(&format!("ABC-{number}"), Status::InProgress, &pr);
    w.open(pr.clone());
    w.tick(false);
    assert_eq!(
        w.tracker.item(&format!("ABC-{number}")).state.status,
        Some(Status::InReview)
    );
    // As GitHub has it now: its head carries the contract check.
    w.open_pr(number).unwrap_or(pr)
}

#[test]
fn an_approved_green_pr_is_merged_and_its_ticket_goes_to_deploy() {
    let w = World::new();
    let mut pr = in_review(&w, 7);
    check_every_box(&w, "ABC-7");
    let angle = children_of(&w, "ABC-7")
        .into_iter()
        .find(|c| c.title.starts_with("Maintainability"))
        .unwrap();
    // Its agent closes it once its review is published (ASDLC-WMTX).
    w.tracker.moved_by_someone(&angle.key, Status::Done);
    pr.reviews = vec![
        review(
            "angle-agent",
            "COMMENTED",
            &pr.head_sha,
            &format!("Reviewed for {}.", angle.key),
        ),
        review("coordinator-login", "APPROVED", &pr.head_sha, "LGTM"),
    ];
    pr.threads = vec![ReviewThread {
        resolved: true,
        outdated: false,
        path: None,
    }];
    w.open(pr);
    let (report, log) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(log.entries().iter().all(|e| e.outcome == Outcome::Done));
    assert_eq!(w.tracker.item(&angle.key).state.status, Some(Status::Done));
    assert!(
        w.github_writes()
            .contains(&"merge example-org/acme#7 at head-7 squash".to_string())
    );
    assert!(
        w.github_writes()
            .contains(&"delete-branch example-org/acme feat/change-7".to_string())
    );
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::ToDeploy));
    let comments = crate::tracker::Tracker::comments(&w.tracker, "ABC-7").unwrap();
    assert!(comments.iter().any(|c| {
        c.body
            .contains("merged_pr: https://github.com/example-org/acme/pull/7")
    }));
}

/// A ticket whose PR is opened always goes through In Review (BR-ASDLC-037):
/// with no review configured, one pass writes In Review, merges and writes
/// To Deploy.
#[test]
fn without_a_review_one_pass_writes_in_review_merges_and_writes_to_deploy() {
    let mut w = World::new();
    w.config.review.angles = Vec::new();
    let pr = green(pull_request(7));
    w.ticket("ABC-7", Status::InProgress, &pr);
    check_every_box(&w, "ABC-7");
    w.open(pr);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(
        w.github_writes()
            .contains(&"merge example-org/acme#7 at head-7 squash".to_string()),
        "{:?}",
        w.github_writes()
    );
    let statuses: Vec<String> = w
        .tracker
        .writes()
        .into_iter()
        .filter(|l| l.starts_with("status ABC-7 "))
        .collect();
    assert_eq!(
        statuses,
        vec!["status ABC-7 In Review", "status ABC-7 To Deploy"],
        "{:?}",
        w.tracker.writes()
    );
}

/// The In Review write failed: the PR is not merged past it, so the
/// ticket never skips In Review (BR-ASDLC-037).
#[test]
fn a_failed_in_review_write_holds_the_merge() {
    let mut w = World::new();
    w.config.review.angles = Vec::new();
    let pr = green(pull_request(7));
    w.ticket("ABC-7", Status::InProgress, &pr);
    check_every_box(&w, "ABC-7");
    w.open(pr);
    w.tracker
        .fail_writes_starting_with("status ABC-7 In Review");
    w.tick(false);
    assert!(
        !w.github_writes().iter().any(|l| l.starts_with("merge ")),
        "{:?}",
        w.github_writes()
    );
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::InProgress)
    );
}

/// GitHub reports `SUCCESS` next to a status still `IN_PROGRESS` (hung
/// post-job steps): the conclusion wins and the PR is merged (ASDLC-CPSK).
#[test]
fn a_required_check_that_succeeded_while_still_in_progress_merges() {
    let w = World::new();
    let mut pr = in_review(&w, 7);
    check_every_box(&w, "ABC-7");
    let angle = children_of(&w, "ABC-7")
        .into_iter()
        .find(|c| c.title.starts_with("Maintainability"))
        .unwrap();
    // Its agent closes it once its review is published (ASDLC-WMTX).
    w.tracker.moved_by_someone(&angle.key, Status::Done);
    pr.checks[0].status = Some("IN_PROGRESS".into());
    pr.reviews = vec![
        review(
            "angle-agent",
            "COMMENTED",
            &pr.head_sha,
            &format!("Reviewed for {}.", angle.key),
        ),
        review("coordinator-login", "APPROVED", &pr.head_sha, "LGTM"),
    ];
    w.open(pr);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(
        w.github_writes()
            .contains(&"merge example-org/acme#7 at head-7 squash".to_string()),
        "{:?}",
        w.github_writes()
    );
}

/// A wait on a running check names it, so a stuck PR is diagnosed without
/// GitHub's API.
#[test]
fn a_wait_on_a_running_check_names_it() {
    let w = World::new();
    let mut pr = in_review(&w, 7);
    check_every_box(&w, "ABC-7");
    pr.checks[0].status = Some("IN_PROGRESS".into());
    pr.checks[0].conclusion = None;
    w.open(pr);
    let (report, _) = w.tick(false);
    assert!(
        format!("{report:?}").contains("checks are still running at head-7: `required-check`"),
        "{report:?}"
    );
}

#[test]
fn an_approval_on_an_older_head_or_an_open_thread_does_not_merge() {
    let w = World::new();
    let mut pr = in_review(&w, 7);
    pr.reviews = vec![review("coordinator-login", "APPROVED", "older", "ok")];
    w.open(pr.clone());
    w.tick(false);
    pr.reviews = vec![review("coordinator-login", "APPROVED", &pr.head_sha, "ok")];
    pr.threads = vec![ReviewThread {
        resolved: false,
        outdated: false,
        path: None,
    }];
    w.open(pr);
    w.tick(false);
    assert!(!w.github_writes().iter().any(|l| l.starts_with("merge")));
}

#[test]
fn changes_requested_send_the_ticket_back_without_a_loop() {
    let w = World::new();
    let mut pr = in_review(&w, 7);
    pr.reviews = vec![review(
        "coordinator-login",
        "CHANGES_REQUESTED",
        &pr.head_sha,
        "redo",
    )];
    w.open(pr.clone());
    w.tick(false);
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::InProgress)
    );
    w.tick(false);
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::InProgress),
        "not back in review while the request stands on this head"
    );
    // The implementer pushes: a new head opens a new round.
    pr.head_sha = "head-7b".into();
    w.open(pr);
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::InReview));
}

#[test]
fn every_green_pr_is_merged_in_one_tick() {
    let mut w = World::new();
    w.config.review.require_up_to_date = false;
    let mut prs = Vec::new();
    for n in [7, 8] {
        prs.push(in_review(&w, n));
    }
    for pr in prs {
        w.open(approved(&w, pr));
    }
    w.tick(false);
    let merges: Vec<String> = w
        .github_writes()
        .into_iter()
        .filter(|l| l.starts_with("merge"))
        .collect();
    assert_eq!(
        merges,
        vec![
            "merge example-org/acme#7 at head-7 squash",
            "merge example-org/acme#8 at head-8 squash"
        ]
    );
    w.tick(false);
    assert!(
        w.github_writes()
            .contains(&"merge example-org/acme#8 at head-8 squash".to_string())
    );
}

// ---- spec 07: fail closed, dry run, sweep ----

#[test]
fn an_unreadable_pr_list_writes_nothing_and_says_so() {
    let w = World::new();
    w.github.state.borrow_mut().open_pulls.insert(
        repo(),
        Err(crate::github::ReadError::unreadable("open PRs", "HTTP 502")),
    );
    let (report, log) = w.tick(false);
    assert!(!report.ok());
    assert!(log.entries().is_empty());
    assert!(w.github_writes().is_empty() && w.tracker.writes().is_empty());
}

#[test]
fn a_dry_run_reads_everything_and_writes_nothing() {
    let w = World::new();
    let pr = green(pull_request(7));
    w.ticket("ABC-1", Status::InProgress, &pr);
    w.open(pr);
    let intents = crate::dry::Intents::default();
    let gh = crate::dry::DryGitHub {
        inner: &w.github,
        intents: &intents,
    };
    let tr = crate::dry::DryTracker {
        inner: &w.tracker,
        intents: &intents,
    };
    let sig = crate::dry::DrySignal { intents: &intents };
    let t = Tick {
        config: &w.config,
        repo: repo(),
        github: &gh,
        tracker: &tr,
        signal: &sig,
        github_login: bot("spl-asdlc"),
        now: crate::github::Timestamp::parse("2026-10-05T12:00:00Z").unwrap(),
        deadline: None,
        dry_run: true,
        method_texts: Default::default(),
        low_quota: false,
        forbidden_words: Vec::new(),
    };
    let mut log = ActionLog::in_memory();
    run(&t, &mut log);
    assert!(w.tracker.writes().is_empty() && w.github_writes().is_empty());
    assert!(!log.entries().is_empty());
    assert!(log.entries().iter().all(|e| e.outcome == Outcome::WouldDo));
    assert!(
        intents
            .lines()
            .contains(&"tracker: ABC-1 → In Review".to_string())
    );
}

#[test]
fn a_pr_merged_outside_the_bridge_is_swept_once() {
    let w = World::new();
    let mut pr = pull_request(9);
    pr.state = PrState::Merged;
    pr.merged_at = crate::github::Timestamp::parse("2026-10-05T10:00:00Z");
    pr.merged_by = Some(Actor {
        login: "someone-login".into(),
        is_bot: false,
    });
    w.ticket("ABC-9", Status::InReview, &pr);
    check_every_box(&w, "ABC-9");
    w.github
        .state
        .borrow_mut()
        .merged_pulls
        .insert(repo(), Ok(vec![pr]));
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-9").state.status, Some(Status::ToDeploy));
    let after = w.tracker.writes().len();
    w.tick(false);
    assert_eq!(w.tracker.writes().len(), after, "once");
}

/// A PR merged outside the bridge into `base`, for ABC-9 at In Review with
/// every box checked, then swept by one tick.
fn swept_merge_into(base: &str) -> World {
    let w = World::new();
    let mut pr = pull_request(9);
    pr.state = PrState::Merged;
    pr.base_ref = base.into();
    pr.merged_at = crate::github::Timestamp::parse("2026-10-05T10:00:00Z");
    pr.merged_by = Some(Actor {
        login: "someone-login".into(),
        is_bot: false,
    });
    w.ticket("ABC-9", Status::InReview, &pr);
    check_every_box(&w, "ABC-9");
    w.github
        .state
        .borrow_mut()
        .merged_pulls
        .insert(repo(), Ok(vec![pr]));
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    w
}

#[test]
fn a_pr_merged_into_a_branch_no_review_guards_moves_no_ticket_and_leaves_no_merge_record() {
    // An agent with push merges a PR named after the ticket into a branch it
    // created: no review saw it, so it counts for nothing (spec 04 §10).
    let w = swept_merge_into("scratch-x");
    assert_eq!(w.tracker.item("ABC-9").state.status, Some(Status::InReview));
    let comments = w.tracker.comments("ABC-9").unwrap();
    assert!(
        comments
            .iter()
            .all(|c| !c.body.lines().any(|l| l.starts_with("merged_pr: "))),
        "no merge record: {comments:?}"
    );
}

#[test]
fn the_merge_record_names_the_default_or_release_branch_the_pr_was_merged_into() {
    for base in ["main", "release/2026-10-05-10-00-utc"] {
        let w = swept_merge_into(base);
        assert_eq!(
            w.tracker.item("ABC-9").state.status,
            Some(Status::ToDeploy),
            "{base}"
        );
        let comments = w.tracker.comments("ABC-9").unwrap();
        let record = comments
            .iter()
            .find(|c| c.body.lines().any(|l| l.starts_with("merged_pr: ")))
            .unwrap_or_else(|| panic!("a merge record for {base}: {comments:?}"));
        assert!(
            record
                .body
                .lines()
                .any(|l| l == format!("merged_into: {base}")),
            "{}",
            record.body
        );
    }
}

#[test]
fn a_task_named_by_a_pr_merged_outside_the_bridge_is_made_a_ticket_then_swept() {
    // ASDLC-JA74: To Deploy is a ticket's status, never a task's.
    let w = World::new();
    let mut pr = pull_request(9);
    pr.state = PrState::Merged;
    pr.merged_at = crate::github::Timestamp::parse("2026-10-05T10:00:00Z");
    pr.merged_by = Some(Actor {
        login: "someone-login".into(),
        is_bot: false,
    });
    w.ticket("ABC-9", Status::InProgress, &pr);
    w.tracker.set_kind("ABC-9", ItemKind::Task);
    check_every_box(&w, "ABC-9");
    w.github
        .state
        .borrow_mut()
        .merged_pulls
        .insert(repo(), Ok(vec![pr]));
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(w.tracker.kind("ABC-9"), ItemKind::Ticket);
    assert_eq!(w.tracker.item("ABC-9").state.status, Some(Status::ToDeploy));
    let after = w.tracker.writes().len();
    w.tick(false);
    assert_eq!(w.tracker.writes().len(), after, "once");
}

#[test]
fn a_merge_is_swept_even_when_an_agent_mangled_the_consolidation_items_marker() {
    let w = World::new();
    let pr = in_review(&w, 9);
    check_every_box(&w, "ABC-9");
    let (consolidation, _) = round_keys(&w, "ABC-9", &pr);
    // An agent ticking a box rewrote the marker the tracker shows as
    // visible text: only its place under the ticket, linked to the same PR,
    // says what the item is.
    let mangled = w
        .tracker
        .item(&consolidation)
        .description
        .replace("spl-asdlc:", "spl-asdlc\\:");
    crate::tracker::Tracker::update_description(&w.tracker, &consolidation, &mangled).unwrap();
    let mut merged = pr.clone();
    merged.state = PrState::Merged;
    merged.merged_at = crate::github::Timestamp::parse("2026-10-05T10:00:00Z");
    {
        let mut s = w.github.state.borrow_mut();
        if let Some(Ok(list)) = s.open_pulls.get_mut(&repo()) {
            list.retain(|p| p.number != pr.number);
        }
        s.merged_pulls.insert(repo(), Ok(vec![merged]));
    }
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(w.tracker.item("ABC-9").state.status, Some(Status::ToDeploy));
    assert_eq!(
        w.tracker.item(&consolidation).state.status,
        Some(Status::Ready),
        "never promoted as if it were the ticket"
    );
}

#[test]
fn a_ticket_the_closure_sent_back_is_not_swept_forward_again() {
    let w = World::new();
    let mut pr = pull_request(9);
    pr.state = PrState::Merged;
    pr.merged_at = crate::github::Timestamp::parse("2026-10-05T10:00:00Z");
    w.ticket("ABC-9", Status::InProgress, &pr);
    crate::tracker::Tracker::comment(
        &w.tracker,
        "ABC-9",
        &texts::merged_comment(
            &pr.url,
            "main",
            &texts::MergedBy::Bridge {
                approved_by: None,
                up_to_date: false,
            },
            "To Deploy",
            "the closure",
        ),
    )
    .unwrap();
    w.github
        .state
        .borrow_mut()
        .merged_pulls
        .insert(repo(), Ok(vec![pr]));
    crate::tracker::Tracker::update_description(&w.tracker, "ABC-9", COMPLETE).unwrap();
    let before = w.tracker.writes().len();
    w.tick(false);
    assert_eq!(w.tracker.writes().len(), before);
}

/// The login GitHub shows for an App.
fn bot(slug: &str) -> String {
    format!("{slug}[bot]")
}

// ---- regressions from the lot 6-7 review ----

#[test]
fn a_status_write_that_fails_after_the_merge_is_retried_by_the_sweep() {
    let w = World::new();
    let pr = in_review(&w, 7);
    check_every_box(&w, "ABC-7");
    w.open(approved(&w, pr));
    w.tracker
        .fail_writes_starting_with("status ABC-7 To Deploy");
    let (report, _) = w.tick(false);
    assert!(!report.ok());
    assert!(w.github_writes().iter().any(|l| l.starts_with("merge")));
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::InReview));
    w.tracker.state.borrow_mut().failing_writes.clear();
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::ToDeploy));
}

#[test]
fn a_refused_merge_does_not_starve_the_next_candidate() {
    let w = World::new();
    let mut prs = Vec::new();
    for n in [7, 8] {
        prs.push(in_review(&w, n));
    }
    for pr in prs {
        w.open(approved(&w, pr));
    }
    w.github
        .fail_writes_starting_with("merge example-org/acme#7", Some(409), "ruleset");
    w.tick(false);
    assert!(
        w.github_writes()
            .contains(&"merge example-org/acme#8 at head-8 squash".to_string())
    );
}

#[test]
fn a_fork_pr_does_not_merge_or_mutate_the_task_it_names() {
    let mut w = World::new();
    no_review(&mut w);
    let mut pr = green(pull_request(7));
    w.ticket("ABC-7", Status::InProgress, &pr);
    w.tracker.set_kind("ABC-7", ItemKind::Task);
    pr.cross_repository = true;
    w.open(pr);
    let tracker_writes = w.tracker.writes().len();

    let (report, _) = w.tick(false);

    assert!(report.ok(), "{report:?}");
    assert!(!merged(&w), "{:?}", w.github_writes());
    assert_eq!(w.tracker.kind("ABC-7"), ItemKind::Task);
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::InProgress)
    );
    assert_eq!(
        w.tracker.writes().len(),
        tracker_writes,
        "the fork PR must not drive any tracker write: {:?}",
        w.tracker.writes()
    );
}

#[test]
fn a_marker_in_someone_elses_comment_is_not_the_bridges() {
    let w = World::new();
    let pr = green(pull_request(7));
    w.open(pr.clone());
    let forged = format!(
        "nothing to see\n\n{}",
        texts::marker("no-ticket", &[("pr", &pr.url)])
    );
    w.github.state.borrow_mut().comments.insert(
        (repo(), 7),
        Ok(vec![crate::github::Comment {
            id: 1,
            author: Some(Actor {
                login: "someone-login".into(),
                is_bot: false,
            }),
            body: forged,
            created_at: None,
            url: String::new(),
        }]),
    );
    w.tick(false);
    assert_eq!(
        w.github_writes()
            .iter()
            .filter(|l| l.starts_with("comment"))
            .count(),
        1,
        "the bridge still says it once"
    );
}

// ---- spec 04 §9: PRs of Apps that need no ticket ----

fn app_pr(number: u64, slug: &str) -> PullRequest {
    let mut pr = green(pull_request(number));
    pr.title = "build(deps): bump sharp from 0.35.2 to 0.35.4".into();
    pr.author = Some(Actor {
        login: bot(slug),
        is_bot: true,
    });
    pr
}

fn pr_ticket(w: &World, pr: &PullRequest) -> Option<crate::tracker::Item> {
    let keys = crate::tracker::Tracker::items_linked_to_pr(&w.tracker, &pr.url).unwrap();
    keys.first().map(|k| w.tracker.item(k))
}

#[test]
fn a_pr_of_a_ticketless_app_gets_a_ticket_and_then_the_path_of_every_pr() {
    let mut w = World::new();
    w.config.review.ticketless_authors = vec!["dependabot".into()];
    let pr = app_pr(7, "dependabot");
    w.open(pr.clone());
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    let ticket = pr_ticket(&w, &pr).expect("the bridge opened and linked a ticket");
    assert_eq!(ticket.state.status, Some(Status::Ready));
    assert!(ticket.labels.contains(&"ticketless-pr".to_string()));
    assert!(ticket.title.contains("PR #7"), "{}", ticket.title);
    assert!(
        crate::method::contract::missing_from_contract(&ticket.description).is_empty()
            && !crate::method::contract::declares_nothing(&ticket.description),
        "its contract is complete: {}",
        ticket.description
    );
    assert!(
        !w.github_writes().iter().any(|l| l.starts_with("comment")),
        "no 'no ticket' comment: {:?}",
        w.github_writes()
    );

    // The next tick takes it like any ticketed PR: the review round opens.
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(
        w.tracker.item(&ticket.key).state.status,
        Some(Status::InReview)
    );
    assert!(!children_of(&w, &ticket.key).is_empty());
    let opened = w
        .tracker
        .writes()
        .iter()
        .filter(|l| l.starts_with("create PR #7"))
        .count();
    assert_eq!(opened, 1, "{:?}", w.tracker.writes());
}

#[test]
fn a_ticket_opened_before_whose_link_was_lost_is_linked_again_not_opened_twice() {
    let mut w = World::new();
    w.config.review.ticketless_authors = vec!["dependabot".into()];
    let pr = app_pr(7, "dependabot");
    let (title, description) = texts::pr_ticket(7, &pr.title, &bot("dependabot"), &pr.url);
    w.tracker.seed(
        "ABC-9",
        &title,
        &description,
        Status::Ready,
        &["ticketless-pr"],
    );
    w.open(pr.clone());
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(pr_ticket(&w, &pr).map(|i| i.key), Some("ABC-9".to_string()));
    assert!(
        !w.tracker.writes().iter().any(|l| l.starts_with("create")),
        "{:?}",
        w.tracker.writes()
    );
}

#[test]
fn a_ticket_whose_link_and_marker_were_lost_is_found_by_its_comment_not_opened_twice() {
    let mut w = World::new();
    w.config.review.ticketless_authors = vec!["dependabot".into()];
    let pr = app_pr(7, "dependabot");
    let marker = texts::pr_ticket_marker(&pr.url);
    let (title, description) = texts::pr_ticket(7, &pr.title, &bot("dependabot"), &pr.url);
    // An agent rewrote its description without the marker line; the bridge's
    // identity comment stays.
    let edited: String = description.lines().skip(1).collect::<Vec<_>>().join("\n");
    assert!(!texts::has_marker(&edited, &marker));
    w.tracker
        .seed("ABC-9", &title, &edited, Status::Ready, &["ticketless-pr"]);
    w.tracker
        .comment("ABC-9", &texts::identity_comment(&marker))
        .unwrap();
    w.open(pr.clone());
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(pr_ticket(&w, &pr).map(|i| i.key), Some("ABC-9".to_string()));
    assert!(
        !w.tracker.writes().iter().any(|l| l.starts_with("create")),
        "{:?}",
        w.tracker.writes()
    );
    assert!(texts::has_marker(
        &w.tracker.item("ABC-9").description,
        &marker
    ));
    let restored = w
        .tracker
        .writes()
        .iter()
        .filter(|l| l.as_str() == "describe ABC-9")
        .count();
    assert_eq!(restored, 1, "written back once: {:?}", w.tracker.writes());
}

#[test]
fn only_the_listed_apps_skip_the_ticket_and_never_a_human_with_their_login() {
    let mut w = World::new();
    w.config.review.ticketless_authors = vec!["dependabot".into()];
    w.open(app_pr(7, "renovate"));
    let mut human = app_pr(8, "dependabot");
    human.author = Some(Actor {
        login: "dependabot".into(),
        is_bot: false,
    });
    w.open(human);
    w.tick(false);
    assert!(w.tracker.writes().is_empty(), "{:?}", w.tracker.writes());
    let comments = w
        .github_writes()
        .into_iter()
        .filter(|l| l.starts_with("comment"))
        .count();
    assert_eq!(comments, 2, "both are told they need a ticket");
}

// ---- ASDLC-385C: who receives the tickets of the Apps' PRs ----

/// A project whose Apps' PRs go to `automation.assignee`, and to
/// `automation.workflow_assignee` when they change a workflow file.
fn automated(workflow_owner: Option<&str>) -> World {
    let mut w = World::new();
    w.config.review.ticketless_authors = vec!["dependabot".into()];
    w.config.automation.assignee = Some("automation-owner".into());
    w.config.automation.workflow_assignee = workflow_owner.map(str::to_string);
    let mut s = w.tracker.state.borrow_mut();
    s.users.push(person("automation-owner"));
    s.users.push(person("workflow-owner"));
    drop(s);
    w
}

fn assignee_of(w: &World, key: &str) -> Option<String> {
    w.tracker.item(key).assignee.map(|u| u.name)
}

/// Green, with no review angle: the ticket the bridge opens is In Review at
/// once, never served as work, and the next tick merges the PR and records
/// the merge on it.
#[test]
fn a_green_app_pr_with_no_review_angle_merges_on_its_own() {
    let mut w = automated(None);
    no_review(&mut w);
    let pr = app_pr(7, "dependabot");
    w.open(pr.clone());
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    let ticket = pr_ticket(&w, &pr).expect("the bridge opened and linked a ticket");
    assert_eq!(ticket.state.status, Some(Status::InReview));
    assert_eq!(
        assignee_of(&w, &ticket.key).as_deref(),
        Some("automation-owner")
    );
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(merged(&w), "{:?}", w.github_writes());
    assert_eq!(
        w.tracker.item(&ticket.key).state.status,
        Some(Status::ToDeploy)
    );
    assert!(
        w.tracker
            .comments(&ticket.key)
            .unwrap()
            .iter()
            .any(|c| c.body.contains(&format!("merged_pr: {}", pr.url))),
        "the merge is recorded on the ticket"
    );
}

/// Red: the ticket goes back to In Progress, to the participant of the
/// setting, never to no one.
#[test]
fn a_red_app_pr_goes_to_the_automation_owner() {
    let mut w = automated(None);
    no_review(&mut w);
    let mut pr = app_pr(7, "dependabot");
    pr.checks[0].conclusion = Some("FAILURE".into());
    w.open(pr.clone());
    base_for_red(&w, "head-7", crate::github::CompareStatus::Ahead);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    let ticket = pr_ticket(&w, &pr).expect("the bridge opened and linked a ticket");
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(!merged(&w));
    let item = w.tracker.item(&ticket.key);
    assert_eq!(item.state.status, Some(Status::InProgress));
    assert_eq!(
        item.assignee.map(|u| u.name).as_deref(),
        Some("automation-owner")
    );
}

/// A review angle applies: the round opens on the ticket, which keeps the
/// participant of the setting.
#[test]
fn an_app_pr_that_needs_a_review_keeps_the_automation_owner() {
    let w = automated(None);
    let pr = app_pr(7, "dependabot");
    w.open(pr.clone());
    w.tick(false);
    let ticket = pr_ticket(&w, &pr).expect("the bridge opened and linked a ticket");
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(!merged(&w));
    assert!(!children_of(&w, &ticket.key).is_empty(), "the round opens");
    let item = w.tracker.item(&ticket.key);
    assert_eq!(item.state.status, Some(Status::InReview));
    assert_eq!(
        item.assignee.map(|u| u.name).as_deref(),
        Some("automation-owner")
    );
}

/// A PR that changes a workflow file goes to `automation.workflow_assignee`;
/// without that key, to `automation.assignee`.
#[test]
fn an_app_pr_that_changes_a_workflow_goes_to_the_workflow_owner() {
    for (workflow_owner, expected) in [
        (Some("workflow-owner"), "workflow-owner"),
        (None, "automation-owner"),
    ] {
        let w = automated(workflow_owner);
        let pr = app_pr(7, "dependabot");
        w.open(pr.clone());
        w.github.state.borrow_mut().pull_files.insert(
            (repo(), 7),
            Ok(vec![
                "package.json".into(),
                ".github/workflows/ci.yml".into(),
            ]),
        );
        let (report, _) = w.tick(false);
        assert!(report.ok(), "{report:?}");
        let ticket = pr_ticket(&w, &pr).expect("the bridge opened and linked a ticket");
        assert_eq!(
            assignee_of(&w, &ticket.key).as_deref(),
            Some(expected),
            "{workflow_owner:?}"
        );
    }
    // No workflow file: the general owner, even with the workflow key set.
    let w = automated(Some("workflow-owner"));
    let pr = app_pr(7, "dependabot");
    w.open(pr.clone());
    w.tick(false);
    let ticket = pr_ticket(&w, &pr).unwrap();
    assert_eq!(
        assignee_of(&w, &ticket.key).as_deref(),
        Some("automation-owner")
    );
}

/// The PR's files cannot be read while the workflow key needs them: no
/// ticket yet, never one with a guessed owner; the next tick retries.
#[test]
fn an_app_pr_whose_files_cannot_be_read_waits_for_them() {
    let w = automated(Some("workflow-owner"));
    let pr = app_pr(7, "dependabot");
    w.open(pr.clone());
    w.github.state.borrow_mut().pull_files.insert(
        (repo(), 7),
        Err(crate::github::ReadError::Unreadable {
            what: "files".into(),
            status: Some(502),
            detail: "down".into(),
        }),
    );
    let (report, _) = w.tick(false);
    assert!(!report.ok(), "reported: {report:?}");
    assert!(pr_ticket(&w, &pr).is_none());
}

/// Without the setting, today's behaviour: Ready and unassigned.
#[test]
fn without_the_setting_an_app_pr_ticket_stays_ready_and_unassigned() {
    let mut w = World::new();
    w.config.review.ticketless_authors = vec!["dependabot".into()];
    let pr = app_pr(7, "dependabot");
    w.open(pr.clone());
    w.tick(false);
    let ticket = pr_ticket(&w, &pr).unwrap();
    assert_eq!(ticket.state.status, Some(Status::Ready));
    assert_eq!(ticket.assignee, None);
}

#[test]
fn a_ticketless_pr_closed_without_merge_cancels_its_ticket_and_sub_items() {
    let mut w = World::new();
    w.config.review.ticketless_authors = vec!["dependabot".into()];
    let pr = app_pr(7, "dependabot");
    w.open(pr.clone());
    w.tick(false);
    w.tick(false);
    let ticket = pr_ticket(&w, &pr).unwrap();
    assert_eq!(ticket.state.status, Some(Status::InReview));
    // Dependabot supersedes it: closed, not merged.
    {
        let mut s = w.github.state.borrow_mut();
        if let Some(Ok(list)) = s.open_pulls.get_mut(&repo()) {
            list.clear();
        }
        let mut closed = pr.clone();
        closed.state = PrState::Closed;
        s.closed_pulls.insert(repo(), Ok(vec![closed]));
    }
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(
        w.tracker.item(&ticket.key).state.status,
        Some(Status::Canceled)
    );
    for child in children_of(&w, &ticket.key) {
        assert_eq!(child.state.status, Some(Status::Canceled), "{}", child.key);
    }
    // Reopened: it stays on its canceled ticket until a person reopens it;
    // the bridge neither revives it nor opens a second one.
    {
        let mut s = w.github.state.borrow_mut();
        s.closed_pulls.insert(repo(), Ok(Vec::new()));
    }
    w.open(pr.clone());
    let before = w.tracker.writes().len();
    w.tick(false);
    assert_eq!(
        w.tracker.writes().len(),
        before,
        "{:?}",
        &w.tracker.writes()[before..]
    );
}

#[test]
fn two_open_tickets_for_one_ticketless_pr_open_none_and_say_so() {
    let mut w = World::new();
    w.config.review.ticketless_authors = vec!["dependabot".into()];
    let pr = app_pr(7, "dependabot");
    let (title, description) = texts::pr_ticket(7, &pr.title, &bot("dependabot"), &pr.url);
    for key in ["ABC-8", "ABC-9"] {
        w.tracker
            .seed(key, &title, &description, Status::Ready, &["ticketless-pr"]);
    }
    w.open(pr.clone());
    let (report, _) = w.tick(false);
    assert!(
        report.failures.iter().any(|f| f.contains("ABC-8, ABC-9")),
        "{report:?}"
    );
    assert!(w.tracker.writes().is_empty(), "{:?}", w.tracker.writes());
}

// ---- spec 04 §10: a ticket and its PRs (BR-ASDLC-007, BR-ASDLC-008) ----

/// Every angle of the PR's round has submitted its review, then the
/// coordinator approves at the head (BR-ASDLC-018).
fn approved(w: &World, mut pr: PullRequest) -> PullRequest {
    pr.reviews = angle_reviews(w, &pr);
    pr.reviews
        .push(review("coordinator-login", "APPROVED", &pr.head_sha, "ok"));
    pr
}

/// A submitted review naming each angle sub-item linked to the PR, each
/// sub-item then closed by its agent, as its protocol says (ASDLC-WMTX).
fn angle_reviews(w: &World, pr: &PullRequest) -> Vec<Review> {
    crate::tracker::Tracker::items_linked_to_pr(&w.tracker, &pr.url)
        .unwrap()
        .into_iter()
        .filter(|k| {
            let item = w.tracker.item(k);
            matches!(
                texts::bridge_item(&item.description, item.parent.as_deref()),
                Some(BridgeItem::Angle { .. })
            )
        })
        .map(|k| {
            if !w.tracker.item(&k).state.is_resolved() {
                w.tracker.moved_by_someone(&k, Status::Done);
            }
            review(
                "angle-agent",
                "COMMENTED",
                &pr.head_sha,
                &format!("Reviewed for {k}."),
            )
        })
        .collect()
}

/// The items of the review rounds of a PR, on its ticket.
fn round(w: &World, ticket: &str, pr: &PullRequest) -> Vec<crate::tracker::Item> {
    let items: Vec<_> = children_of(w, ticket)
        .into_iter()
        .filter(|c| merge::round_of(c, &pr.url))
        .collect();
    assert!(!items.is_empty(), "{} has a round on {ticket}", pr.url);
    items
}

fn all_in(items: &[crate::tracker::Item], status: Status) -> bool {
    items.iter().all(|i| i.state.status == Some(status))
}

/// A second tick on unchanged facts writes nothing, anywhere, but the
/// action log's note of why a PR waits when that is new; a third, nothing
/// at all.
fn quiet(w: &World) {
    let before = (w.tracker.writes().len(), w.github_writes().len());
    let (report, log) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(
        log.entries().iter().all(|e| e.outcome == Outcome::Waiting),
        "{:?}",
        log.entries()
    );
    let (report, log) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(log.entries().is_empty(), "{:?}", log.entries());
    assert_eq!(
        (w.tracker.writes().len(), w.github_writes().len()),
        before,
        "{:?}",
        &w.tracker.writes()[before.0..]
    );
}

fn merge_comment(w: &World, ticket: &str, pr: &PullRequest) -> String {
    crate::tracker::Tracker::comments(&w.tracker, ticket)
        .unwrap()
        .into_iter()
        .find(|c| c.body.contains(&format!("merged_pr: {}", pr.url)))
        .expect("the merge is recorded")
        .body
}

fn close_unmerged(w: &World, pr: &PullRequest) {
    let mut s = w.github.state.borrow_mut();
    if let Some(Ok(list)) = s.open_pulls.get_mut(&repo()) {
        list.retain(|p| p.number != pr.number);
    }
    let mut closed = pr.clone();
    closed.state = PrState::Closed;
    s.closed_pulls.insert(repo(), Ok(vec![closed]));
}

#[test]
fn a_ready_pr_with_a_box_reopened_during_review_returns_to_work() {
    let w = World::new();
    let pr = in_review(&w, 7);
    crate::tracker::Tracker::update_description(&w.tracker, "ABC-7", COMPLETE).unwrap();
    w.open(approved(&w, pr));
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(!merged(&w));
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::InProgress)
    );
    quiet(&w);
}

#[test]
fn a_merge_with_every_box_checked_goes_to_deploy_once() {
    let w = World::new();
    let pr = in_review(&w, 7);
    check_every_box(&w, "ABC-7");
    w.open(approved(&w, pr.clone()));
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::ToDeploy));
    let comment = merge_comment(&w, "ABC-7", &pr);
    assert!(comment.contains("state: To Deploy"));
    assert!(
        comment.starts_with(&format!(
            "{} was green, approved by `coordinator-login` and up to date with `main`, so the bridge merged it.",
            pr.url
        )),
        "{comment}"
    );
    quiet(&w);
}

#[test]
fn the_merge_comment_says_up_to_date_only_when_the_project_requires_it() {
    let mut w = World::new();
    w.config.review.require_up_to_date = false;
    let pr = in_review(&w, 7);
    check_every_box(&w, "ABC-7");
    w.open(approved(&w, pr.clone()));
    w.tick(false);
    let comment = merge_comment(&w, "ABC-7", &pr);
    assert!(
        comment.starts_with(&format!(
            "{} was green and approved by `coordinator-login`, so the bridge merged it.",
            pr.url
        )),
        "{comment}"
    );
    assert!(!comment.contains("up to date"), "{comment}");
}

// ---- nothing to deploy (`tracker.no_deploy_label`) ----

#[test]
fn a_merge_of_a_ticket_with_nothing_to_deploy_is_done_once() {
    let w = World::new();
    let pr = in_review(&w, 7);
    check_every_box(&w, "ABC-7");
    crate::tracker::Tracker::add_label(&w.tracker, "ABC-7", "no-deploy").unwrap();
    w.open(approved(&w, pr.clone()));
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(w.github_writes().iter().any(|l| l.starts_with("merge")));
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::Done),
        "nothing to deploy: the merge delivered it"
    );
    let comment = merge_comment(&w, "ABC-7", &pr);
    assert!(comment.contains("state: Done"), "{comment}");
    quiet(&w);
}

#[test]
fn a_ticket_with_nothing_to_deploy_and_a_box_open_goes_back_to_work() {
    let w = World::new();
    let pr = in_review(&w, 7);
    crate::tracker::Tracker::add_label(&w.tracker, "ABC-7", "no-deploy").unwrap();
    crate::tracker::Tracker::update_description(&w.tracker, "ABC-7", COMPLETE).unwrap();
    w.open(approved(&w, pr));
    w.tick(false);
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::InProgress),
        "every box ticked first"
    );
}

#[test]
fn a_ticket_with_nothing_to_deploy_merged_outside_the_bridge_is_swept_to_done_once() {
    let mut w = World::new();
    w.config.tracker.no_deploy_label = "docs-only".into();
    let mut pr = pull_request(9);
    pr.state = PrState::Merged;
    pr.merged_at = crate::github::Timestamp::parse("2026-10-05T10:00:00Z");
    w.ticket("ABC-9", Status::InReview, &pr);
    check_every_box(&w, "ABC-9");
    crate::tracker::Tracker::add_label(&w.tracker, "ABC-9", "docs-only").unwrap();
    w.github
        .state
        .borrow_mut()
        .merged_pulls
        .insert(repo(), Ok(vec![pr]));
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-9").state.status, Some(Status::Done));
    let after = w.tracker.writes().len();
    w.tick(false);
    assert_eq!(w.tracker.writes().len(), after, "once");
}

#[test]
fn a_rounds_items_close_when_its_pr_merges_to_deploy() {
    let w = World::new();
    let pr = in_review(&w, 7);
    assert!(all_in(&round(&w, "ABC-7", &pr), Status::Ready));
    w.open(approved(&w, pr.clone()));
    w.tick(false);
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::ToDeploy),
        "the completed ticket waits for deployment"
    );
    assert!(
        all_in(&round(&w, "ABC-7", &pr), Status::Done),
        "the angle sub-items and the consolidation item close with their PR"
    );
    quiet(&w);
}

#[test]
fn a_prs_round_items_are_tasks_that_block_and_close_as_before() {
    // ASDLC-TDXM: a review step is work, not a piece of the product.
    let w = World::new();
    let pr = in_review(&w, 7);
    let (consolidation, mut angles) = round_keys(&w, "ABC-7", &pr);
    angles.sort();
    for key in angles.iter().chain([&consolidation]) {
        assert_eq!(w.tracker.kind(key), ItemKind::Task, "{key}");
    }
    assert_eq!(w.tracker.kind("ABC-7"), ItemKind::Ticket);
    assert_eq!(blockers(&w, &consolidation), angles);
    w.open(approved(&w, pr.clone()));
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::ToDeploy));
    assert!(all_in(&round(&w, "ABC-7", &pr), Status::Done));
    quiet(&w);
}

/// ASDLC-WMTX: a submitted review no longer closes its angle sub-item:
/// its agent does, so the bridge leaves it open and the approval waits.
#[test]
fn a_submitted_review_leaves_its_angle_item_to_its_agent() {
    let w = World::new();
    let mut pr = in_review(&w, 7);
    check_every_box(&w, "ABC-7");
    let (_, angles) = round_keys(&w, "ABC-7", &pr);
    pr.reviews = angles
        .iter()
        .map(|k| {
            review(
                "angle-agent",
                "COMMENTED",
                &pr.head_sha,
                &format!("Reviewed for {k}."),
            )
        })
        .collect();
    pr.reviews
        .push(review("coordinator-login", "APPROVED", &pr.head_sha, "ok"));
    w.open(pr.clone());
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    for key in &angles {
        assert_eq!(
            w.tracker.item(key).state.status,
            Some(Status::Ready),
            "{key}"
        );
    }
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::InReview));
    assert!(
        !w.github_writes().iter().any(|x| x.starts_with("merge ")),
        "{:?}",
        w.github_writes()
    );
    // Its agent closes it: the approval counts and the PR merges.
    for key in &angles {
        w.tracker.moved_by_someone(key, Status::Done);
    }
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::ToDeploy));
}

/// ASDLC-WMTX: the coordinator closes its consolidation task once its
/// review is submitted; a PR still waiting on an approval at its head
/// serves it again, once per head.
#[test]
fn a_closed_consolidation_with_no_approval_at_the_head_is_served_again_once() {
    let w = World::new();
    let mut pr = in_review(&w, 7);
    check_every_box(&w, "ABC-7");
    let (consolidation, _) = round_keys(&w, "ABC-7", &pr);
    pr.reviews = angle_reviews(&w, &pr);
    w.tracker.moved_by_someone(&consolidation, Status::Done);
    w.open(pr.clone());
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(
        w.tracker.item(&consolidation).state.status,
        Some(Status::Ready)
    );
    let said = crate::tracker::Tracker::comments(&w.tracker, &consolidation)
        .unwrap()
        .iter()
        .filter(|c| c.body.contains("waits on a coordinator's approval"))
        .count();
    assert_eq!(said, 1);
    // Closed again with still no approval at this head: not reopened twice.
    w.tracker.moved_by_someone(&consolidation, Status::Done);
    w.tick(false);
    assert_eq!(
        w.tracker.item(&consolidation).state.status,
        Some(Status::Done)
    );
    // Open, it is left to its coordinator.
    w.tracker.moved_by_someone(&consolidation, Status::Ready);
    quiet(&w);
}

// ---- ASDLC-D8CG: a PR several tickets claim holds each ticket once ----

/// The case of ASDLC-WMTX's escape: a ticket In Progress with its ready,
/// green PR, which a second ticket links too, on a tracker with decision
/// requests and no review. No round is opened.
fn claimed_twice() -> (World, PullRequest) {
    let mut w = World::new();
    no_review(&mut w);
    w.tracker.decisions = true;
    let pr = ready_pr(&w);
    w.ticket("ABC-8", Status::InProgress, &pr);
    (w, pr)
}

fn several_requests(w: &World, key: &str) -> Vec<crate::tracker::Decision> {
    w.tracker
        .decisions_of(key)
        .into_iter()
        .filter(|d| d.question.contains("spl-asdlc:several-tickets"))
        .collect()
}

#[test]
fn a_pr_several_tickets_claim_raises_one_decision_request_on_each_ticket() {
    let (w, _) = claimed_twice();
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(!merged(&w));
    assert!(children_of(&w, "ABC-7").is_empty(), "no round is opened");
    for key in ["ABC-7", "ABC-8"] {
        let rs = several_requests(&w, key);
        assert_eq!(rs.len(), 1, "{key}: {rs:?}");
        assert!(rs[0].is_open() && rs[0].by_bridge, "{key}");
        let q = &rs[0].question;
        assert!(q.contains("PR #7"), "{q}");
        assert!(q.contains("(ABC-7, ABC-8)"), "{q}");
        assert!(q.contains("until one link remains"), "{q}");
        // The ticket is left where it is: the open request keeps it out
        // of its agent's next work.
        assert_eq!(
            w.tracker.item(key).state.status,
            Some(Status::InProgress),
            "{key}"
        );
    }
    // Once per PR and per set of tickets: the next ticks write nothing.
    quiet(&w);
    for key in ["ABC-7", "ABC-8"] {
        assert_eq!(several_requests(&w, key).len(), 1, "{key}");
    }
}

#[test]
fn once_one_ticket_remains_its_requests_are_withdrawn_and_the_pr_goes_on() {
    let (w, pr) = claimed_twice();
    w.tick(false);
    w.tracker.unlink("ABC-8", &pr.url);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    for key in ["ABC-7", "ABC-8"] {
        let rs = several_requests(&w, key);
        assert!(rs.len() == 1 && rs[0].withdrawn, "{key}: {rs:?}");
    }
    assert_eq!(
        w.tracker
            .writes()
            .iter()
            .filter(|x| x.starts_with("withdraw decision"))
            .count(),
        2
    );
    assert!(merged(&w), "{:?}", w.github_writes());
}

#[test]
fn a_new_set_of_tickets_withdraws_the_old_request_and_asks_anew() {
    let (w, pr) = claimed_twice();
    w.ticket("ABC-9", Status::Ready, &pr);
    w.tick(false);
    assert_eq!(several_requests(&w, "ABC-9").len(), 1);
    w.tracker.unlink("ABC-9", &pr.url);
    w.tick(false);
    // The ticket the set no longer names is freed too.
    let gone = several_requests(&w, "ABC-9");
    assert!(gone.len() == 1 && gone[0].withdrawn, "{gone:?}");
    for key in ["ABC-7", "ABC-8"] {
        let rs = several_requests(&w, key);
        assert_eq!(rs.len(), 2, "{key}: {rs:?}");
        assert!(rs[0].withdrawn, "{key}");
        assert!(rs[1].is_open() && rs[1].question.contains("(ABC-7, ABC-8)"));
    }
    assert!(!merged(&w));
    quiet(&w);
}

#[test]
fn an_answered_several_tickets_request_is_not_raised_again() {
    let (w, _) = claimed_twice();
    w.tick(false);
    let id = several_requests(&w, "ABC-7")[0].id.clone();
    w.tracker
        .answer_decision("ABC-7", &id, "I will remove the second link");
    quiet(&w);
    assert_eq!(several_requests(&w, "ABC-7").len(), 1);
    assert!(!merged(&w));
}

/// A tracker without decision requests hears of it in one comment on each
/// ticket, not only on the PR.
#[test]
fn a_tracker_without_decisions_says_it_once_on_each_ticket() {
    let (mut w, _) = claimed_twice();
    w.tracker.decisions = false;
    w.tick(false);
    for key in ["ABC-7", "ABC-8"] {
        assert!(several_requests(&w, key).is_empty());
        let said = crate::tracker::Tracker::comments(&w.tracker, key)
            .unwrap()
            .iter()
            .filter(|c| c.by_bridge && c.body.contains("several tickets are linked to it"))
            .count();
        assert_eq!(said, 1, "{key}");
    }
    quiet(&w);
}

#[test]
fn a_rounds_items_are_canceled_when_its_pr_is_closed_unmerged_while_the_ticket_stays_open() {
    let w = World::new();
    let pr = in_review(&w, 7);
    close_unmerged(&w, &pr);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(all_in(&round(&w, "ABC-7", &pr), Status::Canceled));
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::InProgress),
        "no PR in review and a box open: back to work, not canceled"
    );
    let said = crate::tracker::Tracker::comments(&w.tracker, "ABC-7")
        .unwrap()
        .iter()
        .filter(|c| c.body.contains("was closed without merge"))
        .count();
    assert_eq!(said, 1);
    quiet(&w);
}

#[test]
fn a_second_pr_on_a_ticket_past_the_merge_brings_it_back_to_review() {
    let w = World::new();
    let all = COMPLETE.replace("- [ ] it is fast", "- [x] it is fast");
    w.tracker
        .seed("ABC-7", "A ticket", &all, Status::ToDeploy, &[]);
    let pr = green(pull_request(8));
    w.tracker.link("ABC-7", &pr.url);
    w.open(pr.clone());

    // REQ-MERGE-028 under the state rules: back In Review, the PR not
    // operated on this tick.
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::InReview));
    assert!(children_of(&w, "ABC-7").is_empty());

    // The review rule: its round opens and its cycle runs in full.
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(all_in(&round(&w, "ABC-7", &pr), Status::Ready));
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::InReview));
    quiet(&w);

    w.open(approved(&w, pr.clone()));
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::ToDeploy));
    quiet(&w);
}

/// Two PRs of one ticket, both in review.
fn two_in_review(w: &World) -> (PullRequest, PullRequest) {
    let a = green(pull_request(7));
    let b = green(pull_request(8));
    w.ticket("ABC-7", Status::InProgress, &a);
    w.tracker.link("ABC-7", &b.url);
    w.open(a.clone());
    w.open(b.clone());
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::InReview));
    assert!(all_in(&round(w, "ABC-7", &a), Status::Ready));
    assert!(all_in(&round(w, "ABC-7", &b), Status::Ready));
    quiet(w);
    (a, b)
}

#[test]
fn while_another_pr_is_in_review_the_ticket_stays_in_review() {
    let w = World::new();
    let (a, b) = two_in_review(&w);
    w.open(approved(&w, a.clone()));
    w.tick(false);
    assert!(
        w.github_writes()
            .contains(&"merge example-org/acme#7 at head-7 squash".to_string())
    );
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::InReview),
        "the review rule comes before the completeness rule"
    );
    assert!(merge_comment(&w, "ABC-7", &a).contains("state: In Review"));
    assert!(all_in(&round(&w, "ABC-7", &a), Status::Done));
    assert!(
        all_in(&round(&w, "ABC-7", &b), Status::Ready),
        "the other PR's round is its own"
    );
    quiet(&w);

    // The last PR merges: the completeness rule decides.
    w.open(approved(&w, b.clone()));
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::ToDeploy));
    assert!(all_in(&round(&w, "ABC-7", &b), Status::Done));
    quiet(&w);
}

#[test]
fn changes_requested_on_one_pr_wait_while_another_is_in_review() {
    let w = World::new();
    let (a, mut b) = two_in_review(&w);
    b.reviews = vec![review(
        "coordinator-login",
        "CHANGES_REQUESTED",
        &b.head_sha,
        "redo",
    )];
    w.open(b.clone());
    w.tick(false);
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::InReview),
        "PR #7 is still in review"
    );
    quiet(&w);
    // PR #7 merges: PR #8, sent back, is its implementer's.
    w.open(approved(&w, a));
    w.tick(false);
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::InProgress)
    );
    assert!(
        all_in(&round(&w, "ABC-7", &b), Status::Ready),
        "PR #8 is still open: its round stays"
    );
    quiet(&w);
}

#[test]
fn a_pr_closed_unmerged_leaves_the_ticket_in_review_while_another_is_reviewed() {
    let w = World::new();
    let (a, b) = two_in_review(&w);
    close_unmerged(&w, &b);
    w.tick(false);
    assert!(all_in(&round(&w, "ABC-7", &b), Status::Canceled));
    assert!(all_in(&round(&w, "ABC-7", &a), Status::Ready));
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::InReview));
    quiet(&w);
}

#[test]
fn a_pr_whose_round_is_done_but_not_merged_keeps_the_ticket_in_review() {
    // PR #7 finished its round and waits for its merge (an approval, the
    // one-merge slot); PR #8 is closed unmerged. The ticket stays In Review:
    // the pass and the state rules agree, and no tick flips it back and forth.
    let w = World::new();
    let (a, b) = two_in_review(&w);
    for item in round(&w, "ABC-7", &a) {
        crate::tracker::Tracker::set_status(&w.tracker, &item.key, Status::Done, None).unwrap();
    }
    close_unmerged(&w, &b);
    w.tick(false);
    assert!(all_in(&round(&w, "ABC-7", &b), Status::Canceled));
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::InReview));
    quiet(&w);
    quiet(&w);
}

#[test]
fn an_unreadable_ticket_of_another_pr_holds_the_state_after_a_merge() {
    let w = World::new();
    let pr = in_review(&w, 7);
    let other = green(pull_request(9));
    w.tracker
        .seed("ABC-9", "Another", COMPLETE, Status::InProgress, &[]);
    w.tracker.link("ABC-9", &other.url);
    w.open(other);
    w.tracker.make_unreadable("ABC-9");
    w.open(approved(&w, pr.clone()));
    let (report, _) = w.tick(false);
    assert!(
        w.github_writes()
            .iter()
            .any(|l| l.starts_with("merge example-org/acme#7"))
    );
    assert!(!report.ok());
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::InReview),
        "PR #9 may be this ticket's: the state waits (fail closed)"
    );
    // Readable again: the sweep settles it.
    w.tracker.state.borrow_mut().unreadable.clear();
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::ToDeploy));
}

// ---- SID-1008: an App's login, never a person's; why a PR waits ----
//
// Authors are as the bridge reads them: an App in the REST spelling
// (`bot()`), a person bare.

/// Whether the PR merges on one approval by `author` with `configured` as
/// the only coordinator; the report when it does not.
fn merges_on(configured: &str, author: &str) -> Result<(), Report> {
    let mut w = World::new();
    w.config.review.coordinators = vec![configured.to_string()];
    let mut pr = in_review(&w, 7);
    // Every angle reported (BR-ASDLC-018): only the approval is in question.
    pr.reviews = angle_reviews(&w, &pr);
    pr.reviews
        .push(review(author, "APPROVED", &pr.head_sha, "ok"));
    w.open(pr);
    let (report, _) = w.tick(false);
    if w.github_writes()
        .contains(&"merge example-org/acme#7 at head-7 squash".to_string())
    {
        Ok(())
    } else {
        Err(report)
    }
}

#[test]
fn a_coordinator_apps_approval_merges_and_a_person_of_its_name_does_not() {
    for configured in [
        bot("coord-app"),
        bot("COORD-APP"),
        "app/Coord-App".to_string(),
    ] {
        assert_eq!(
            merges_on(&configured, &bot("coord-app")),
            Ok(()),
            "{configured}"
        );
        let held = merges_on(&configured, "coord-app").expect_err("a person is not the App");
        assert_eq!(
            held.waiting_lines(),
            vec!["waiting: pr#7 no coordinator approval at head-7 (approvals from: coord-app)"]
        );
    }
    assert_eq!(merges_on("coord", "Coord"), Ok(()), "a person, case folded");
    assert!(
        merges_on("coord-app", &bot("coord-app")).is_err(),
        "a bare login is a person, never the App"
    );
}

#[test]
fn only_the_coordinator_apps_own_request_for_changes_sends_the_ticket_back() {
    for (author, sent_back) in [(bot("Coord-App"), true), ("coord-app".to_string(), false)] {
        let mut w = World::new();
        w.config.review.coordinators = vec![bot("coord-app")];
        let mut pr = in_review(&w, 7);
        pr.reviews = vec![review(&author, "CHANGES_REQUESTED", &pr.head_sha, "redo")];
        w.open(pr);
        w.tick(false);
        let (report, _) = w.tick(false);
        if sent_back {
            assert_eq!(
                w.tracker.item("ABC-7").state.status,
                Some(Status::InProgress),
                "{author}"
            );
            assert_eq!(
                report.waiting_lines(),
                vec![format!(
                    "waiting: pr#7 {author} requested changes at head-7: the implementer's turn"
                )]
            );
        } else {
            assert_eq!(
                w.tracker.item("ABC-7").state.status,
                Some(Status::InReview),
                "a person of the App's name sends nothing back"
            );
            assert_eq!(
                report.waiting_lines(),
                vec!["waiting: pr#7 no coordinator approval at head-7 (no approval at this head)"]
            );
        }
    }
}

#[test]
fn a_ticketless_app_is_recognised_however_the_configuration_spells_it() {
    for configured in [
        "dependabot".to_string(),
        bot("Dependabot"),
        "app/dependabot".to_string(),
    ] {
        let mut w = World::new();
        w.config.review.ticketless_authors = vec![configured.clone()];
        let pr = app_pr(7, "dependabot");
        w.open(pr.clone());
        w.tick(false);
        assert!(pr_ticket(&w, &pr).is_some(), "configured {configured}");
    }
}

#[test]
fn a_pr_without_its_coordinators_approval_says_why_at_every_tick_and_logs_it_once() {
    let w = World::new();
    let mut pr = in_review(&w, 7);
    pr.reviews = vec![
        review("dev-agent", "APPROVED", &pr.head_sha, "ok"),
        review(&bot("qa-app"), "APPROVED", &pr.head_sha, "ok"),
    ];
    w.open(pr.clone());
    let writes = (w.tracker.writes().len(), w.github_writes().len());
    let line = format!(
        "waiting: pr#7 no coordinator approval at head-7 (approvals from: dev-agent, {})",
        bot("qa-app")
    );
    let (report, log) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(report.waiting_lines(), vec![line.clone()]);
    let notes: Vec<_> = log.entries().iter().collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0].outcome, Outcome::Waiting);
    assert_eq!(notes[0].object, "pr#7");
    assert_eq!(notes[0].inputs["head"], "head-7");
    assert!(crate::action_log::describe(notes[0]).ends_with(&format!(
        "pr#7: waiting — {}",
        line.trim_start_matches("waiting: pr#7 ")
    )));

    // The same reason at the same head: said again, logged no more.
    let (report, log) = w.tick(false);
    assert_eq!(report.waiting_lines(), vec![line]);
    assert!(log.entries().is_empty(), "{:?}", log.entries());

    // Another reason: logged again.
    pr.reviews = vec![review("coordinator-login", "APPROVED", "older", "ok")];
    w.open(pr.clone());
    let (report, log) = w.tick(false);
    assert_eq!(
        report.waiting_lines(),
        vec![
            "waiting: pr#7 no coordinator approval at head-7: coordinator-login approved older, \
             an older head (no approval at this head)"
                .to_string()
        ]
    );
    assert_eq!(log.entries().len(), 1);
    assert_eq!(
        (w.tracker.writes().len(), w.github_writes().len()),
        writes,
        "waiting writes nothing to GitHub or the tracker"
    );

    // A dry run says it too, and keeps nothing.
    let (report, log) = w.tick(true);
    assert_eq!(report.waiting.len(), 1);
    assert!(log.entries().is_empty(), "{:?}", log.entries());
}

#[test]
fn a_held_pr_says_what_holds_it() {
    let w = World::new();
    let mut draft = green(pull_request(7));
    draft.draft = true;
    w.ticket("ABC-7", Status::InProgress, &draft);
    w.open(draft);
    let mut red = green(pull_request(8));
    red.checks[0].conclusion = Some("FAILURE".into());
    w.ticket("ABC-8", Status::InProgress, &red);
    w.open(red);
    let silent = green(pull_request(9));
    w.ticket("ABC-9", Status::Triage, &silent);
    w.open(silent);
    let (report, _) = w.tick(false);
    assert_eq!(
        report.waiting_lines(),
        vec![
            "waiting: pr#7 it is a draft, out of the flow until it is marked ready",
            "waiting: pr#9 its ticket ABC-9 is Triage, not Backlog, Ready, In Progress or In Review",
        ]
    );
}

#[test]
fn no_green_pr_waits_for_an_artificial_merge_limit() {
    let mut w = World::new();
    w.config.review.require_up_to_date = false;
    let prs: Vec<PullRequest> = [7, 8].into_iter().map(|n| in_review(&w, n)).collect();
    for pr in prs {
        w.open(approved(&w, pr));
    }
    let (report, _) = w.tick(false);
    assert_eq!(report.waiting_lines(), Vec::<String>::new());
}

#[test]
fn a_project_requiring_up_to_date_branches_merges_one_pr_per_base_and_tick() {
    let w = World::new();
    assert!(
        w.config.review.require_up_to_date,
        "the spec's example opts in"
    );
    let prs: Vec<PullRequest> = [7, 8].into_iter().map(|n| in_review(&w, n)).collect();
    for pr in prs {
        w.open(approved(&w, pr));
    }
    let (report, _) = w.tick(false);
    let merges: Vec<String> = w
        .github_writes()
        .into_iter()
        .filter(|l| l.starts_with("merge"))
        .collect();
    assert_eq!(merges, vec!["merge example-org/acme#7 at head-7 squash"]);
    assert_eq!(
        report.waiting_lines(),
        vec![
            "waiting: pr#8 ready, but main moved this tick and the project requires an up-to-date branch"
        ]
    );
}

// ---- BR-ASDLC-018: the consolidation starts only after its angles ----

/// The round's consolidation item and its angle sub-items, by key.
fn round_keys(w: &World, ticket: &str, pr: &PullRequest) -> (String, Vec<String>) {
    let mut consolidation = None;
    let mut angles = Vec::new();
    for c in round(w, ticket, pr) {
        match texts::bridge_item(&c.description, c.parent.as_deref()) {
            Some(BridgeItem::Consolidation { .. }) => consolidation = Some(c.key),
            Some(BridgeItem::Angle { .. }) => angles.push(c.key),
            _ => {}
        }
    }
    assert!(!angles.is_empty());
    (consolidation.expect("a consolidation item"), angles)
}

fn blockers(w: &World, key: &str) -> Vec<String> {
    let mut b: Vec<String> = crate::tracker::Tracker::relations(&w.tracker, key)
        .unwrap()
        .blocked_by
        .into_iter()
        .map(|r| r.other)
        .collect();
    b.sort();
    b
}

#[test]
fn the_consolidation_item_is_blocked_by_every_angle_of_its_round_once() {
    let w = World::new();
    let pr = in_review(&w, 7);
    let (consolidation, mut angles) = round_keys(&w, "ABC-7", &pr);
    angles.sort();
    assert_eq!(blockers(&w, &consolidation), angles);
    let relations: Vec<String> = w
        .tracker
        .writes()
        .into_iter()
        .filter(|l| l.starts_with("relate"))
        .collect();
    assert_eq!(relations.len(), angles.len(), "{relations:?}");
    let writes = w.tracker.writes();
    let last_relate = writes
        .iter()
        .rposition(|l| l.starts_with("relate"))
        .unwrap();
    let round_comment = writes
        .iter()
        .position(|l| l.starts_with("comment ABC-7"))
        .unwrap();
    assert!(
        last_relate < round_comment,
        "the relations before the round comment: {writes:?}"
    );
    quiet(&w);
}

#[test]
fn a_round_missing_its_relations_gets_them_at_the_next_tick() {
    let w = World::new();
    let pr = in_review(&w, 7);
    let (consolidation, mut angles) = round_keys(&w, "ABC-7", &pr);
    angles.sort();
    // A round opened before the relations existed, or one lost by hand.
    for r in crate::tracker::Tracker::relations(&w.tracker, &consolidation)
        .unwrap()
        .blocked_by
    {
        crate::tracker::Tracker::unrelate(&w.tracker, &r.id).unwrap();
    }
    assert!(blockers(&w, &consolidation).is_empty());
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(blockers(&w, &consolidation), angles);
    quiet(&w);
}

#[test]
fn a_relation_that_cannot_be_written_holds_the_round_and_is_retried() {
    let w = World::new();
    let pr = green(pull_request(7));
    w.ticket("ABC-7", Status::InProgress, &pr);
    w.open(pr.clone());
    w.tracker.fail_writes_starting_with("relate");
    let (report, _) = w.tick(false);
    assert!(!report.ok(), "the failure is reported");
    assert!(
        !w.tracker
            .writes()
            .iter()
            .any(|x| x.starts_with("comment ABC-7")),
        "the round does not open without its relations: {:?}",
        w.tracker.writes()
    );
    w.tracker.state.borrow_mut().failing_writes.clear();
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    let (consolidation, mut angles) = round_keys(&w, "ABC-7", &pr);
    angles.sort();
    assert_eq!(blockers(&w, &consolidation), angles);
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::InReview));
    quiet(&w);
}

/// A round cut short, then an agent edited the markers of its items away:
/// they are found by their exact titles among the ticket's children and
/// never created twice (REQ-REL-048).
#[test]
fn a_round_item_whose_marker_was_mangled_is_found_by_its_title_and_not_recreated() {
    let w = World::new();
    let pr = green(pull_request(7));
    w.ticket("ABC-7", Status::InProgress, &pr);
    w.open(pr.clone());
    // Neither linked to the PR nor related: the next tick opens the round
    // again.
    w.tracker.fail_writes_starting_with("link");
    w.tracker.fail_writes_starting_with("relate");
    let (report, _) = w.tick(false);
    assert!(!report.ok(), "the round is cut short");
    let created = children_of(&w, "ABC-7");
    assert!(created.len() > 1, "the angles and the consolidation item");
    for item in &created {
        let mangled = item.description.replace("spl-asdlc:", "spl-asdlc :");
        crate::tracker::Tracker::update_description(&w.tracker, &item.key, &mangled).unwrap();
    }
    w.tracker.state.borrow_mut().failing_writes.clear();
    let before = w.tracker.writes().len();
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    let writes = w.tracker.writes()[before..].to_vec();
    assert!(
        !writes.iter().any(|l| l.starts_with("create")),
        "{writes:?}"
    );
    assert_eq!(children_of(&w, "ABC-7").len(), created.len());
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::InReview),
        "the round opens with the items it found: {writes:?}"
    );
}

#[test]
fn an_approval_while_an_angle_is_open_does_not_merge_and_says_why_once() {
    let w = World::new();
    let pr = in_review(&w, 7);
    check_every_box(&w, "ABC-7");
    let (_, angles) = round_keys(&w, "ABC-7", &pr);
    // The coordinator approved before any angle reviewer submitted.
    let mut early = pr.clone();
    early.reviews = vec![review("coordinator-login", "APPROVED", &pr.head_sha, "ok")];
    w.open(early);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    let writes = w.github_writes();
    assert!(!writes.iter().any(|l| l.starts_with("merge")), "{writes:?}");
    let said: Vec<&String> = writes
        .iter()
        .filter(|l| l.contains("Waiting for the angle reviews"))
        .collect();
    assert_eq!(said.len(), 1, "{writes:?}");
    assert!(angles.iter().all(|a| said[0].contains(a.as_str())));
    assert_eq!(
        report.waiting_lines(),
        vec![format!(
            "waiting: pr#7 its angle reviews are still open ({}): the approval at head-7 does not count yet",
            angles.join(", ")
        )],
        "the tick's report says why it waits (SID-1008)"
    );
    quiet(&w);

    // The angles report: the same approval now counts.
    w.open(approved(&w, pr));
    w.tick(false);
    assert!(w.github_writes().iter().any(|l| l.starts_with("merge")));
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::ToDeploy));
}

#[test]
fn a_dry_run_says_the_relations_it_would_write() {
    let w = World::new();
    let pr = green(pull_request(7));
    w.ticket("ABC-1", Status::InProgress, &pr);
    w.open(pr);
    let intents = crate::dry::Intents::default();
    let gh = crate::dry::DryGitHub {
        inner: &w.github,
        intents: &intents,
    };
    let tr = crate::dry::DryTracker {
        inner: &w.tracker,
        intents: &intents,
    };
    let sig = crate::dry::DrySignal { intents: &intents };
    let t = Tick {
        config: &w.config,
        repo: repo(),
        github: &gh,
        tracker: &tr,
        signal: &sig,
        github_login: bot("spl-asdlc"),
        now: crate::github::Timestamp::parse("2026-10-05T12:00:00Z").unwrap(),
        deadline: None,
        dry_run: true,
        method_texts: Default::default(),
        low_quota: false,
        forbidden_words: Vec::new(),
    };
    let mut log = ActionLog::in_memory();
    run(&t, &mut log);
    assert!(w.tracker.writes().is_empty());
    let lines = intents.lines();
    let relations: Vec<&String> = lines
        .iter()
        .filter(|l| l.contains(" Blocks ") && l.contains("Consolidation"))
        .collect();
    assert!(!relations.is_empty(), "{lines:?}");
}

// ---- spec 04 §3: the coordinator receives the consolidation item ----

fn coordinator() -> crate::tracker::User {
    crate::tracker::User {
        id: "u-coordinator".into(),
        name: "coordinator-handle".into(),
    }
}

fn consolidation(w: &World, ticket: &str, pr: &PullRequest) -> crate::tracker::Item {
    let (key, _) = round_keys(w, ticket, pr);
    w.tracker.item(&key)
}

#[test]
fn a_pr_rounds_consolidation_item_goes_to_its_coordinator_once() {
    let w = World::new();
    assert_eq!(
        w.config.review.coordinator_assignee.as_deref(),
        Some("coordinator-handle")
    );
    w.tracker.state.borrow_mut().users.push(coordinator());
    let pr = in_review(&w, 7);
    assert_eq!(
        consolidation(&w, "ABC-7", &pr).assignee,
        Some(coordinator())
    );
    let (_, angles) = round_keys(&w, "ABC-7", &pr);
    for a in angles {
        assert_eq!(w.tracker.item(&a).assignee, None, "an angle has its own");
    }
    quiet(&w);
}

#[test]
fn without_a_coordinator_assignee_the_consolidation_item_is_unassigned() {
    let mut w = World::new();
    w.config.review.coordinator_assignee = None;
    w.tracker.state.borrow_mut().users.push(coordinator());
    let pr = in_review(&w, 7);
    assert_eq!(consolidation(&w, "ABC-7", &pr).assignee, None);
    quiet(&w);
}

#[test]
fn an_unknown_coordinator_leaves_the_item_unassigned_and_it_is_never_reassigned() {
    let w = World::new();
    let pr = in_review(&w, 7);
    let item = consolidation(&w, "ABC-7", &pr);
    assert_eq!(item.assignee, None, "the tracker does not know the name");
    quiet(&w);
    // The participant now exists: the existing item stays as it is.
    w.tracker.state.borrow_mut().users.push(coordinator());
    quiet(&w);
    assert_eq!(w.tracker.item(&item.key).assignee, None);
    // Someone takes it: the bridge leaves it with them.
    let taker = crate::tracker::User {
        id: "u-taker".into(),
        name: "taker-handle".into(),
    };
    crate::tracker::Tracker::assign(&w.tracker, &item.key, Some(&taker)).unwrap();
    quiet(&w);
    assert_eq!(w.tracker.item(&item.key).assignee, Some(taker));
}

// ---- spec 04 §11: a project with no PR review ----

/// The project configures no PR review: no angle, no size threshold, no
/// coordinator.
fn no_review(w: &mut World) {
    let r = &mut w.config.review;
    r.angles.clear();
    r.diff_size_extra_angle = 0;
    r.coordinators.clear();
    assert!(!r.angle_possible());
}

/// A green PR on a ticket whose every box is ticked, In Progress.
fn ready_pr(w: &World) -> PullRequest {
    let pr = green(pull_request(7));
    w.ticket("ABC-7", Status::InProgress, &pr);
    check_every_box(w, "ABC-7");
    w.open(pr.clone());
    pr
}

fn merged(w: &World) -> bool {
    w.github_writes()
        .contains(&"merge example-org/acme#7 at head-7 squash".to_string())
}

/// The PR of a release's unified note (ASDLC-DJCU): its ticket as the
/// bridge creates it, the box ticked when the PR goes ready, merges and is
/// never returned to draft; left unticked, it is returned to draft.
#[test]
fn a_note_pr_whose_box_is_ticked_merges_and_is_never_returned_to_draft() {
    use super::release_note::{Step, body};
    use crate::tracker::Tracker;
    let note = body(
        Step::Write,
        "ABC-1",
        "1.2.0",
        "release/1.2.0",
        &["CHANGELOG.md".to_string()],
    );
    for ticked in [true, false] {
        let mut w = World::new();
        no_review(&mut w);
        let pr = green(pull_request(7));
        w.ticket("ABC-7", Status::InProgress, &pr);
        let description = if ticked {
            note.replace("- [ ] The unified note", "- [x] The unified note")
        } else {
            note.clone()
        };
        w.tracker.update_description("ABC-7", &description).unwrap();
        w.open(pr);
        let (report, _) = w.tick(false);
        assert!(report.ok(), "{report:?}");
        let drafted = w
            .github_writes()
            .iter()
            .any(|s| s == "draft-pull example-org/acme#7");
        assert_eq!(drafted, !ticked, "{:?}", w.github_writes());
        assert_eq!(merged(&w), ticked, "{:?}", w.github_writes());
    }
}

#[test]
fn a_pr_with_no_angle_merges_on_green_ci_with_no_round_nor_approval() {
    let mut w = World::new();
    no_review(&mut w);
    let pr = ready_pr(&w);
    let (report, log) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(merged(&w), "{:?}", w.github_writes());
    assert!(children_of(&w, "ABC-7").is_empty(), "no round, no sub-item");
    let writes = w.tracker.writes();
    assert_eq!(
        writes
            .iter()
            .filter(|x| x.starts_with("status"))
            .collect::<Vec<_>>(),
        ["status ABC-7 In Review", "status ABC-7 To Deploy"],
        "In Review when opened, as any PR: {writes:?}"
    );
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::ToDeploy));
    let comment = merge_comment(&w, "ABC-7", &pr);
    assert!(comment.contains("state: To Deploy"));
    assert!(
        comment.contains("was green and up to date with `main`; no review angle applies to it"),
        "{comment}"
    );
    assert!(
        !comment.contains("approved"),
        "no review, no approval: {comment}"
    );
    // The tick reports a merge with no review.
    let merge = log
        .entries()
        .iter()
        .find(|e| e.action.starts_with("merge"))
        .expect("the merge is logged");
    assert_eq!(merge.action, "merge (squash, no PR review)");
    assert_eq!(merge.inputs["approved_by"], serde_json::Value::Null);
    assert_eq!(merge.outcome, Outcome::Done);
    quiet(&w);
}

#[test]
fn a_pr_with_no_angle_and_a_red_ci_is_not_merged() {
    let mut w = World::new();
    no_review(&mut w);
    let mut pr = ready_pr(&w);
    pr.checks[0].conclusion = Some("FAILURE".into());
    w.open(pr);
    base_for_red(&w, "head-7", crate::github::CompareStatus::Ahead);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(!merged(&w));
    assert!(children_of(&w, "ABC-7").is_empty());
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::InProgress)
    );
    quiet(&w);
}

#[test]
fn a_pr_with_no_angle_waits_for_its_branch_its_threads_and_a_request_for_changes() {
    let mut w = World::new();
    no_review(&mut w);
    // A behind branch is brought up to date first.
    let mut pr = ready_pr(&w);
    pr.merge_state = "BEHIND".into();
    w.open(pr.clone());
    w.tick(false);
    assert_eq!(
        w.github_writes(),
        vec!["update-branch example-org/acme#7 at head-7"]
    );
    // An open thread holds it.
    pr.merge_state = "CLEAN".into();
    pr.threads = vec![ReviewThread {
        resolved: false,
        outdated: false,
        path: None,
    }];
    w.open(pr.clone());
    w.tick(false);
    assert!(!merged(&w));
    // A named coordinator's standing request for changes holds it too.
    pr.threads.clear();
    w.config.review.coordinators = vec!["coordinator-login".into()];
    pr.reviews = vec![review(
        "coordinator-login",
        "CHANGES_REQUESTED",
        "older",
        "redo",
    )];
    w.open(pr.clone());
    w.tick(false);
    assert!(!merged(&w));
    pr.reviews.clear();
    w.open(pr);
    w.tick(false);
    assert!(merged(&w));
    assert!(children_of(&w, "ABC-7").is_empty());
}

#[test]
fn a_dry_run_shows_a_merge_with_no_pr_review() {
    let mut w = World::new();
    no_review(&mut w);
    ready_pr(&w);
    let before = (w.tracker.writes().len(), w.github_writes().len());
    let intents = crate::dry::Intents::default();
    let gh = crate::dry::DryGitHub {
        inner: &w.github,
        intents: &intents,
    };
    let tr = crate::dry::DryTracker {
        inner: &w.tracker,
        intents: &intents,
    };
    let sig = crate::dry::DrySignal { intents: &intents };
    let t = Tick {
        config: &w.config,
        repo: repo(),
        github: &gh,
        tracker: &tr,
        signal: &sig,
        github_login: bot("spl-asdlc"),
        now: crate::github::Timestamp::parse("2026-10-05T12:00:00Z").unwrap(),
        deadline: None,
        dry_run: true,
        method_texts: Default::default(),
        low_quota: false,
        forbidden_words: Vec::new(),
    };
    let mut log = ActionLog::in_memory();
    run(&t, &mut log);
    assert_eq!(
        (w.tracker.writes().len(), w.github_writes().len()),
        before,
        "a dry run writes nothing"
    );
    let lines: Vec<String> = log
        .entries()
        .iter()
        .map(crate::action_log::describe)
        .collect();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("pr#7 ABC-7: merge (squash, no PR review) — would do")),
        "{lines:#?}"
    );
    assert!(
        intents
            .lines()
            .contains(&"github example-org/acme: merge #7 at head-7 (squash)".to_string()),
        "{:?}",
        intents.lines()
    );
}

/// The bridge's comments on an item saying neither the configuration nor
/// the ticket's labels ask for it any more.
fn not_asked(w: &World, key: &str) -> usize {
    crate::tracker::Tracker::comments(&w.tracker, key)
        .unwrap()
        .iter()
        .filter(|c| {
            c.by_bridge
                && c.body
                    .contains("Neither the configuration nor the ticket's `angle/` labels ask for")
        })
        .count()
}

#[test]
fn a_round_opened_before_the_angles_were_removed_is_canceled_and_the_pr_merges_on_its_ci() {
    let mut w = World::new();
    let pr = in_review(&w, 7);
    check_every_box(&w, "ABC-7");
    let items = round(&w, "ABC-7", &pr);
    assert!(all_in(&items, Status::Ready), "{items:?}");
    // The project drops its PR review; the PR has no approval at all.
    no_review(&mut w);
    let (report, log) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(merged(&w), "{:?}", w.github_writes());
    let after = round(&w, "ABC-7", &pr);
    assert!(all_in(&after, Status::Canceled), "{after:?}");
    for item in &items {
        assert_eq!(not_asked(&w, &item.key), 1, "{}", item.key);
    }
    let merge = log
        .entries()
        .iter()
        .find(|e| e.action.starts_with("merge"))
        .expect("the merge is logged");
    assert_eq!(merge.action, "merge (squash, no PR review)");
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::ToDeploy));
    quiet(&w);
}

#[test]
fn a_round_item_that_cannot_be_canceled_holds_the_merge_and_is_told_once() {
    let mut w = World::new();
    let pr = in_review(&w, 7);
    check_every_box(&w, "ABC-7");
    let (consolidation, angles) = round_keys(&w, "ABC-7", &pr);
    no_review(&mut w);
    w.tracker
        .fail_writes_starting_with(&format!("status {consolidation} Canceled"));
    let (report, _) = w.tick(false);
    assert!(!report.ok(), "the refused write is a failure");
    assert!(
        !merged(&w),
        "an item left open would be closed Done by the merge"
    );
    for a in &angles {
        assert_eq!(w.tracker.item(a).state.status, Some(Status::Canceled));
    }
    assert_eq!(not_asked(&w, &consolidation), 1);
    // The next tick cancels it, without saying it again, and merges.
    w.tracker.state.borrow_mut().failing_writes.clear();
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(merged(&w));
    assert_eq!(
        w.tracker.item(&consolidation).state.status,
        Some(Status::Canceled)
    );
    assert_eq!(not_asked(&w, &consolidation), 1);
    for a in &angles {
        assert_eq!(not_asked(&w, a), 1);
    }
    quiet(&w);
}

#[test]
fn a_round_keeps_the_angles_still_asked_for_and_cancels_the_others() {
    let mut w = World::new();
    let mut product = w.config.review.angles[0].clone();
    product.key = "product".into();
    product.title = "Product review".into();
    w.config.review.angles.push(product);
    let pr = in_review(&w, 7);
    check_every_box(&w, "ABC-7");
    let (consolidation, angles) = round_keys(&w, "ABC-7", &pr);
    let angle_of = |key: &str| {
        let item = w.tracker.item(key);
        match texts::bridge_item(&item.description, item.parent.as_deref()) {
            Some(BridgeItem::Angle { angle, .. }) => angle,
            other => panic!("{key} is not an angle sub-item: {other:?}"),
        }
    };
    let (dropped, kept): (Vec<String>, Vec<String>) =
        angles.into_iter().partition(|k| angle_of(k) == "product");
    assert_eq!((dropped.len(), kept.len()), (1, 1));
    // The project no longer asks for the product angle; the coordinator
    // approved before the remaining angle reviewed.
    w.config.review.angles.retain(|a| a.key != "product");
    let mut early = pr.clone();
    early.reviews = vec![review("coordinator-login", "APPROVED", &pr.head_sha, "ok")];
    w.open(early);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(!merged(&w));
    assert_eq!(
        w.tracker.item(&dropped[0]).state.status,
        Some(Status::Canceled)
    );
    assert_eq!(not_asked(&w, &dropped[0]), 1);
    assert_eq!(w.tracker.item(&kept[0]).state.status, Some(Status::Ready));
    assert_eq!(
        w.tracker.item(&consolidation).state.status,
        Some(Status::Ready)
    );
    assert_eq!(
        report.waiting_lines(),
        vec![format!(
            "waiting: pr#7 its angle reviews are still open ({}): the approval at head-7 does not count yet",
            kept[0]
        )]
    );
    quiet(&w);

    // The remaining angle reviews: the approval counts and the PR merges.
    w.open(approved(&w, pr));
    w.tick(false);
    assert!(merged(&w));
    assert_eq!(w.tracker.item(&kept[0]).state.status, Some(Status::Done));
    assert_eq!(
        w.tracker.item(&consolidation).state.status,
        Some(Status::Done)
    );
    assert_eq!(
        w.tracker.item(&dropped[0]).state.status,
        Some(Status::Canceled)
    );
}

// ---- spec 04 §3, §11: manual angles, asked by the ticket's labels (ASDLC-DZ96) ----

/// The angle of each angle sub-item of the PR's round, by item key.
fn round_angles(w: &World, ticket: &str, pr: &PullRequest) -> Vec<(String, String)> {
    let mut angles: Vec<(String, String)> = round(w, ticket, pr)
        .into_iter()
        .filter_map(
            |c| match texts::bridge_item(&c.description, c.parent.as_deref()) {
                Some(BridgeItem::Angle { angle, .. }) => Some((angle, c.key)),
                _ => None,
            },
        )
        .collect();
    angles.sort();
    angles
}

/// A green PR whose ticket carries `labels`, In Progress.
fn labelled_pr(w: &World, labels: &[&str]) -> PullRequest {
    let pr = green(pull_request(7));
    w.tracker.seed(
        "ABC-7",
        "A ticket",
        &COMPLETE.replace("[ ]", "[x]"),
        Status::InProgress,
        labels,
    );
    w.tracker.link("ABC-7", &pr.url);
    w.open(pr.clone());
    pr
}

#[test]
fn a_ticket_label_adds_its_angle_to_the_round_though_no_file_matches_it() {
    let w = World::new();
    // `src/lib.rs` touches only the `*` of maintainability; design has no
    // paths at all.
    let pr = labelled_pr(&w, &["angle/design"]);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    let angles: Vec<String> = round_angles(&w, "ABC-7", &pr)
        .into_iter()
        .map(|(a, _)| a)
        .collect();
    assert_eq!(angles, vec!["design", "maintainability"]);
    quiet(&w);
}

#[test]
fn an_angle_without_paths_opens_no_round_item_without_its_label() {
    let w = World::new();
    let pr = labelled_pr(&w, &[]);
    w.tick(false);
    let angles: Vec<String> = round_angles(&w, "ABC-7", &pr)
        .into_iter()
        .map(|(a, _)| a)
        .collect();
    assert_eq!(angles, vec!["maintainability"], "design only by hand");
}

#[test]
fn removing_a_label_cancels_the_manual_angle_and_never_a_path_triggered_one() {
    let w = World::new();
    let pr = labelled_pr(&w, &["angle/design", "angle/maintainability"]);
    w.tick(false);
    let angles = round_angles(&w, "ABC-7", &pr);
    let key = |angle: &str| {
        angles
            .iter()
            .find(|(a, _)| a == angle)
            .map(|(_, k)| k.clone())
            .unwrap()
    };
    let (design, maintainability) = (key("design"), key("maintainability"));
    for label in ["angle/design", "angle/maintainability"] {
        crate::tracker::Tracker::remove_label(&w.tracker, "ABC-7", label).unwrap();
    }
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(w.tracker.item(&design).state.status, Some(Status::Canceled));
    assert_eq!(not_asked(&w, &design), 1);
    // Its paths still bring maintainability: the label never removes it.
    assert_eq!(
        w.tracker.item(&maintainability).state.status,
        Some(Status::Ready)
    );
    assert_eq!(not_asked(&w, &maintainability), 0);
    quiet(&w);
}

/// The bridge's comments on the ticket about an unknown angle label.
fn unknown_label_comments(w: &World, key: &str) -> Vec<String> {
    crate::tracker::Tracker::comments(&w.tracker, key)
        .unwrap()
        .into_iter()
        .filter(|c| c.by_bridge && c.body.contains("spl-asdlc:unknown-angle-label"))
        .map(|c| c.body)
        .collect()
}

#[test]
fn an_unknown_angle_label_is_told_once_on_the_ticket_and_holds_nothing() {
    let w = World::new();
    let pr = labelled_pr(&w, &["angle/visual-qa", "bug"]);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    let said = unknown_label_comments(&w, "ABC-7");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].contains(
            "The label `angle/visual-qa` asks for a PR review angle this project does not configure"
        ),
        "{}",
        said[0]
    );
    // The PR goes on as if the label were not there.
    let angles: Vec<String> = round_angles(&w, "ABC-7", &pr)
        .into_iter()
        .map(|(a, _)| a)
        .collect();
    assert_eq!(angles, vec!["maintainability"]);
    quiet(&w);
    assert_eq!(unknown_label_comments(&w, "ABC-7").len(), 1);
}

#[test]
fn the_bridge_creates_the_label_of_each_angle_the_tracker_lacks_once() {
    let mut w = World::new();
    w.tracker = FakeTracker::new("ABC");
    w.tracker.seed_label("angle/security");
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    let created: Vec<String> = w
        .tracker
        .writes()
        .into_iter()
        .filter(|l| l.starts_with("ensure-label "))
        .collect();
    assert_eq!(
        created,
        vec![
            "ensure-label angle/maintainability",
            "ensure-label angle/design"
        ]
    );
    quiet(&w);
}

/// No angle on every PR, but one on its paths: a coordinator approves.
fn paths_only(w: &mut World) {
    let security = w
        .config
        .review
        .angles
        .iter()
        .find(|a| a.key == "security")
        .cloned()
        .expect("the example's angle on paths");
    no_review(w);
    w.config.review.angles = vec![security];
    w.config.review.coordinators = vec!["coordinator-login".into()];
    assert!(w.config.review.angle_possible());
}

#[test]
fn an_angles_path_still_opens_a_round_that_needs_the_coordinator() {
    let mut w = World::new();
    paths_only(&mut w);
    let pr = ready_pr(&w);
    w.github
        .state
        .borrow_mut()
        .pull_files
        .insert((repo(), 7), Ok(vec!["src/auth/login.rs".into()]));
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::InReview));
    let scope = texts::round_scope(&pr.url, &pr.head_sha);
    let kinds: Vec<BridgeItem> = round(&w, "ABC-7", &pr)
        .iter()
        .filter_map(|c| texts::bridge_item(&c.description, c.parent.as_deref()))
        .collect();
    assert!(kinds.contains(&BridgeItem::Angle {
        scope: scope.clone(),
        angle: "security".into()
    }));
    assert!(kinds.contains(&BridgeItem::Consolidation { scope }));
    // Without the coordinator's approval, no merge.
    w.tick(false);
    assert!(!merged(&w));
    // Approved after its angle: merged as a reviewed PR. It still touches
    // the angle's path (opening it again reset its files).
    w.open(approved(&w, pr));
    w.github
        .state
        .borrow_mut()
        .pull_files
        .insert((repo(), 7), Ok(vec!["src/auth/login.rs".into()]));
    let (report, log) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(merged(&w));
    assert!(log.entries().iter().any(|e| e.action == "merge (squash)"
        && e.inputs["approved_by"] == "coordinator-login"));
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::ToDeploy));
}

#[test]
fn a_pr_that_gets_no_angle_merges_with_no_round_where_others_may_get_one() {
    let mut w = World::new();
    paths_only(&mut w);
    ready_pr(&w);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(children_of(&w, "ABC-7").is_empty());
    assert!(merged(&w));
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::ToDeploy));
}

#[test]
fn changes_requested_on_a_pr_with_no_angle_send_the_ticket_back_until_a_new_push() {
    let mut w = World::new();
    paths_only(&mut w);
    let mut pr = ready_pr(&w);
    // An open thread holds it In Review.
    pr.threads = vec![ReviewThread {
        resolved: false,
        outdated: false,
        path: None,
    }];
    w.open(pr.clone());
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::InReview));
    pr.reviews = vec![review(
        "coordinator-login",
        "CHANGES_REQUESTED",
        &pr.head_sha,
        "redo",
    )];
    w.open(pr.clone());
    w.tick(false);
    assert!(!merged(&w));
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::InProgress),
        "the implementer's turn"
    );
    quiet(&w);
    // The implementer pushes: opened again, In Review again.
    pr.head_sha = "head-7b".into();
    w.open(pr);
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::InReview));
}

#[test]
fn an_unread_diff_holds_a_pr_with_no_angle_and_opens_no_round() {
    let mut w = World::new();
    no_review(&mut w);
    ready_pr(&w);
    w.github.state.borrow_mut().pull_files.insert(
        (repo(), 7),
        Err(crate::github::ReadError::unreadable("files", "HTTP 502")),
    );
    let (report, _) = w.tick(false);
    assert!(!report.ok(), "the unread diff is reported");
    assert!(!merged(&w));
    assert!(children_of(&w, "ABC-7").is_empty());
}

// ---- spec 04 §6: a request for changes the coordinator's approval supersedes ----

/// A standing request for changes, with the id GitHub gave it.
fn changes(author: &str, id: u64, sha: &str) -> Review {
    Review {
        id: Some(id),
        ..review(author, "CHANGES_REQUESTED", sha, "redo")
    }
}

/// A PR In Review whose every angle reported and whose coordinator
/// approved at the head, after `earlier` asked for changes on an older head.
fn approved_after(w: &World, earlier: Review) -> PullRequest {
    let pr = in_review(w, 7);
    let mut pr = approved(w, pr);
    pr.reviews.insert(0, earlier);
    w.open(pr.clone());
    pr
}

#[test]
fn an_apps_request_for_changes_superseded_by_the_coordinators_approval_is_dismissed_then_merged() {
    let w = World::new();
    approved_after(&w, changes(&bot("angle-app"), 41, "older"));
    let (report, log) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    let writes = w.github_writes();
    let dismissed = writes
        .iter()
        .position(|l| l.starts_with("dismiss-review example-org/acme#7 41: "))
        .expect("the App's review is dismissed");
    let merged = writes
        .iter()
        .position(|l| l == "merge example-org/acme#7 at head-7 squash")
        .expect("then the PR is merged");
    assert!(dismissed < merged, "{writes:?}");
    assert!(
        writes[dismissed].contains("coordinator-login approved this PR at its head `head-7`"),
        "the message names the approval and the head: {}",
        writes[dismissed]
    );
    let entry = log
        .entries()
        .iter()
        .find(|e| e.action.starts_with("dismiss"))
        .expect("the action log records the dismissal");
    assert_eq!(
        entry.action,
        format!("dismiss review of {}", bot("angle-app"))
    );
    assert_eq!(entry.inputs["review"], 41);
    assert_eq!(entry.inputs["approved_by"], "coordinator-login");
    assert_eq!(entry.outcome, Outcome::Done);
}

#[test]
fn a_dismissal_is_not_repeated_when_the_merge_is_refused() {
    let w = World::new();
    approved_after(&w, changes(&bot("angle-app"), 41, "older"));
    w.github
        .fail_writes_starting_with("merge example-org/acme#7", Some(405), "not now");
    let (report, _) = w.tick(false);
    assert!(!report.ok());
    w.github.state.borrow_mut().failing_writes.clear();
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    let writes = w.github_writes();
    assert_eq!(
        writes
            .iter()
            .filter(|l| l.starts_with("dismiss-review"))
            .count(),
        1,
        "{writes:?}"
    );
    assert!(writes.contains(&"merge example-org/acme#7 at head-7 squash".to_string()));
}

#[test]
fn a_persons_request_for_changes_holds_the_merge_and_is_never_dismissed() {
    let w = World::new();
    let mut pr = approved_after(&w, changes("passer-by", 42, "older"));
    // An App's request beside it is not dismissed either: nothing merges.
    pr.reviews
        .insert(0, changes(&bot("angle-app"), 41, "older"));
    w.open(pr);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(
        report.waiting_lines(),
        vec![
            "waiting: pr#7 changes requested by passer-by (a person; the bridge never dismisses it)"
        ]
    );
    let writes = w.github_writes();
    assert!(
        !writes
            .iter()
            .any(|l| l.starts_with("dismiss-review") || l.starts_with("merge")),
        "{writes:?}"
    );
    quiet(&w);
}

#[test]
fn without_the_coordinators_approval_at_the_head_nothing_is_dismissed() {
    let w = World::new();
    let mut pr = in_review(&w, 7);
    pr.reviews = angle_reviews(&w, &pr);
    pr.reviews
        .insert(0, changes(&bot("angle-app"), 41, "older"));
    pr.reviews
        .push(review("coordinator-login", "APPROVED", "older", "ok"));
    w.open(pr);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    let writes = w.github_writes();
    assert!(
        !writes
            .iter()
            .any(|l| l.starts_with("dismiss-review") || l.starts_with("merge")),
        "{writes:?}"
    );
    assert!(
        report.waiting_lines()[0].starts_with("waiting: pr#7 no coordinator approval at head-7"),
        "{:?}",
        report.waiting_lines()
    );
}

#[test]
fn a_dry_run_prints_the_dismissals_before_the_merge() {
    let w = World::new();
    approved_after(&w, changes(&bot("angle-app"), 41, "older"));
    let before = (w.tracker.writes().len(), w.github_writes().len());
    let intents = crate::dry::Intents::default();
    let gh = crate::dry::DryGitHub {
        inner: &w.github,
        intents: &intents,
    };
    let tr = crate::dry::DryTracker {
        inner: &w.tracker,
        intents: &intents,
    };
    let sig = crate::dry::DrySignal { intents: &intents };
    let t = Tick {
        config: &w.config,
        repo: repo(),
        github: &gh,
        tracker: &tr,
        signal: &sig,
        github_login: bot("spl-asdlc"),
        now: crate::github::Timestamp::parse("2026-10-05T12:00:00Z").unwrap(),
        deadline: None,
        dry_run: true,
        method_texts: Default::default(),
        low_quota: false,
        forbidden_words: Vec::new(),
    };
    let mut log = ActionLog::in_memory();
    run(&t, &mut log);
    assert_eq!(
        (w.tracker.writes().len(), w.github_writes().len()),
        before,
        "a dry run writes nothing"
    );
    let lines: Vec<String> = log
        .entries()
        .iter()
        .map(crate::action_log::describe)
        .collect();
    let want = format!(
        "pr#7 ABC-7: dismiss review of {} — would do",
        bot("angle-app")
    );
    assert!(lines.iter().any(|l| l.contains(&want)), "{lines:#?}");
    let intents = intents.lines();
    let dismissal = intents
        .iter()
        .position(|l| l.starts_with("github example-org/acme: dismiss review 41 on #7: "))
        .expect("the dry run prints the dismissal");
    let merge = intents
        .iter()
        .position(|l| l == "github example-org/acme: merge #7 at head-7 (squash)")
        .expect("then the merge");
    assert!(dismissal < merge, "{intents:?}");
}

// ---- spec 04 §6: an angle's later no-blocker review withdraws its request for changes ----

/// A World whose angle reviewer, an App, is a coordinator too.
fn angle_coordinator() -> World {
    let mut w = World::new();
    w.config.review.coordinators.push(bot("angle-app"));
    w
}

/// The key of an angle sub-item of the PR's round at `head`.
fn round_angle(w: &World, pr: &PullRequest, head: &str) -> String {
    let scope = texts::round_scope(&pr.url, head);
    children_of(w, "ABC-7")
        .into_iter()
        .find(|c| {
            matches!(
                texts::bridge_item(&c.description, c.parent.as_deref()),
                Some(BridgeItem::Angle { scope: s, .. }) if s == scope
            )
        })
        .map(|c| c.key)
        .expect("the round has an angle sub-item")
}

/// The angle App's two requests for changes at two older heads, ids 41 and
/// 42, oldest first.
fn two_requests() -> Vec<Review> {
    vec![
        changes(&bot("angle-app"), 41, "older-1"),
        changes(&bot("angle-app"), 42, "older-2"),
    ]
}

#[test]
fn an_angles_no_blocker_review_of_the_current_round_withdraws_its_requests_for_changes() {
    let w = angle_coordinator();
    let pr = in_review(&w, 7);
    let key = round_angle(&w, &pr, &pr.head_sha);
    let mut pr = approved(&w, pr);
    let mut reviews = two_requests();
    reviews.push(review(
        &bot("angle-app"),
        "COMMENTED",
        "older-3",
        &format!("No blocker. Reviewed for {key}."),
    ));
    reviews.append(&mut pr.reviews);
    pr.reviews = reviews;
    w.open(pr);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(
        !report
            .waiting_lines()
            .iter()
            .any(|l| l.contains("requested changes on an older head")),
        "{:?}",
        report.waiting_lines()
    );
    let writes = w.github_writes();
    let merged = writes
        .iter()
        .position(|l| l == "merge example-org/acme#7 at head-7 squash")
        .expect("the PR is merged");
    for id in [41, 42] {
        let dismissed = writes
            .iter()
            .position(|l| l.starts_with(&format!("dismiss-review example-org/acme#7 {id}: ")))
            .unwrap_or_else(|| panic!("review {id} is dismissed: {writes:?}"));
        assert!(dismissed < merged, "{writes:?}");
    }
}

#[test]
fn a_request_for_changes_no_review_of_the_current_round_withdrew_still_holds_the_pr() {
    for (case, later) in [
        ("no later review", None),
        (
            "a comment naming no sub-item of the round",
            Some("No blocker."),
        ),
        (
            "a comment naming another item",
            Some("No blocker. Reviewed for ABC-999."),
        ),
        ("a comment before the latest request", Some("before")),
    ] {
        let w = angle_coordinator();
        let pr = in_review(&w, 7);
        let key = round_angle(&w, &pr, &pr.head_sha);
        let mut pr = approved(&w, pr);
        let mut reviews = two_requests();
        match later {
            None => {}
            Some("before") => reviews.insert(
                1,
                review(
                    &bot("angle-app"),
                    "COMMENTED",
                    "older-1",
                    &format!("No blocker. Reviewed for {key}."),
                ),
            ),
            Some(body) => reviews.push(review(&bot("angle-app"), "COMMENTED", "older-3", body)),
        }
        reviews.append(&mut pr.reviews);
        pr.reviews = reviews;
        w.open(pr);
        let (report, _) = w.tick(false);
        assert!(report.ok(), "{case}: {report:?}");
        assert_eq!(
            report.waiting_lines(),
            vec![format!(
                "waiting: pr#7 {} requested changes on an older head and has not reviewed head-7 since",
                bot("angle-app")
            )],
            "{case}"
        );
        let writes = w.github_writes();
        assert!(
            !writes
                .iter()
                .any(|l| l.starts_with("dismiss-review") || l.starts_with("merge")),
            "{case}: {writes:?}"
        );
    }
}

#[test]
fn a_no_blocker_review_withdraws_a_request_after_the_head_moved_past_its_round() {
    // The coordinator pushed its fixes after the angle's review: the round
    // stays the one at head-7, the latest the bridge opened.
    let w = angle_coordinator();
    let pr = in_review(&w, 7);
    let key = round_angle(&w, &pr, &pr.head_sha);
    let mut pr = approved(&w, pr);
    pr.reviews.pop();
    let mut reviews = two_requests();
    reviews.push(review(
        &bot("angle-app"),
        "COMMENTED",
        "head-7",
        &format!("No blocker. Reviewed for {key}."),
    ));
    reviews.append(&mut pr.reviews);
    pr.head_sha = "head-7b".into();
    reviews.push(review("coordinator-login", "APPROVED", "head-7b", "ok"));
    pr.reviews = reviews;
    w.open(pr);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    let writes = w.github_writes();
    assert!(
        writes.contains(&"merge example-org/acme#7 at head-7b squash".to_string()),
        "{:?} {writes:?}",
        report.waiting_lines()
    );
    assert_eq!(
        writes
            .iter()
            .filter(|l| l.starts_with("dismiss-review"))
            .count(),
        2,
        "{writes:?}"
    );
}

// ---- the business-rule guard reads `.spl-asdlc/business-rules/` (spec 02) ----

/// A ready PR whose ticket cites `id` in its Business rules, every box
/// ticked, with the registry's directory at its head holding `rules`.
fn citing(w: &mut World, id: &str, rules: &[&str]) {
    no_review(w);
    ready_pr(w);
    let description = COMPLETE
        .replace("- [ ] it is fast", "- [x] it is fast")
        .replace("No new rule.", &format!("- {id} applies."));
    crate::tracker::Tracker::update_description(&w.tracker, "ABC-7", &description).unwrap();
    let mut s = w.github.state.borrow_mut();
    for rule in rules {
        s.files.insert(
            (
                repo(),
                "head-7".into(),
                format!(".spl-asdlc/business-rules/{rule}.md"),
            ),
            Ok(format!("# {rule} — A rule.\n")),
        );
    }
}

#[test]
fn a_pr_citing_a_rule_whose_file_is_in_the_registry_at_its_head_merges() {
    let mut w = World::new();
    citing(&mut w, "BR-ACME-001", &["BR-ACME-001"]);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(merged(&w), "{:?}", w.github_writes());
}

#[test]
fn a_pr_citing_a_rule_with_no_file_in_the_registry_is_held_and_told_so() {
    let mut w = World::new();
    citing(&mut w, "BR-ACME-002", &["BR-ACME-001"]);
    w.tick(false);
    assert!(!merged(&w));
    let said = w.github.state.borrow().comments[&(repo(), 7)]
        .as_ref()
        .unwrap()
        .iter()
        .map(|c| c.body.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(said.contains("`BR-ACME-002`"), "{said}");
    assert!(said.contains("`.spl-asdlc/business-rules/`"), "{said}");
}

/// The PR as it stands now, marked ready again by its implementer.
fn marked_ready(w: &World, number: u64) {
    let mut pr = w.open_pr(number).unwrap();
    pr.draft = false;
    w.open(pr);
}

/// A business-rule refusal is the implementer's to fix (ASDLC-PPSS): the PR
/// returns to draft and the ticket to In Progress, as for an unchecked box,
/// with the refusal said once on the ticket and on the PR. A failed comment
/// keeps the PR ready until both are said; the fixed PR, marked ready
/// again, merges.
#[test]
fn a_business_rule_refusal_returns_the_pr_to_draft_and_the_ticket_in_progress() {
    use crate::tracker::Tracker;
    let mut w = World::new();
    citing(&mut w, "BR-ACME-002", &["BR-ACME-001"]);
    w.tracker.fail_writes_starting_with("comment ABC-7");
    let (report, _) = w.tick(false);
    assert!(!report.ok());
    assert!(!merged(&w));
    assert!(!w.open_pr(7).unwrap().draft, "not hidden before it is said");
    w.tracker.clear_failing_writes();
    w.tick(false);
    assert!(w.open_pr(7).unwrap().draft, "{:?}", w.github_writes());
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::InProgress)
    );
    let comments = w.tracker.comments("ABC-7").unwrap();
    assert_eq!(comments.len(), 1, "{comments:?}");
    let said = &comments[0].body;
    assert!(
        said.contains("returns to its implementer as a draft"),
        "{said}"
    );
    assert!(said.contains("`BR-ACME-002`"), "{said}");
    assert!(said.contains("`.spl-asdlc/business-rules/`"), "{said}");
    assert!(pr_said(&w, 7, "`BR-ACME-002`"));
    // A draft is out of the flow: nothing more is said.
    w.tick(false);
    assert_eq!(w.tracker.comments("ABC-7").unwrap().len(), 1);
    // The rule file added, the PR marked ready: it merges.
    w.github.state.borrow_mut().files.insert(
        (
            repo(),
            "head-7".into(),
            ".spl-asdlc/business-rules/BR-ACME-002.md".into(),
        ),
        Ok("# BR-ACME-002 — A rule.\n".into()),
    );
    marked_ready(&w, 7);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(merged(&w), "{:?}", w.github_writes());
}

/// An unreadable registry is nobody's to fix: the PR stays ready and waits,
/// and the ticket is told once, then told it cleared.
#[test]
fn an_unreadable_registry_keeps_the_pr_ready_and_says_so_on_the_ticket() {
    use crate::tracker::Tracker;
    let mut w = World::new();
    citing(&mut w, "BR-ACME-001", &["BR-ACME-001"]);
    w.github.state.borrow_mut().dirs.insert(
        (repo(), "head-7".into(), ".spl-asdlc/business-rules".into()),
        Err(crate::github::ReadError::unreadable(
            "listing",
            "bad gateway",
        )),
    );
    w.tick(false);
    w.tick(false);
    assert!(!merged(&w));
    assert!(!w.open_pr(7).unwrap().draft);
    let comments = w.tracker.comments("ABC-7").unwrap();
    assert_eq!(comments.len(), 1, "{comments:?}");
    assert!(comments[0].body.contains("Business-rule merge block"));
    w.github.state.borrow_mut().dirs.remove(&(
        repo(),
        "head-7".into(),
        ".spl-asdlc/business-rules".into(),
    ));
    w.tick(false);
    let comments = w.tracker.comments("ABC-7").unwrap();
    assert!(comments[1].body.contains("cleared"), "{comments:?}");
    assert!(merged(&w));
}

#[test]
fn business_rule_refusals_are_independent_for_prs_on_the_same_ticket() {
    use crate::tracker::Tracker;
    let mut w = World::new();
    citing(&mut w, "BR-ACME-002", &["BR-ACME-001"]);
    let mut other = w.github.state.borrow().open_pulls[&repo()]
        .as_ref()
        .unwrap()[0]
        .clone();
    other.number = 8;
    other.url = other.url.replace("/pull/7", "/pull/8");
    w.tracker.link("ABC-7", &other.url);
    w.open(other);
    w.tick(false);
    w.tick(false);
    let comments = w.tracker.comments("ABC-7").unwrap();
    let returns: Vec<_> = comments
        .iter()
        .filter(|c| c.body.contains("returns to its implementer"))
        .collect();
    assert_eq!(returns.len(), 2, "{comments:?}");
    assert!(returns.iter().any(|c| {
        c.body
            .contains("pr=https://github.com/example-org/acme/pull/7")
            || c.body.contains("PR #7")
    }));
    assert!(returns.iter().any(|c| c.body.contains("PR #8")));
    assert!(w.open_pr(7).unwrap().draft && w.open_pr(8).unwrap().draft);
    assert!(!merged(&w));
}

#[test]
fn a_rule_stated_by_the_ticket_merges_once_its_pr_adds_the_rule_file() {
    let mut w = World::new();
    no_review(&mut w);
    ready_pr(&w);
    let description = COMPLETE
        .replace("- [ ] it is fast", "- [x] it is fast")
        .replace("No new rule.", "- Every export is signed.");
    crate::tracker::Tracker::update_description(&w.tracker, "ABC-7", &description).unwrap();
    w.github.state.borrow_mut().commits.insert(
        (repo(), "head-7".into()),
        Ok(crate::github::Commit {
            sha: "head-7".into(),
            message: "feat: sign exports".into(),
            committer_date: None,
            parents: Vec::new(),
        }),
    );
    w.tick(false);
    assert!(!merged(&w), "the PR adds no rule file");
    assert!(w.open_pr(7).unwrap().draft, "returned to its implementer");
    marked_ready(&w, 7);
    w.github.state.borrow_mut().pull_files.insert(
        (repo(), 7),
        Ok(vec![
            "src/lib.rs".into(),
            ".spl-asdlc/business-rules/BR-ACME-001.md".into(),
        ]),
    );
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(merged(&w), "{:?}", w.github_writes());
}

fn base_for_red(w: &World, head: &str, status: crate::github::CompareStatus) {
    use crate::github::{Commit, Comparison};
    let mut s = w.github.state.borrow_mut();
    s.commits.insert(
        (repo(), "main".into()),
        Ok(Commit {
            sha: "base-tip".into(),
            message: "base".into(),
            committer_date: None,
            parents: vec![],
        }),
    );
    s.compares.insert(
        (repo(), "base-tip".into(), head.into()),
        Ok(Comparison {
            status,
            ahead_by: 1,
            behind_by: 1,
            commits: vec![],
            files: vec![],
            files_cut: false,
            base_committed_at: None,
        }),
    );
}

#[test]
fn a_green_behind_pr_without_currency_requirement_merges_without_refresh() {
    let mut w = World::new();
    no_review(&mut w);
    w.config.review.require_up_to_date = false;
    let mut pr = ready_pr(&w);
    pr.merge_state = "BEHIND".into();
    w.open(pr);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(merged(&w));
    assert!(
        !w.github_writes()
            .iter()
            .any(|s| s.starts_with("update-branch"))
    );
}

#[test]
fn all_green_prs_merge_before_an_older_red_pr_is_refreshed() {
    let mut w = World::new();
    no_review(&mut w);
    w.config.review.require_up_to_date = false;
    for n in [3, 8, 9] {
        let mut pr = green(pull_request(n));
        if n == 3 {
            pr.checks[0].conclusion = Some("FAILURE".into());
        }
        w.ticket(&format!("ABC-{n}"), Status::InProgress, &pr);
        check_every_box(&w, &format!("ABC-{n}"));
        w.open(pr);
    }
    base_for_red(&w, "head-3", crate::github::CompareStatus::Diverged);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    let writes = w.github_writes();
    let refresh = writes
        .iter()
        .position(|s| s.starts_with("update-branch"))
        .unwrap();
    let merges: Vec<_> = writes
        .iter()
        .enumerate()
        .filter(|(_, s)| s.starts_with("merge "))
        .collect();
    assert_eq!(merges.len(), 2);
    assert!(merges.iter().all(|(i, _)| *i < refresh));
    // GitHub has not yet published its async update: the accepted head/base
    // marker prevents a second refresh on unchanged facts.
    w.tick(false);
    assert_eq!(
        w.github_writes()
            .iter()
            .filter(|s| s.starts_with("update-branch"))
            .count(),
        1
    );
}

#[test]
fn red_ci_with_current_base_returns_to_draft_with_diagnostics_once() {
    let mut w = World::new();
    no_review(&mut w);
    let mut pr = ready_pr(&w);
    pr.checks[0].conclusion = Some("FAILURE".into());
    pr.checks[0].details_url = Some("https://example.test/failed-check".into());
    w.open(pr);
    base_for_red(&w, "head-7", crate::github::CompareStatus::Ahead);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(!merged(&w));
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::InProgress)
    );
    assert!(
        w.github_writes()
            .iter()
            .any(|s| s == "draft-pull example-org/acme#7")
    );
    let s = w.github.state.borrow();
    let comments = s.comments.get(&(repo(), 7)).unwrap().as_ref().unwrap();
    assert!(
        comments
            .iter()
            .any(|c| c.body.contains("https://example.test/failed-check"))
    );
    drop(s);
    quiet(&w);
}

#[test]
fn a_conflicting_pr_returns_exact_paths_to_its_implementer_before_drafting() {
    let mut w = World::new();
    no_review(&mut w);
    let mut pr = ready_pr(&w);
    pr.mergeable = crate::github::Mergeable::Conflicting;
    w.open(pr);
    w.github.state.borrow_mut().conflict_files.insert(
        (repo(), 7),
        Ok(vec!["src/a file.rs".into(), "src/b.rs".into()]),
    );
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::InProgress)
    );
    assert!(
        w.github_writes()
            .iter()
            .any(|s| s == "draft-pull example-org/acme#7")
    );
    assert!(
        w.tracker
            .comments("ABC-7")
            .unwrap()
            .iter()
            .any(|c| c.body.contains("src/a file.rs") && c.body.contains("src/b.rs"))
    );
    quiet(&w);
}

#[test]
fn an_unreadable_conflict_preview_keeps_the_pr_visible_and_does_not_guess_files() {
    let mut w = World::new();
    no_review(&mut w);
    let mut pr = ready_pr(&w);
    pr.mergeable = crate::github::Mergeable::Conflicting;
    w.open(pr);
    let (report, _) = w.tick(false);
    assert!(!report.ok());
    assert!(
        !w.github_writes()
            .iter()
            .any(|s| s.starts_with("draft-pull"))
    );
    assert!(!merged(&w));
}

#[test]
fn a_refreshed_failed_pr_merges_when_its_new_head_turns_green() {
    let mut w = World::new();
    no_review(&mut w);
    w.config.review.require_up_to_date = false;
    let mut pr = ready_pr(&w);
    pr.checks[0].conclusion = Some("FAILURE".into());
    w.open(pr.clone());
    base_for_red(&w, "head-7", crate::github::CompareStatus::Diverged);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(!merged(&w));
    pr.head_sha = "refreshed-head".into();
    pr.checks[0].conclusion = Some("SUCCESS".into());
    w.open(pr);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(
        w.github_writes()
            .contains(&"merge example-org/acme#7 at refreshed-head squash".into())
    );
    assert_eq!(
        w.github_writes()
            .iter()
            .filter(|s| s.starts_with("update-branch"))
            .count(),
        1
    );
}

#[test]
fn no_branch_refresh_is_attempted_when_the_base_cannot_be_read() {
    let mut w = World::new();
    no_review(&mut w);
    let mut pr = ready_pr(&w);
    pr.checks[0].conclusion = Some("FAILURE".into());
    w.open(pr);
    let (report, _) = w.tick(false);
    assert!(!report.ok());
    assert!(
        !w.github_writes()
            .iter()
            .any(|s| s.starts_with("update-branch") || s.starts_with("draft-pull"))
    );
}

#[test]
fn automatic_refreshes_stop_after_three_trusted_attempts_even_if_main_moves() {
    let mut w = World::new();
    no_review(&mut w);
    let mut pr = ready_pr(&w);
    pr.checks[0].conclusion = Some("FAILURE".into());
    w.open(pr);
    base_for_red(&w, "head-7", crate::github::CompareStatus::Diverged);
    let comments = (0..3)
        .map(|n| crate::github::Comment {
            id: n,
            author: Some(Actor {
                login: bot("spl-asdlc"),
                is_bot: true,
            }),
            body: texts::marker(
                "ci-refresh",
                &[("head", &format!("old-head-{n}")), ("base", "old-base")],
            ),
            created_at: None,
            url: String::new(),
        })
        .collect();
    w.github
        .state
        .borrow_mut()
        .comments
        .insert((repo(), 7), Ok(comments));
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(
        !w.github_writes()
            .iter()
            .any(|s| s.starts_with("update-branch"))
    );
    assert!(
        w.github_writes()
            .contains(&"draft-pull example-org/acme#7".into())
    );
    assert!(
        w.tracker
            .comments("ABC-7")
            .unwrap()
            .iter()
            .any(|c| c.body.contains("limit (3)"))
    );
}

#[test]
fn a_failed_handback_comment_never_hides_the_pr() {
    let mut w = World::new();
    no_review(&mut w);
    let mut pr = ready_pr(&w);
    pr.checks[0].conclusion = Some("FAILURE".into());
    w.open(pr);
    base_for_red(&w, "head-7", crate::github::CompareStatus::Ahead);
    w.tracker.fail_writes_starting_with("comment ABC-7");
    let (report, _) = w.tick(false);
    assert!(!report.ok());
    assert!(
        !w.github_writes()
            .iter()
            .any(|s| s.starts_with("draft-pull"))
    );
}

// ---- ASDLC-SX97: a box checked after the merge moves the ticket on ----

/// The release tag `acme-v1.0.0` published, holding `merge_sha`.
fn shipped(w: &World, merge_sha: &str) {
    use crate::github::{CompareStatus, Comparison, GitRef, ObjectType};
    let mut s = w.github.state.borrow_mut();
    s.tags.insert(
        repo(),
        vec![GitRef {
            name: "acme-v1.0.0".into(),
            sha: "release-1".into(),
            object_type: ObjectType::Commit,
        }],
    );
    s.releases.insert(
        (repo(), "acme-v1.0.0".into()),
        Ok(crate::github::Release {
            id: 1,
            tag: "acme-v1.0.0".into(),
            url: "https://github.com/example-org/acme/releases/tag/acme-v1.0.0".into(),
            body: String::new(),
            draft: false,
            prerelease: false,
            published_at: None,
            author: None,
        }),
    );
    s.compares.insert(
        (repo(), merge_sha.into(), "acme-v1.0.0".into()),
        Ok(Comparison {
            status: CompareStatus::Ahead,
            ahead_by: 1,
            behind_by: 0,
            commits: vec![],
            files: vec![],
            files_cut: false,
            base_committed_at: None,
        }),
    );
}

/// The bridge's comments on a ticket that carry `marker`.
fn said(w: &World, key: &str, marker: &str) -> Vec<String> {
    crate::tracker::Tracker::comments(&w.tracker, key)
        .unwrap()
        .into_iter()
        .filter(|c| c.by_bridge && texts::has_marker(&c.body, marker))
        .map(|c| c.body)
        .collect()
}

/// PR #7 merged by the bridge while a box of ABC-7 is open: In Progress.
fn merged_with_a_box_open(w: &World) -> PullRequest {
    let pr = in_review(w, 7);
    w.open(approved(w, pr.clone()));
    w.tick(false);
    // A contract edited after merge (or a historical merge before the ready gate).
    crate::tracker::Tracker::update_description(&w.tracker, "ABC-7", COMPLETE).unwrap();
    crate::tracker::Tracker::set_status(&w.tracker, "ABC-7", Status::InProgress, None).unwrap();
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::InProgress)
    );
    pr
}

#[test]
fn a_box_checked_after_the_merge_moves_the_ticket_to_deploy_at_the_next_tick() {
    // AGFG-2B5W: merged with a box open, the box checked later.
    let w = World::new();
    let pr = merged_with_a_box_open(&w);
    // The box still open: it stays, and nothing is said.
    quiet(&w);
    check_every_box(&w, "ABC-7");
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::ToDeploy));
    let comments = said(&w, "ABC-7", &texts::settled_marker(&pr.url, "To Deploy"));
    assert_eq!(comments.len(), 1, "{comments:?}");
    assert!(
        comments[0].contains(&format!("after its PR {} was merged", pr.url)),
        "{}",
        comments[0]
    );
    assert!(comments[0].contains("state: To Deploy"), "{}", comments[0]);
    assert!(
        comments[0].contains("next: the release closure moves it to `Done`"),
        "{}",
        comments[0]
    );
    quiet(&w);
}

#[test]
fn a_ticket_whose_merge_already_shipped_goes_to_done_not_to_deploy() {
    // A release went out while the ticket waited In Progress.
    let w = World::new();
    let pr = merged_with_a_box_open(&w);
    shipped(&w, "merge-of-7");
    quiet(&w);
    check_every_box(&w, "ABC-7");
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::Done));
    let comments = said(&w, "ABC-7", &texts::settled_marker(&pr.url, "Done"));
    assert_eq!(comments.len(), 1, "{comments:?}");
    assert!(
        comments[0].contains("That PR already shipped in `acme-v1.0.0`."),
        "{}",
        comments[0]
    );
    quiet(&w);
}

#[test]
fn a_ticket_stranded_in_to_deploy_after_its_release_is_recovered() {
    let w = World::new();
    let pr = merged_with_a_box_open(&w);
    check_every_box(&w, "ABC-7");
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::ToDeploy));

    shipped(&w, "merge-of-7");
    crate::tracker::Tracker::record_pr_status(
        &w.tracker,
        "ABC-7",
        &pr.url,
        &crate::tracker::PrStatus::Released("acme-v1.0.0".into()),
    )
    .unwrap();
    let (report, _) = w.tick(false);

    assert!(report.ok(), "{report:?}");
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::Done));
    let comments = said(&w, "ABC-7", &texts::settled_marker(&pr.url, "Done"));
    assert_eq!(comments.len(), 1, "{comments:?}");
    assert!(
        comments[0].contains("That PR already shipped in `acme-v1.0.0`."),
        "{}",
        comments[0]
    );
}

#[test]
fn a_ticket_is_never_settled_in_a_release_whose_tag_or_release_is_gone() {
    // ASDLC-6B6M: a PR status recorded before a retraction still names the
    // release; its tag or its GitHub release is gone.
    for gone in ["release", "tag"] {
        let w = World::new();
        let pr = merged_with_a_box_open(&w);
        check_every_box(&w, "ABC-7");
        w.tick(false);
        assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::ToDeploy));
        shipped(&w, "merge-of-7");
        {
            let mut s = w.github.state.borrow_mut();
            match gone {
                "release" => s.releases.clear(),
                _ => s.tags.get_mut(&repo()).unwrap().clear(),
            }
        }
        crate::tracker::Tracker::record_pr_status(
            &w.tracker,
            "ABC-7",
            &pr.url,
            &crate::tracker::PrStatus::Released("acme-v1.0.0".into()),
        )
        .unwrap();
        let (report, _) = w.tick(false);
        assert!(report.ok(), "{gone}: {report:?}");
        assert_eq!(
            w.tracker.item("ABC-7").state.status,
            Some(Status::ToDeploy),
            "{gone}"
        );
        assert!(
            said(&w, "ABC-7", &texts::settled_marker(&pr.url, "Done")).is_empty(),
            "{gone}"
        );
    }
    // In Progress, its merge held by a tag whose release is gone: To
    // Deploy, for the release that ships it, never Done.
    let w = World::new();
    let pr = merged_with_a_box_open(&w);
    shipped(&w, "merge-of-7");
    w.github.state.borrow_mut().releases.clear();
    quiet(&w);
    check_every_box(&w, "ABC-7");
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::ToDeploy));
    assert_eq!(
        said(&w, "ABC-7", &texts::settled_marker(&pr.url, "To Deploy")).len(),
        1
    );
}

/// ABC-9 as the closure leaves it: shipped in `acme-v1.0.0`, sent back In
/// Progress with `description`'s box open.
fn sent_back_by_the_closure(w: &World, description: &str) -> PullRequest {
    let mut pr = pull_request(9);
    pr.state = PrState::Merged;
    pr.merged_at = crate::github::Timestamp::parse("2026-10-01T10:00:00Z");
    pr.merge_commit_sha = Some("merge-of-9".into());
    w.tracker
        .seed("ABC-9", "A ticket", description, Status::InProgress, &[]);
    w.tracker.link("ABC-9", &pr.url);
    for body in [
        texts::merged_comment(
            &pr.url,
            "main",
            &texts::MergedBy::Bridge {
                approved_by: None,
                up_to_date: false,
            },
            "To Deploy",
            "the closure",
        ),
        crate::method::done_gate::RETURNED_UNASSIGNED.to_string(),
    ] {
        crate::tracker::Tracker::comment(&w.tracker, "ABC-9", &body).unwrap();
    }
    w.github
        .state
        .borrow_mut()
        .merged_pulls
        .insert(repo(), Ok(vec![pr.clone()]));
    shipped(w, "merge-of-9");
    quiet(w);
    pr
}

#[test]
fn a_ticket_the_closure_sent_back_goes_to_done_once_its_box_is_checked() {
    let w = World::new();
    let pr = sent_back_by_the_closure(&w, COMPLETE);
    check_every_box(&w, "ABC-9");
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-9").state.status, Some(Status::Done));
    let comments = said(&w, "ABC-9", &texts::settled_marker(&pr.url, "Done"));
    assert_eq!(comments.len(), 1, "{comments:?}");
    assert!(
        comments[0].contains("already shipped in `acme-v1.0.0` and every box"),
        "{}",
        comments[0]
    );
    quiet(&w);
}

#[test]
fn a_ticket_the_closure_sent_back_waits_in_post_deploy_for_its_own_boxes() {
    let w = World::new();
    let with_post_deploy = format!("{COMPLETE}\n## Post deploy\n- [ ] it holds in production\n");
    let pr = sent_back_by_the_closure(&w, &with_post_deploy);
    let checked = with_post_deploy.replace("- [ ] it is fast", "- [x] it is fast");
    crate::tracker::Tracker::update_description(&w.tracker, "ABC-9", &checked).unwrap();
    w.tick(false);
    assert_eq!(
        w.tracker.item("ABC-9").state.status,
        Some(Status::PostDeploy),
        "never Done before its post-deploy boxes are checked"
    );
    assert_eq!(
        said(&w, "ABC-9", &texts::settled_marker(&pr.url, "Post Deploy")).len(),
        1
    );
    quiet(&w);
}

#[test]
fn a_shipped_ticket_citing_an_unknown_rule_stays_in_progress_and_says_so_once() {
    let w = World::new();
    let cites = COMPLETE.replace("No new rule.", "BR-ACME-001 applies.");
    let pr = sent_back_by_the_closure(&w, &cites);
    rule_at(&w, "acme-v1.0.0", "BR-ACME-002");
    let checked = cites.replace("- [ ] it is fast", "- [x] it is fast");
    crate::tracker::Tracker::update_description(&w.tracker, "ABC-9", &checked).unwrap();
    w.tick(false);
    assert_eq!(
        w.tracker.item("ABC-9").state.status,
        Some(Status::InProgress)
    );
    let comments = said(&w, "ABC-9", &texts::settled_marker(&pr.url, "In Progress"));
    assert_eq!(comments.len(), 1, "{comments:?}");
    assert!(comments[0].contains("`BR-ACME-001`"), "{}", comments[0]);
    quiet(&w);
    // The rule's file at the tag (the id was a typo): Done.
    rule_at(&w, "acme-v1.0.0", "BR-ACME-001");
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-9").state.status, Some(Status::Done));
}

fn rule_at(w: &World, rev: &str, id: &str) {
    w.github.state.borrow_mut().files.insert(
        (
            repo(),
            rev.into(),
            format!(".spl-asdlc/business-rules/{id}.md"),
        ),
        Ok(format!("# {id} — A rule.\n")),
    );
}

#[test]
fn a_merged_ticket_with_an_open_pr_is_left_to_the_pr_pass() {
    let w = World::new();
    merged_with_a_box_open(&w);
    // A second PR, sent back by the coordinator: the PR pass keeps the
    // ticket In Progress, and the settling does not move it past that PR.
    let mut second = green(pull_request(8));
    w.tracker.link("ABC-7", &second.url);
    second.reviews = vec![review(
        "coordinator-login",
        "CHANGES_REQUESTED",
        &second.head_sha,
        "redo",
    )];
    w.open(second);
    check_every_box(&w, "ABC-7");
    w.tick(false);
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::InProgress)
    );
    assert!(
        crate::tracker::Tracker::comments(&w.tracker, "ABC-7")
            .unwrap()
            .iter()
            .all(|c| !c.body.contains("spl-asdlc:settled")),
        "nothing settled while a PR of it is open"
    );
}

#[test]
fn a_complete_ticket_never_merged_is_left_in_progress() {
    let w = World::new();
    let all = COMPLETE.replace("- [ ] it is fast", "- [x] it is fast");
    w.tracker
        .seed("ABC-3", "A ticket", &all, Status::InProgress, &[]);
    quiet(&w);
    assert_eq!(
        w.tracker.item("ABC-3").state.status,
        Some(Status::InProgress)
    );
}

#[test]
fn a_cut_tick_retries_the_status_without_repeating_the_comment() {
    let w = World::new();
    let pr = merged_with_a_box_open(&w);
    check_every_box(&w, "ABC-7");
    w.tracker
        .fail_writes_starting_with("status ABC-7 To Deploy");
    let (report, _) = w.tick(false);
    assert!(!report.ok());
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::InProgress)
    );
    w.tracker.state.borrow_mut().failing_writes.clear();
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::ToDeploy));
    assert_eq!(
        said(&w, "ABC-7", &texts::settled_marker(&pr.url, "To Deploy")).len(),
        1,
        "said once"
    );
    quiet(&w);
}

#[test]
fn ready_requires_every_box_and_retries_on_the_same_head() {
    use crate::tracker::Tracker;
    let w = World::new();
    let mut pr = green(pull_request(7));
    w.ticket("ABC-7", Status::InReview, &pr);
    let partial = COMPLETE.replace("[x] it is fast", "[ ] it is fast");
    w.tracker.update_description("ABC-7", &partial).unwrap();
    pr.checks.clear(); // feedback must not wait for CI
    w.open(pr.clone());
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::InProgress)
    );
    assert!(
        w.github_writes()
            .iter()
            .any(|s| s == "draft-pull example-org/acme#7")
    );
    assert!(
        w.tracker
            .comments("ABC-7")
            .unwrap()
            .iter()
            .any(|c| c.body.contains("- [ ] it is fast"))
    );
    quiet(&w);
    // Re-ready without fixing the ticket is rejected again, without a push.
    w.open(pr.clone());
    w.tick(false);
    assert_eq!(
        w.github_writes()
            .iter()
            .filter(|s| *s == "draft-pull example-org/acme#7")
            .count(),
        2
    );
    check_every_box(&w, "ABC-7");
    w.open(green(pr));
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::InReview));
    assert!(!children_of(&w, "ABC-7").is_empty());
}

#[test]
fn ready_counts_unfinished_linked_children_but_exempts_post_deploy_and_fences() {
    use crate::tracker::Tracker;
    let w = World::new();
    let pr = green(pull_request(7));
    w.ticket("ABC-7", Status::InProgress, &pr);
    w.tracker
        .seed("ABC-8", "Task child", "", Status::InProgress, &[]);
    w.tracker.state.borrow_mut().set_parent("ABC-8", "ABC-7");
    let complete = COMPLETE.replace("[ ]", "[x]");
    let linked = format!("{complete}\n- [x] [task](https://tracker.test/ABC-8)\n");
    w.tracker.update_description("ABC-7", &linked).unwrap();
    let t = Tick {
        config: &w.config,
        repo: repo(),
        github: &w.github,
        tracker: &w.tracker,
        signal: &w.signal,
        github_login: bot("spl-asdlc"),
        now: crate::github::Timestamp::parse("2026-10-05T12:00:00Z").unwrap(),
        deadline: None,
        dry_run: false,
        method_texts: Default::default(),
        low_quota: false,
        forbidden_words: Vec::new(),
    };
    assert_eq!(
        merge::ready_missing(&t, &w.tracker.item("ABC-7")).unwrap(),
        vec!["- [x] [task](https://tracker.test/ABC-8)"]
    );
    w.tracker.set_status("ABC-8", Status::Done, None).unwrap();
    assert!(
        merge::ready_missing(&t, &w.tracker.item("ABC-7"))
            .unwrap()
            .is_empty()
    );
    w.tracker
        .set_status("ABC-8", Status::InProgress, None)
        .unwrap();
    let exempt = format!(
        "{complete}\n```md\n- [ ] example\n```\n## Post deploy\n- [x] [task](https://tracker.test/ABC-8)\n### Verify\n- [ ] later\n"
    );
    w.tracker.update_description("ABC-7", &exempt).unwrap();
    assert!(
        merge::ready_missing(&t, &w.tracker.item("ABC-7"))
            .unwrap()
            .is_empty()
    );
    w.tracker
        .update_description(
            "ABC-7",
            &format!("{exempt}\n## Other\n- [ ] still required"),
        )
        .unwrap();
    assert_eq!(
        merge::ready_missing(&t, &w.tracker.item("ABC-7")).unwrap(),
        vec!["- [ ] still required"]
    );
}

#[test]
fn unchecked_ready_contract_returns_unstarted_tickets_and_preserves_feedback_on_failure() {
    use crate::tracker::Tracker;
    for status in [
        Status::Backlog,
        Status::Ready,
        Status::InProgress,
        Status::InReview,
    ] {
        let w = World::new();
        let pr = green(pull_request(7));
        w.ticket("ABC-7", status, &pr);
        w.tracker
            .update_description("ABC-7", &COMPLETE.replace("[x]", "[ ]"))
            .unwrap();
        w.open(pr);
        w.tracker.fail_writes_starting_with("comment ABC-7");
        w.tick(false);
        assert!(
            !w.github_writes()
                .iter()
                .any(|s| s.starts_with("draft-pull")),
            "do not hide missing feedback"
        );
        w.tracker.state.borrow_mut().failing_writes.clear();
        let (report, _) = w.tick(false);
        assert!(report.ok(), "{report:?}");
        assert_eq!(
            w.tracker.item("ABC-7").state.status,
            Some(Status::InProgress)
        );
        assert!(
            w.github_writes()
                .iter()
                .any(|s| s.starts_with("draft-pull"))
        );
        quiet(&w);
    }
}

// ---- ASDLC-G8M2: a held contract asks the owner a decision ----

/// A green PR on a ticket with no `## Business rules` section, on a tracker
/// with decision requests and no review.
fn held_for_rules() -> World {
    let mut w = World::new();
    no_review(&mut w);
    w.tracker.decisions = true;
    ready_pr(&w);
    w.tracker.restyle("ABC-7", |d| {
        d.replace("## Business rules\nNo new rule.\n", "")
    });
    assert!(!crate::method::contract::has_contract(
        &w.tracker.item("ABC-7").description
    ));
    w
}

fn requests(w: &World) -> Vec<crate::tracker::Decision> {
    w.tracker.decisions_of("ABC-7")
}

#[test]
fn a_held_contract_raises_one_decision_request_naming_the_pr_and_the_gap() {
    let w = held_for_rules();
    w.tick(false);
    w.tick(false);
    assert!(!merged(&w));
    let rs = requests(&w);
    assert_eq!(
        rs.len(),
        1,
        "once per PR and per set of missing elements: {rs:?}"
    );
    let q = &rs[0].question;
    assert!(q.contains("PR #7"), "{q}");
    assert!(q.contains("no `## Business rules` section"), "{q}");
    assert!(q.contains("« No new rule. » (the default)"), "{q}");
    assert!(rs[0].is_open() && rs[0].by_bridge);
    // The request replaces the ticket comment; the PR keeps its own.
    let held: Vec<_> = w
        .tracker
        .comments("ABC-7")
        .unwrap()
        .into_iter()
        .filter(|c| c.body.contains("PR #7 is held"))
        .collect();
    assert!(held.is_empty(), "{held:?}");
    assert_eq!(
        w.github_writes()
            .iter()
            .filter(|l| l.starts_with("comment"))
            .count(),
        1
    );
}

#[test]
fn the_answer_no_new_rule_writes_the_declaration_and_the_pr_goes_on_at_the_same_tick() {
    let w = held_for_rules();
    w.tick(false);
    let id = requests(&w)[0].id.clone();
    w.tracker.answer_decision("ABC-7", &id, "no new rule");
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    let d = w.tracker.item("ABC-7").description;
    assert!(d.contains("## Business rules\n\nNo new rule.\n"), "{d}");
    assert!(crate::method::contract::has_contract(&d));
    assert!(merged(&w), "{:?}", w.github_writes());
    assert!(w.tracker.writes().contains(&"describe ABC-7".to_string()));
    assert_eq!(requests(&w).len(), 1, "no new request");
}

#[test]
fn another_answer_writes_nothing_and_says_once_that_the_pr_waits() {
    let w = held_for_rules();
    w.tick(false);
    let id = requests(&w)[0].id.clone();
    w.tracker
        .answer_decision("ABC-7", &id, "There is a rule, I will write it");
    w.tick(false);
    w.tick(false);
    assert!(!merged(&w));
    assert!(!w.tracker.writes().contains(&"describe ABC-7".to_string()));
    let waits: Vec<_> = w
        .tracker
        .comments("ABC-7")
        .unwrap()
        .into_iter()
        .filter(|c| c.by_bridge && c.body.contains("still waits for the contract"))
        .collect();
    assert_eq!(waits.len(), 1, "{waits:?}");
    assert_eq!(
        requests(&w).len(),
        1,
        "the answered request is not raised again"
    );
}

#[test]
fn the_request_is_withdrawn_once_the_contract_is_complete_by_another_way() {
    let w = held_for_rules();
    w.tick(false);
    assert!(requests(&w)[0].is_open());
    w.tracker.restyle("ABC-7", |d| {
        format!("{d}\n## Business rules\n- A new rule.\n")
    });
    w.tick(false);
    let rs = requests(&w);
    assert!(rs[0].withdrawn, "{rs:?}");
    assert_eq!(
        w.tracker
            .writes()
            .iter()
            .filter(|x| x.starts_with("withdraw decision"))
            .count(),
        1
    );
    assert!(!w.tracker.writes().contains(&"describe ABC-7".to_string()));
}

/// A missing goal is never written by the bridge: the answer « No new
/// rule. » fills only the rules, and a new request asks for the rest.
#[test]
fn a_missing_goal_is_only_asked_for() {
    let w = held_for_rules();
    w.tracker
        .restyle("ABC-7", |d| d.replace("## Goal", "## Context"));
    w.tick(false);
    let first = requests(&w);
    assert_eq!(first.len(), 1);
    assert!(
        !first[0].question.contains("(the default)"),
        "{}",
        first[0].question
    );
    assert!(first[0].question.contains("never writes a goal"));
    w.tracker.answer_decision("ABC-7", &first[0].id, "None.");
    w.tick(false);
    assert!(!merged(&w));
    let d = w.tracker.item("ABC-7").description;
    assert!(d.contains("No new rule."), "{d}");
    assert!(!d.contains("## Goal"), "{d}");
    let rs = requests(&w);
    assert_eq!(rs.len(), 2, "a request for the remaining gap: {rs:?}");
    assert!(rs[1].is_open() && rs[1].question.contains("`## Goal`"));
}

/// A tracker without decision requests keeps the comment on the ticket.
#[test]
fn a_tracker_without_decisions_keeps_the_comment() {
    let mut w = World::new();
    no_review(&mut w);
    ready_pr(&w);
    w.tracker.restyle("ABC-7", |d| {
        d.replace("## Business rules\nNo new rule.\n", "")
    });
    w.tick(false);
    assert!(requests(&w).is_empty());
    assert!(
        w.tracker
            .comments("ABC-7")
            .unwrap()
            .iter()
            .any(|c| c.body.contains("PR #7 is held"))
    );
}

/// An answer « No new rule. » to an earlier set of gaps is never applied
/// again: a section a person empties later is asked anew.
#[test]
fn an_answer_to_earlier_gaps_is_not_applied_again() {
    let w = held_for_rules();
    w.tracker
        .restyle("ABC-7", |d| d.replace("## Goal", "## Context"));
    w.tick(false);
    let first = requests(&w)[0].id.clone();
    w.tracker.answer_decision("ABC-7", &first, "No new rule.");
    w.tick(false);
    assert!(w.tracker.item("ABC-7").description.contains("No new rule."));
    // A person removes the section again, the goal still missing: the
    // same gaps as the answered request.
    w.tracker.restyle("ABC-7", |d| {
        d.replace("## Business rules\n\nNo new rule.\n", "")
    });
    assert!(
        !w.tracker
            .item("ABC-7")
            .description
            .contains("Business rules")
    );
    let describes = |w: &World| {
        w.tracker
            .writes()
            .iter()
            .filter(|x| *x == "describe ABC-7")
            .count()
    };
    w.tick(false);
    assert_eq!(describes(&w), 1, "{:?}", w.tracker.writes());
    assert!(!w.tracker.item("ABC-7").description.contains("No new rule."));
    assert!(requests(&w).last().unwrap().is_open(), "asked anew");
}

// ---- the contract check (ASDLC-57KZ, rules C9VD and M6TQ) ----

/// What the bridge last wrote to its contract check at `sha`.
fn contract_run(w: &World, sha: &str) -> Option<crate::github::NewCheckRun> {
    w.github
        .state
        .borrow()
        .check_runs
        .get(&(repo(), sha.to_string()))
        .and_then(|runs| runs.last().map(|(_, r)| r.clone()))
}

fn pr_said(w: &World, number: u64, text: &str) -> bool {
    w.github
        .state
        .borrow()
        .comments
        .get(&(repo(), number))
        .and_then(|c| c.as_ref().ok())
        .is_some_and(|c| c.iter().any(|c| c.body.contains(text)))
}

/// The contract variants of the conformance: a complete ticket, then one
/// gap each (every box ticked, so only the contract can hold the PR).
fn contract_variants() -> Vec<(&'static str, String)> {
    let all = COMPLETE.replace("- [ ] it is fast", "- [x] it is fast");
    vec![
        ("complete", all.clone()),
        ("no goal", all.replace("## Goal", "## Context")),
        (
            "empty goal",
            all.replace("## Goal\nIt works.\n", "## Goal\n"),
        ),
        (
            "no acceptance criteria",
            all.replace("## Acceptance criteria", "## Notes"),
        ),
        (
            "no acceptance box",
            all.replace("- [x] it works\n- [x] it is fast", "- it works"),
        ),
        (
            "no business rules",
            all.replace("## Business rules\nNo new rule.\n", ""),
        ),
        ("empty business rules", all.replace("No new rule.\n", "")),
    ]
}

/// One verdict (rule C9VD): for a complete ticket, each missing section and
/// a ticket not found, the check, the hold comment, the merge decision and
/// `ticket check` say the same thing.
#[test]
fn the_check_the_comment_the_merge_and_ticket_check_never_disagree() {
    use crate::method::contract::Verdict;
    for (case, description) in contract_variants() {
        let mut w = World::new();
        no_review(&mut w);
        ready_pr(&w);
        w.tracker.restyle("ABC-7", |_| description.clone());
        let (report, _) = w.tick(false);
        assert!(report.ok(), "{case}: {report:?}");

        let verdict = Verdict::of(Some(&description));
        let (cli, code) = verdict.ticket_check("ABC-7");
        let run = contract_run(&w, "head-7").unwrap_or_else(|| panic!("{case}: no check"));
        let held = !merged(&w);
        assert_eq!(held, verdict.holds(), "{case}: the merge decision");
        assert_eq!(code == 1, held, "{case}: ticket check exits {code}");
        assert_eq!(
            run.conclusion,
            if held { "failure" } else { "success" },
            "{case}"
        );
        assert_eq!(
            pr_said(&w, 7, "The contract of ABC-7 is incomplete"),
            held,
            "{case}: the hold comment"
        );
        for m in verdict.missing() {
            assert!(run.summary.contains(m), "{case}: the check lacks {m}");
            assert!(cli.contains(m), "{case}: ticket check lacks {m}");
            assert!(pr_said(&w, 7, m), "{case}: the comment lacks {m}");
        }
        if held {
            assert!(run.summary.contains("https://tracker.test/ABC-7"), "{case}");
            assert!(
                run.summary.contains("docs/reference/01-ticket-contract.md"),
                "{case}"
            );
        }
    }

    // A ticket not found: no check, no hold for the contract, and
    // `ticket check` exits 2.
    let mut w = World::new();
    no_review(&mut w);
    w.open(green(pull_request(7)));
    w.tick(false);
    assert!(contract_run(&w, "head-7").is_none());
    assert!(w.github.check_run_writes().is_empty());
    assert!(!pr_said(&w, 7, "The contract of"));
    assert!(pr_said(&w, 7, "No ticket is linked to this PR"));
    assert_eq!(Verdict::of(None).ticket_check("ABC-99").1, 2);
    assert!(!Verdict::of(None).holds());
}

#[test]
fn a_held_contract_turns_green_at_the_next_pass_once_the_ticket_is_completed() {
    let mut w = World::new();
    no_review(&mut w);
    ready_pr(&w);
    w.tracker.restyle("ABC-7", |d| {
        d.replace("## Business rules\nNo new rule.\n", "")
    });
    w.tick(false);
    assert!(!merged(&w));
    let run = contract_run(&w, "head-7").unwrap();
    assert_eq!(run.conclusion, "failure");
    assert!(run.summary.contains("no `## Business rules` section"));
    assert_eq!(
        w.github.check_run_writes(),
        vec!["create example-org/acme@head-7 spl-asdlc / contract failure"]
    );

    // Nothing changed: nothing written again.
    w.tick(false);
    assert_eq!(w.github.check_run_writes().len(), 1);

    // The ticket is completed, no new commit: green at the next pass, and
    // the PR goes on.
    check_every_box(&w, "ABC-7");
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    let writes = w.github.check_run_writes();
    assert_eq!(writes.len(), 2, "{writes:?}");
    assert!(
        writes[1].starts_with("update example-org/acme "),
        "{writes:?}"
    );
    assert!(
        writes[1].ends_with("spl-asdlc / contract success"),
        "{writes:?}"
    );
    assert_eq!(contract_run(&w, "head-7").unwrap().conclusion, "success");
    assert!(merged(&w), "{:?}", w.github_writes());
}

#[test]
fn a_new_head_commit_gets_the_contract_check_again() {
    let w = World::new();
    let pr = in_review(&w, 7);
    assert_eq!(contract_run(&w, "head-7").unwrap().conclusion, "success");
    w.tick(false);
    assert_eq!(
        w.github.check_run_writes().len(),
        1,
        "unchanged: written once"
    );
    let mut moved = green(pr);
    moved.head_sha = "head-8".into();
    w.open(moved);
    w.tick(false);
    assert_eq!(
        w.github.check_run_writes().last().unwrap(),
        "create example-org/acme@head-8 spl-asdlc / contract success"
    );
}

/// A terminal PR is history: the bridge must not create a check after the
/// close/merge event raced with the tick that first saw its head.
#[test]
fn a_closed_or_merged_pr_gets_no_contract_check() {
    for state in [PrState::Closed, PrState::Merged] {
        let w = World::new();
        let mut pr = green(pull_request(7));
        w.ticket("ABC-7", Status::InProgress, &pr);
        pr.state = state;
        let mut github = w.github.state.borrow_mut();
        github.open_pulls.insert(repo(), Ok(Vec::new()));
        match state {
            PrState::Closed => {
                github.closed_pulls.insert(repo(), Ok(vec![pr]));
            }
            PrState::Merged => {
                github.merged_pulls.insert(repo(), Ok(vec![pr]));
            }
            PrState::Open => unreachable!(),
        }
        drop(github);

        let (report, _) = w.tick(false);
        assert!(report.ok(), "{state:?}: {report:?}");
        assert!(
            w.github.check_run_writes().is_empty(),
            "{state:?}: {:?}",
            w.github.check_run_writes()
        );
    }
}

/// Rule M6TQ: the check informs, it never gates alone. A red contract check
/// left on a head whose ticket is complete holds nothing: the bridge reads
/// the contract itself, and turns the check green.
#[test]
fn a_red_contract_check_never_holds_a_pr_alone() {
    let mut w = World::new();
    no_review(&mut w);
    let mut pr = ready_pr(&w);
    pr.checks.push(CheckEntry {
        kind: CheckKind::Run,
        name: crate::method::contract::CONTRACT_CHECK.into(),
        workflow: None,
        status: Some("COMPLETED".into()),
        conclusion: Some("FAILURE".into()),
        started_at: None,
        details_url: None,
    });
    w.open(pr);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(merged(&w), "{:?}", w.github_writes());
    assert_eq!(
        w.github.check_run_writes(),
        vec!["create example-org/acme@head-7 spl-asdlc / contract success"]
    );
}

/// Without Checks: write, GitHub answers 403: the hold comment stays as it
/// was, no check is published, the pass says so once and does not fail.
#[test]
fn without_the_checks_permission_the_hold_comment_stays_and_the_pass_goes_on() {
    let mut w = World::new();
    no_review(&mut w);
    ready_pr(&w);
    w.tracker.restyle("ABC-7", |d| {
        d.replace("## Business rules\nNo new rule.\n", "")
    });
    let other = green(pull_request(8));
    w.ticket("ABC-8", Status::InProgress, &other);
    w.tracker
        .restyle("ABC-8", |d| d.replace("## Goal", "## Context"));
    w.open(other);
    w.github
        .fail_check_runs(Some(403), "Resource not accessible by integration");
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    let denied: Vec<_> = report
        .notes
        .iter()
        .filter(|n| n.contains("spl-asdlc / contract"))
        .collect();
    assert_eq!(denied.len(), 1, "said once: {:?}", report.notes);
    assert!(denied[0].contains("Checks: read and write"), "{denied:?}");
    assert!(
        w.github
            .check_run_writes()
            .iter()
            .all(|l| l.starts_with("REFUSED ")),
        "{:?}",
        w.github.check_run_writes()
    );
    assert_eq!(
        w.github.check_run_writes().len(),
        1,
        "not tried again in the pass"
    );
    assert!(contract_run(&w, "head-7").is_none());
    assert!(pr_said(&w, 7, "The contract of ABC-7 is incomplete"));
    assert!(pr_said(&w, 8, "The contract of ABC-8 is incomplete"));
    assert!(!merged(&w));
}

/// Another refusal is a failure like any write's: logged, retried at the
/// next tick.
#[test]
fn a_check_refused_for_another_reason_is_a_failure_retried_next_tick() {
    let mut w = World::new();
    no_review(&mut w);
    ready_pr(&w);
    w.tracker
        .restyle("ABC-7", |d| d.replace("## Goal", "## Context"));
    w.github.fail_check_runs(Some(502), "bad gateway");
    let (report, _) = w.tick(false);
    assert!(!report.ok());
    assert!(
        report
            .failures
            .iter()
            .any(|f| f.contains("create contract check")),
        "{report:?}"
    );
    assert!(pr_said(&w, 7, "The contract of ABC-7 is incomplete"));
}

/// The merges a tick asked of GitHub for PR #7, refused or not.
fn merge_attempts(w: &World) -> usize {
    w.github_writes()
        .iter()
        .filter(|l| {
            l.trim_start_matches("REFUSED ")
                .starts_with("merge example-org/acme#7 ")
        })
        .count()
}

const NO_WORKFLOWS: &str = "HTTP 405: refusing to allow a GitHub App to create or update workflow \
                            `.github/workflows/ci.yml` without `workflows` permission";

/// A merge GitHub refuses for good waits for a person, not the implementer
/// (ASDLC-PPSS): the ticket stays In Review and the PR ready, and the
/// ticket asks a decision request, once per head and answer; the merge that
/// succeeds later withdraws it.
#[test]
fn a_merge_refused_for_good_asks_a_decision_on_the_ticket_withdrawn_at_the_merge() {
    let mut w = World::new();
    w.tracker.decisions = true;
    no_review(&mut w);
    ready_pr(&w);
    w.github
        .fail_writes_starting_with("merge example-org/acme#7", Some(405), NO_WORKFLOWS);
    w.tick(false);
    let asked = |w: &World| {
        w.tracker
            .decisions_of("ABC-7")
            .into_iter()
            .filter(|d| {
                d.question
                    .contains("spl-asdlc:refused-ask pr=7 action=merge ")
            })
            .collect::<Vec<_>>()
    };
    let open = asked(&w);
    assert_eq!(open.len(), 1, "{:?}", w.tracker.decisions_of("ABC-7"));
    assert!(open[0].is_open());
    assert!(
        open[0].question.contains("Workflows permission"),
        "{}",
        open[0].question
    );
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::InReview));
    assert!(!w.open_pr(7).unwrap().draft);
    // Refused again with the same answer: not asked twice.
    w.later(3600);
    w.tick(false);
    assert_eq!(merge_attempts(&w), 2);
    assert_eq!(asked(&w).len(), 1);
    // The permission is granted: the merge withdraws the request.
    w.github.state.borrow_mut().failing_writes.clear();
    w.later(2 * 3600);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(merged(&w));
    let all = asked(&w);
    assert_eq!(all.len(), 1);
    assert!(all[0].withdrawn, "{all:?}");
}

/// On a tracker without decision requests, the same refusal is said on the
/// ticket, once.
#[test]
fn a_merge_refused_for_good_is_said_on_the_ticket_without_decision_requests() {
    use crate::tracker::Tracker;
    let mut w = World::new();
    no_review(&mut w);
    ready_pr(&w);
    w.github
        .fail_writes_starting_with("merge example-org/acme#7", Some(405), NO_WORKFLOWS);
    w.tick(false);
    w.later(3600);
    w.tick(false);
    let said: Vec<_> = w
        .tracker
        .comments("ABC-7")
        .unwrap()
        .into_iter()
        .filter(|c| c.body.contains("GitHub refused the merge of PR #7"))
        .collect();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].body.contains("a person with access"));
}

/// A merge GitHub refuses for good (a 405 for a missing permission) is not
/// tried again at every tick (ASDLC-7FV4): after a refusal it waits an hour,
/// then twice as long after each new refusal of the same answer, and says
/// so in every report and once on the PR, with its remedy.
#[test]
fn a_merge_refused_for_good_is_backed_off_an_hour_then_doubling() {
    let mut w = World::new();
    no_review(&mut w);
    ready_pr(&w);
    w.github
        .fail_writes_starting_with("merge example-org/acme#7", Some(405), NO_WORKFLOWS);
    let (report, _) = w.tick(false);
    assert_eq!(merge_attempts(&w), 1);
    let failure = report
        .failures
        .iter()
        .find(|f| f.contains("merge"))
        .expect("the refusal is a failure of this tick");
    assert!(failure.contains("Workflows permission"), "{failure}");
    let said = |w: &World| {
        w.github
            .state
            .borrow()
            .comments
            .get(&(repo(), 7))
            .and_then(|c| c.as_ref().ok())
            .map(|c| {
                c.iter()
                    .filter(|c| c.body.contains("GitHub refused the merge of this PR"))
                    .count()
            })
            .unwrap_or_default()
    };
    assert_eq!(said(&w), 1, "said on the PR");
    assert!(pr_said(&w, 7, "Workflows permission (read and write)"));

    // Every tick of the next hour: no merge asked, the report says why.
    for _ in 0..3 {
        w.later(15 * 60 - 1);
        let (report, _) = w.tick(false);
        assert!(report.ok(), "{report:?}");
        assert_eq!(merge_attempts(&w), 1, "{:?}", w.github_writes());
        let line = report
            .waiting_lines()
            .into_iter()
            .find(|l| l.starts_with("waiting: pr#7"))
            .expect("the PR waits");
        assert!(
            line.contains("GitHub refused its merge at this head (HTTP 405")
                && line.contains("tried again after 2026-10-05T13:00:00Z"),
            "{line}"
        );
    }
    // The hour is over: tried again, refused again, said once on the PR.
    w.later(3600);
    w.tick(false);
    assert_eq!(merge_attempts(&w), 2);
    assert_eq!(said(&w), 1, "the same answer at the same head is said once");
    // Two hours now.
    w.later(2 * 3600 - 60);
    w.tick(false);
    assert_eq!(merge_attempts(&w), 2, "the delay doubled");
    w.later(60);
    w.tick(false);
    assert_eq!(merge_attempts(&w), 3);
    // The permission is granted: the next try merges.
    w.github.state.borrow_mut().failing_writes.clear();
    w.later(4 * 3600);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(merged(&w), "{:?}", w.github_writes());
}

/// A new head is another merge: tried at once, whatever the back-off of
/// the previous one.
#[test]
fn a_new_head_resets_the_back_off() {
    let mut w = World::new();
    no_review(&mut w);
    let pr = ready_pr(&w);
    w.github.fail_writes_starting_with(
        "merge example-org/acme#7",
        Some(403),
        "HTTP 403: Repository rule violations found",
    );
    w.tick(false);
    assert_eq!(merge_attempts(&w), 1);
    w.later(60);
    w.tick(false);
    assert_eq!(merge_attempts(&w), 1, "backed off at the same head");
    let mut pushed = pr.clone();
    pushed.head_sha = "head-7b".into();
    w.open(pushed);
    w.later(60);
    w.tick(false);
    assert_eq!(merge_attempts(&w), 2, "{:?}", w.github_writes());
    assert!(
        w.github_writes()
            .contains(&"REFUSED merge example-org/acme#7 at head-7b squash".to_string())
    );
}

/// A transient error (a 5xx, a secondary rate limit, a PR not mergeable yet,
/// a moved base) is retried at the next tick, as before.
#[test]
fn a_transient_refusal_is_retried_at_the_next_tick() {
    for (status, detail) in [
        (Some(502), "HTTP 502: bad gateway"),
        (
            Some(403),
            "HTTP 403: You have exceeded a secondary rate limit",
        ),
        (None, "timed out"),
        // GitHub says so while it computes mergeability after a push or a
        // check turning green: backing it off would delay a normal merge.
        (Some(405), "HTTP 405: Pull Request is not mergeable"),
        (
            Some(405),
            "HTTP 405: Base branch was modified. Review and try the merge again.",
        ),
    ] {
        let mut w = World::new();
        no_review(&mut w);
        ready_pr(&w);
        w.github
            .fail_writes_starting_with("merge example-org/acme#7", status, detail);
        w.tick(false);
        w.later(60);
        let (report, _) = w.tick(false);
        assert!(!report.ok(), "{report:?}");
        assert_eq!(merge_attempts(&w), 2, "{detail}: {:?}", w.github_writes());
        assert!(
            !pr_said(&w, 7, "GitHub refused the merge"),
            "{detail}: nothing said on the PR"
        );
    }
}

/// A branch update GitHub refuses for good is backed off like a merge.
#[test]
fn a_branch_update_refused_for_good_is_backed_off() {
    let mut w = World::new();
    no_review(&mut w);
    w.config.review.require_up_to_date = true;
    let mut pr = ready_pr(&w);
    pr.merge_state = "BEHIND".into();
    w.open(pr);
    w.github.fail_writes_starting_with(
        "update-branch example-org/acme#7",
        Some(403),
        "HTTP 403: Resource not accessible by integration",
    );
    let updates = |w: &World| {
        w.github_writes()
            .iter()
            .filter(|l| l.contains("update-branch example-org/acme#7"))
            .count()
    };
    w.tick(false);
    assert_eq!(updates(&w), 1, "{:?}", w.github_writes());
    w.later(60);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(updates(&w), 1, "{:?}", w.github_writes());
    assert!(
        report
            .waiting_lines()
            .iter()
            .any(|l| l.contains("GitHub refused its update branch at this head")),
        "{:?}",
        report.waiting_lines()
    );
    assert!(pr_said(&w, 7, "`spl-asdlc doctor` names it"));
    w.later(3600);
    w.tick(false);
    assert_eq!(updates(&w), 2);
}

/// The contract check GitHub refuses with a 403 is not tried again in the
/// next passes for an hour, on any PR of the repository.
#[test]
fn a_contract_check_refused_for_good_is_backed_off_for_the_repository() {
    let mut w = World::new();
    no_review(&mut w);
    ready_pr(&w);
    w.tracker
        .restyle("ABC-7", |d| d.replace("## Goal", "## Context"));
    w.github.fail_check_runs(
        Some(403),
        "HTTP 403: Resource not accessible by integration",
    );
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(w.github.check_run_writes().len(), 1);
    w.later(60);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(w.github.check_run_writes().len(), 1, "backed off");
    assert!(
        report
            .notes
            .iter()
            .any(|n| n.contains("spl-asdlc / contract") && n.contains("tried again after")),
        "{:?}",
        report.notes
    );
    w.later(3600);
    w.tick(false);
    assert_eq!(w.github.check_run_writes().len(), 2, "tried after the hour");
}

#[path = "approval_notice_tests.rs"]
mod approval_notice_tests;

// K8RM: independent consolidation of a coordinator's own PR.
fn independent_world() -> World {
    let mut w = World::new();
    w.config.review.coordinators = vec!["app/first-agent".into(), "app/second-agent".into()];
    w.config.review.coordinator_assignees = [
        (bot("first-agent"), "first-participant".into()),
        (bot("second-agent"), "second-participant".into()),
    ]
    .into();
    w.config.review.coordinator_assignee = Some("first-participant".into());
    for name in ["first-participant", "second-participant", "owner-handle"] {
        w.tracker
            .state
            .borrow_mut()
            .users
            .push(crate::tracker::User {
                id: format!("u-{name}"),
                name: name.into(),
            });
    }
    w
}

fn coordinator_authored_round(w: &World) -> PullRequest {
    let mut pr = green(pull_request(7));
    pr.author = Some(Actor {
        login: bot("FIRST-AGENT"),
        is_bot: true,
    });
    w.ticket("ABC-7", Status::InProgress, &pr);
    check_every_box(w, "ABC-7");
    w.open(pr.clone());
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    w.open_pr(7).unwrap_or(pr)
}

#[test]
fn a_coordinator_author_gets_another_agent_whose_head_approval_merges() {
    let w = independent_world();
    let mut pr = coordinator_authored_round(&w);
    assert_eq!(
        consolidation(&w, "ABC-7", &pr).assignee.unwrap().name,
        "second-participant"
    );
    pr.reviews = angle_reviews(&w, &pr);
    pr.reviews
        .push(review(&bot("second-agent"), "APPROVED", "older", "ok"));
    w.open(pr.clone());
    w.tick(false);
    assert!(!merged(&w), "older approval cannot merge");
    pr.reviews
        .push(review(&bot("second-agent"), "APPROVED", &pr.head_sha, "ok"));
    w.open(pr);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(merged(&w));
}

#[test]
fn an_ordinary_author_keeps_the_designated_coordinator_with_a_map() {
    let w = independent_world();
    let pr = in_review(&w, 7);
    assert_eq!(
        consolidation(&w, "ABC-7", &pr).assignee.unwrap().name,
        "first-participant"
    );
    quiet(&w);
}

#[test]
fn an_existing_self_consolidation_is_reassigned_once() {
    use crate::tracker::Tracker;
    let w = independent_world();
    let pr = coordinator_authored_round(&w);
    let item = consolidation(&w, "ABC-7", &pr);
    let author = w.tracker.user("first-participant").unwrap();
    w.tracker.assign(&item.key, Some(&author)).unwrap();
    w.tick(false);
    assert_eq!(
        w.tracker.item(&item.key).assignee.unwrap().name,
        "second-participant"
    );
    quiet(&w);
}

#[test]
fn an_unmapped_independent_agent_does_not_escalate_to_the_owner() {
    let mut w = independent_world();
    w.config
        .review
        .coordinator_assignees
        .remove(&bot("second-agent"));
    let mut pr = green(pull_request(7));
    pr.author = Some(Actor {
        login: bot("first-agent"),
        is_bot: true,
    });
    w.ticket("ABC-7", Status::InProgress, &pr);
    w.open(pr);
    let (report, _) = w.tick(false);
    assert!(!report.ok());
    assert!(
        children_of(&w, "ABC-7")
            .iter()
            .all(|c| !c.title.contains("Consolidation"))
    );
}

#[test]
fn a_single_agent_routes_to_the_owner_and_explains_once_across_heads() {
    let mut w = independent_world();
    w.config.review.coordinators = vec!["app/first-agent".into()];
    let mut pr = coordinator_authored_round(&w);
    assert_eq!(
        consolidation(&w, "ABC-7", &pr).assignee.unwrap().name,
        "owner-handle"
    );
    pr.reviews = angle_reviews(&w, &pr);
    w.open(pr.clone());
    w.tick(false);
    let count = || {
        w.github.state.borrow().comments[&(repo(), 7)]
            .as_ref()
            .unwrap()
            .iter()
            .filter(|c| c.body.contains("spl-asdlc:author-coordinator"))
            .count()
    };
    assert_eq!(count(), 1);
    quiet(&w);
    pr.head_sha = "a-new-full-head".into();
    w.open(pr.clone());
    w.tick(false);
    pr.reviews = angle_reviews(&w, &pr);
    w.open(pr);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(
        report
            .waiting_lines()
            .iter()
            .any(|line| line.contains("no coordinator approval")),
        "{report:?}"
    );
    assert_eq!(count(), 1);
}

#[test]
fn a_person_never_substitutes_for_an_unmapped_independent_agent() {
    let mut w = independent_world();
    w.config
        .review
        .coordinators
        .push("person-coordinator".into());
    w.config
        .review
        .coordinator_assignees
        .remove(&bot("second-agent"));
    w.config
        .review
        .coordinator_assignees
        .insert("person-coordinator".into(), "owner-handle".into());
    let mut pr = green(pull_request(7));
    pr.author = Some(Actor {
        login: bot("first-agent"),
        is_bot: true,
    });
    w.ticket("ABC-7", Status::InProgress, &pr);
    w.open(pr);
    let (report, _) = w.tick(false);
    assert!(!report.ok());
    assert!(
        children_of(&w, "ABC-7")
            .iter()
            .all(|c| !c.title.contains("Consolidation"))
    );
}

#[test]
fn the_owners_head_approval_counts_only_when_no_independent_agent_exists() {
    for single in [false, true] {
        let mut w = independent_world();
        w.config.owner.github_login = Some("owner-login".into());
        if single {
            w.config.review.coordinators = vec!["app/first-agent".into()];
        }
        let mut pr = coordinator_authored_round(&w);
        pr.reviews = angle_reviews(&w, &pr);
        pr.reviews
            .push(review("owner-login", "APPROVED", "older", "ok"));
        w.open(pr.clone());
        w.tick(false);
        assert!(!merged(&w));
        pr.reviews
            .push(review("owner-login", "APPROVED", &pr.head_sha, "ok"));
        w.open(pr);
        let (report, _) = w.tick(false);
        assert!(report.ok(), "{report:?}");
        assert_eq!(merged(&w), single);
    }
}

// ---- rule L3HU: a ticket waiting for its angle reviews is blocked by them ----

impl World {
    /// A world whose tracker keeps implementation blocks, listed among
    /// `blocked_by` too when `livela_shaped` (ASDLC-QFSB).
    fn with_implementation_blocks(livela_shaped: bool) -> World {
        let mut w = World::new();
        w.tracker.implementation_blocks = true;
        w.tracker.implementation_in_blocked_by = livela_shaped;
        w
    }

    /// What keeps `key` from being served, as a tracker with implementation
    /// blocks reads it: a release block of an item not resolved, an
    /// implementation block of an item before To Deploy. Sorted.
    fn holding(&self, key: &str) -> Vec<String> {
        let rel = crate::tracker::Tracker::relations(&self.tracker, key).unwrap();
        let state = |k: &str| self.tracker.item(k).state;
        let implementation = |k: &str| rel.blocked_by_implementation.iter().any(|r| r.other == k);
        let mut out: Vec<String> = rel
            .blocked_by
            .iter()
            .filter(|r| !implementation(&r.other) && !state(&r.other).is_resolved())
            .chain(rel.blocked_by_implementation.iter().filter(|r| {
                !matches!(
                    state(&r.other).status,
                    Some(Status::ToDeploy | Status::PostDeploy | Status::Done | Status::Canceled)
                )
            }))
            .map(|r| r.other.clone())
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// Every item that blocks `key`, of either kind, whatever its state.
    fn related_blockers(&self, key: &str) -> Vec<String> {
        let rel = crate::tracker::Tracker::relations(&self.tracker, key).unwrap();
        let mut out: Vec<String> = rel
            .blocked_by
            .into_iter()
            .chain(rel.blocked_by_implementation)
            .map(|r| r.other)
            .collect();
        out.sort();
        out.dedup();
        out
    }
}

/// The angle sub-items of the PR's round at its current head, sorted.
fn head_angles(w: &World, ticket: &str, pr: &PullRequest) -> Vec<String> {
    let scope = texts::round_scope(&pr.url, &pr.head_sha);
    let mut angles: Vec<String> = children_of(w, ticket)
        .into_iter()
        .filter(|c| {
            matches!(
                texts::bridge_item(&c.description, c.parent.as_deref()),
                Some(BridgeItem::Angle { scope: s, .. }) if s == scope
            )
        })
        .map(|c| c.key)
        .collect();
    angles.sort();
    angles
}

#[test]
fn a_ticket_is_not_served_while_its_angle_reviews_are_open_and_served_again_once_they_are_done() {
    use crate::tracker::Tracker;
    for livela_shaped in [false, true] {
        let w = World::with_implementation_blocks(livela_shaped);
        let pr = in_review(&w, 7);
        let angles = head_angles(&w, "ABC-7", &pr);
        assert!(!angles.is_empty());
        // Blocked through the implementation, by the angles only.
        let implementation: Vec<String> = w
            .tracker
            .relations("ABC-7")
            .unwrap()
            .blocked_by_implementation
            .into_iter()
            .map(|r| r.other)
            .collect();
        assert_eq!(implementation, angles, "livela_shaped={livela_shaped}");
        assert_eq!(
            w.holding("ABC-7"),
            angles,
            "not served while the review is pending"
        );
        let relates = w
            .tracker
            .writes()
            .into_iter()
            .filter(|l| l.contains("BlocksImplementation ABC-7"))
            .count();
        assert_eq!(relates, angles.len(), "one block per angle");
        quiet(&w);

        // The reviews are done: nothing holds the ticket, and the bridge
        // leaves no relation behind.
        for a in &angles {
            w.tracker.set_status(a, Status::Done, None).unwrap();
        }
        assert!(w.holding("ABC-7").is_empty(), "served again");
        let (report, _) = w.tick(false);
        assert!(report.ok(), "{report:?}");
        assert!(w.related_blockers("ABC-7").is_empty());
        quiet(&w);
    }
}

#[test]
fn a_new_round_moves_the_tickets_block_to_its_own_angles_and_leaves_no_relation_behind() {
    for livela_shaped in [false, true] {
        let w = World::with_implementation_blocks(livela_shaped);
        let mut pr = green(pull_request(7));
        w.ticket("ABC-1", Status::InProgress, &pr);
        w.open(pr.clone());
        assert!(w.tick(false).0.ok());
        let old = head_angles(&w, "ABC-1", &pr);
        assert_eq!(w.holding("ABC-1"), old);
        // A conflict sends the PR back: its implementer is served the ticket.
        pr.mergeable = crate::github::Mergeable::Conflicting;
        w.open(pr.clone());
        w.github
            .state
            .borrow_mut()
            .conflict_files
            .insert((repo(), 7), Ok(vec!["src/lib.rs".into()]));
        assert!(w.tick(false).0.ok());
        assert_eq!(
            w.tracker.item("ABC-1").state.status,
            Some(Status::InProgress)
        );
        assert!(
            w.related_blockers("ABC-1").is_empty(),
            "back to its implementer, no review holds it"
        );
        // A new head opens a new round: the ticket waits for it alone.
        pr.mergeable = crate::github::Mergeable::Mergeable;
        pr.draft = false;
        pr.head_sha = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into();
        w.open(pr.clone());
        assert!(w.tick(false).0.ok());
        let new = head_angles(&w, "ABC-1", &pr);
        assert!(new.iter().all(|k| !old.contains(k)));
        assert_eq!(
            w.related_blockers("ABC-1"),
            new,
            "livela_shaped={livela_shaped}"
        );
        assert_eq!(w.holding("ABC-1"), new);
        quiet(&w);
    }
}

#[test]
fn a_superseded_rounds_block_left_on_the_ticket_is_removed() {
    use crate::tracker::{RelationKind, Tracker};
    let w = World::with_implementation_blocks(true);
    let mut pr = green(pull_request(7));
    w.ticket("ABC-1", Status::InProgress, &pr);
    w.open(pr.clone());
    assert!(w.tick(false).0.ok());
    let old = head_angles(&w, "ABC-1", &pr);
    // A new head reaches its round while the old round still blocks the
    // ticket (a block laid by hand, or one a send-back failed to remove).
    pr.head_sha = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into();
    w.tracker
        .set_status("ABC-1", Status::InProgress, None)
        .unwrap();
    w.open(pr.clone());
    assert!(w.tick(false).0.ok());
    let new = head_angles(&w, "ABC-1", &pr);
    for a in &old {
        assert_eq!(w.tracker.item(a).state.status, Some(Status::Canceled));
    }
    assert_eq!(w.related_blockers("ABC-1"), new, "no orphan relation");
    // An old angle's block laid again by hand goes at the next tick.
    w.tracker
        .relate(&old[0], "ABC-1", RelationKind::BlocksImplementation)
        .unwrap();
    assert!(w.tick(false).0.ok());
    assert_eq!(w.related_blockers("ABC-1"), new);
    quiet(&w);
}

#[test]
fn a_block_already_on_the_ticket_is_kept_with_its_kind_and_never_doubled() {
    use crate::tracker::{RelationKind, Tracker};
    let w = World::with_implementation_blocks(false);
    let pr = in_review(&w, 7);
    let angles = head_angles(&w, "ABC-7", &pr);
    // A person turned one angle's block into a release block.
    for r in w
        .tracker
        .relations("ABC-7")
        .unwrap()
        .blocked_by_implementation
    {
        if r.other == angles[0] {
            w.tracker.unrelate(&r.id).unwrap();
        }
    }
    w.tracker
        .relate(&angles[0], "ABC-7", RelationKind::Blocks)
        .unwrap();
    quiet(&w);
    let rel = w.tracker.relations("ABC-7").unwrap();
    assert_eq!(
        rel.blocked_by
            .iter()
            .map(|r| r.other.clone())
            .collect::<Vec<_>>(),
        vec![angles[0].clone()],
        "its kind is kept"
    );
    assert!(
        !rel.blocked_by_implementation
            .iter()
            .any(|r| r.other == angles[0]),
        "never doubled"
    );
}

#[test]
fn a_ticket_sent_back_for_changes_is_no_longer_held_by_its_open_angles() {
    let w = World::with_implementation_blocks(true);
    let mut pr = in_review(&w, 7);
    assert!(!w.holding("ABC-7").is_empty());
    pr.reviews = vec![review(
        "coordinator-login",
        "CHANGES_REQUESTED",
        &pr.head_sha,
        "redo",
    )];
    w.open(pr);
    assert!(w.tick(false).0.ok());
    assert_eq!(
        w.tracker.item("ABC-7").state.status,
        Some(Status::InProgress)
    );
    assert!(
        w.related_blockers("ABC-7").is_empty(),
        "its implementer's turn"
    );
    quiet(&w);
}

#[test]
fn without_implementation_blocks_the_ticket_gets_no_block_from_its_angles() {
    let w = World::new();
    in_review(&w, 7);
    assert!(w.related_blockers("ABC-7").is_empty());
    assert!(
        !w.tracker
            .writes()
            .iter()
            .any(|l| l.contains("ABC-7") && l.starts_with("relate") && l.ends_with("ABC-7"))
    );
}

// ---- ASDLC-7YSN: a held PR at a new head always has someone served ----

fn open_thread() -> ReviewThread {
    ReviewThread {
        resolved: false,
        outdated: false,
        path: Some("package-lock.json".into()),
    }
}

fn reopened_comments(w: &World, key: &str) -> usize {
    crate::tracker::Tracker::comments(&w.tracker, key)
        .unwrap()
        .iter()
        .filter(|c| c.body.contains("spl-asdlc:consolidation-reopened"))
        .count()
}

fn stranded_requests(w: &World, key: &str) -> Vec<crate::tracker::Decision> {
    w.tracker
        .decisions_of(key)
        .into_iter()
        .filter(|d| d.question.contains("spl-asdlc:review-stranded"))
        .collect()
}

fn stranded_on_pr(w: &World) -> usize {
    w.github_writes()
        .iter()
        .filter(|l| l.starts_with("comment ") && l.contains("spl-asdlc:review-stranded"))
        .count()
}

/// A round whose coordinator requested changes at the first head, with a
/// blocker thread left open, and closed its consolidation item: the
/// observed case before the implementer pushes (ASDLC-7YSN).
fn sent_back_round(w: &World) -> (PullRequest, String) {
    let mut pr = in_review(w, 7);
    check_every_box(w, "ABC-7");
    let (consolidation, _) = round_keys(w, "ABC-7", &pr);
    pr.reviews = angle_reviews(w, &pr);
    pr.reviews.push(review(
        "coordinator-login",
        "CHANGES_REQUESTED",
        &pr.head_sha,
        "confirmed blocker",
    ));
    pr.threads = vec![open_thread()];
    w.tracker.moved_by_someone(&consolidation, Status::Done);
    (pr, consolidation)
}

/// The fix pushed at a new head while the ticket is still In Review: the
/// coordinator's request for changes stands from the older head, and the
/// consolidation item is closed. It is served again at the new head, once.
#[test]
fn a_request_for_changes_from_an_older_head_serves_the_consolidation_again_once() {
    let w = World::new();
    let (mut pr, consolidation) = sent_back_round(&w);
    pr.head_sha = "head-7b".into();
    w.open(pr.clone());
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::InReview));
    assert_eq!(
        w.tracker.item(&consolidation).state.status,
        Some(Status::Ready)
    );
    assert_eq!(reopened_comments(&w, &consolidation), 1);
    assert_eq!(stranded_on_pr(&w), 0, "someone is served: no signal");
    assert!(!merged(&w));
    // Open, it is left to its coordinator.
    quiet(&w);
}

/// The consolidation served again at this head is closed while the PR is
/// still held: the bridge does not reopen it twice, it says so on the PR
/// and on the ticket, once per head.
#[test]
fn a_consolidation_closed_again_at_the_same_head_is_signalled_not_left_silent() {
    let mut w = World::new();
    w.tracker.decisions = true;
    let (mut pr, consolidation) = sent_back_round(&w);
    pr.head_sha = "head-7b".into();
    w.open(pr.clone());
    w.tick(false);
    w.tracker.moved_by_someone(&consolidation, Status::Done);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert_eq!(
        w.tracker.item(&consolidation).state.status,
        Some(Status::Done)
    );
    assert_eq!(reopened_comments(&w, &consolidation), 1);
    let rs = stranded_requests(&w, "ABC-7");
    assert_eq!(rs.len(), 1, "{rs:?}");
    assert!(rs[0].is_open() && rs[0].by_bridge);
    assert!(rs[0].question.contains("PR #7"), "{}", rs[0].question);
    assert!(
        rs[0].question.contains(&consolidation),
        "{}",
        rs[0].question
    );
    assert_eq!(stranded_on_pr(&w), 1);
    quiet(&w);
    // A new head: the consolidation is served again there, and the
    // request of the older head is withdrawn once the PR can merge.
    pr.head_sha = "head-7c".into();
    pr.reviews = angle_reviews(&w, &pr);
    pr.reviews
        .push(review("coordinator-login", "APPROVED", &pr.head_sha, "ok"));
    pr.threads.clear();
    w.open(pr);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    let rs = stranded_requests(&w, "ABC-7");
    assert!(rs.iter().all(|d| !d.is_open()), "{rs:?}");
}

/// The observed case (ASDLC-7YSN): a round opened under a configuration
/// that had a review angle, which the project then removed. The fix comes
/// back ready and green at a new head; the blocker thread of the older head
/// is still open, so the PR cannot merge on its CI alone. The round's
/// consolidation is served again, and kept, not canceled as no longer asked.
#[test]
fn a_pr_with_no_angle_left_and_an_open_thread_of_an_older_round_serves_its_consolidation() {
    let mut w = World::new();
    let (mut pr, consolidation) = sent_back_round(&w);
    // The coordinator's request was dismissed; the thread stays open.
    pr.reviews.retain(|r| r.state != "CHANGES_REQUESTED");
    w.tick(false);
    no_review(&mut w);
    crate::tracker::Tracker::set_status(&w.tracker, "ABC-7", Status::InProgress, None).unwrap();
    pr.head_sha = "head-7b".into();
    w.open(pr.clone());
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(!merged(&w));
    assert_eq!(
        w.tracker.item(&consolidation).state.status,
        Some(Status::Ready)
    );
    assert_eq!(reopened_comments(&w, &consolidation), 1);
    // Not canceled at the next tick as no longer asked: it is the one
    // served to handle the thread.
    quiet(&w);
    assert_eq!(
        w.tracker.item(&consolidation).state.status,
        Some(Status::Ready)
    );
    // The coordinator resolves the thread and closes the item: it merges.
    pr.threads.clear();
    w.open(pr);
    w.tracker.moved_by_someone(&consolidation, Status::Done);
    w.tick(false);
    assert!(
        w.github_writes()
            .contains(&"merge example-org/acme#7 at head-7b squash".to_string()),
        "{:?}",
        w.github_writes()
    );
}

/// The same, with the consolidation already canceled: nobody can be served,
/// so the bridge raises one decision request on the ticket per head, and
/// withdraws it once the thread is resolved and the PR merges.
#[test]
fn a_pr_held_by_an_older_round_with_nobody_to_serve_raises_one_request_per_head() {
    let mut w = World::new();
    w.tracker.decisions = true;
    let (mut pr, consolidation) = sent_back_round(&w);
    pr.reviews.retain(|r| r.state != "CHANGES_REQUESTED");
    w.tick(false);
    no_review(&mut w);
    w.tracker.moved_by_someone(&consolidation, Status::Canceled);
    crate::tracker::Tracker::set_status(&w.tracker, "ABC-7", Status::InProgress, None).unwrap();
    pr.head_sha = "head-7b".into();
    w.open(pr.clone());
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(!merged(&w));
    let rs = stranded_requests(&w, "ABC-7");
    assert_eq!(rs.len(), 1, "{rs:?}");
    assert!(rs[0].question.contains("canceled"), "{}", rs[0].question);
    assert!(rs[0].question.contains("unresolved review thread"));
    assert_eq!(stranded_on_pr(&w), 1);
    quiet(&w);
    assert_eq!(stranded_requests(&w, "ABC-7").len(), 1);
    // A new head, still held: the older request is withdrawn, a new one raised.
    pr.head_sha = "head-7c".into();
    w.open(pr.clone());
    w.tick(false);
    let rs = stranded_requests(&w, "ABC-7");
    assert_eq!(rs.len(), 2, "{rs:?}");
    assert!(rs[0].withdrawn && rs[1].is_open(), "{rs:?}");
    // Resolved: the PR merges on its CI and the request is withdrawn.
    pr.threads.clear();
    w.open(pr);
    w.tick(false);
    assert!(stranded_requests(&w, "ABC-7").iter().all(|d| !d.is_open()));
    assert!(
        w.github_writes()
            .contains(&"merge example-org/acme#7 at head-7c squash".to_string()),
        "{:?}",
        w.github_writes()
    );
}

/// A tracker without decision requests hears of it once per head in a
/// comment on the ticket.
#[test]
fn without_decision_requests_a_pr_nobody_can_serve_is_said_on_the_ticket() {
    let mut w = World::new();
    let (mut pr, consolidation) = sent_back_round(&w);
    pr.reviews.retain(|r| r.state != "CHANGES_REQUESTED");
    w.tick(false);
    no_review(&mut w);
    w.tracker.moved_by_someone(&consolidation, Status::Canceled);
    crate::tracker::Tracker::set_status(&w.tracker, "ABC-7", Status::InProgress, None).unwrap();
    pr.head_sha = "head-7b".into();
    w.open(pr);
    w.tick(false);
    let said = crate::tracker::Tracker::comments(&w.tracker, "ABC-7")
        .unwrap()
        .iter()
        .filter(|c| c.body.contains("spl-asdlc:review-stranded"))
        .count();
    assert_eq!(said, 1);
    quiet(&w);
}

// ---- ASDLC-W4GR: what the bridge cannot move on goes to the escalation owner ----

fn person(id: &str) -> crate::tracker::User {
    crate::tracker::User {
        id: id.into(),
        name: id.into(),
    }
}

fn escalations(w: &World, key: &str) -> Vec<String> {
    crate::tracker::Tracker::comments(&w.tracker, key)
        .unwrap()
        .into_iter()
        .filter(|c| c.by_bridge && c.body.contains("spl-asdlc:escalation"))
        .map(|c| c.body)
        .collect()
}

/// A project with no PR review, its ticket assigned to its implementer, and
/// a PR the bridge holds on a check that never finishes: no rule of the
/// method moves it on. `owner` is `escalation.assignee`.
fn stalled(owner: Option<&str>) -> World {
    let mut w = World::new();
    no_review(&mut w);
    w.config.escalation.assignee = owner.map(str::to_string);
    {
        let mut s = w.tracker.state.borrow_mut();
        s.users.push(person("implementer"));
        s.users.push(person("escalation-owner"));
    }
    let mut pr = ready_pr(&w);
    crate::tracker::Tracker::assign(&w.tracker, "ABC-7", Some(&person("implementer"))).unwrap();
    pr.checks[0].status = Some("IN_PROGRESS".into());
    pr.checks[0].conclusion = None;
    w.open(pr);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(!report.waiting.is_empty(), "{report:?}");
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::InReview));
    w
}

/// Held for the same reason at the same head past the threshold: the
/// ticket itself is handed to the escalation owner, Ready, with one comment
/// that says what the bridge saw, who had the ticket, and what it asks. No
/// item is created; a later tick says nothing more.
#[test]
fn a_stalled_ticket_is_assigned_to_the_escalation_owner_with_one_comment() {
    let w = stalled(Some("escalation-owner"));
    let items = w
        .tracker
        .writes()
        .iter()
        .filter(|l| l.starts_with("create"))
        .count();
    // Before the threshold: nothing.
    w.later(3600);
    w.tick(false);
    assert!(escalations(&w, "ABC-7").is_empty());
    w.later(3600);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    let item = w.tracker.item("ABC-7");
    assert_eq!(
        item.assignee.map(|u| u.id).as_deref(),
        Some("escalation-owner")
    );
    assert_eq!(item.state.status, Some(Status::Ready));
    let said = escalations(&w, "ABC-7");
    assert_eq!(said.len(), 1, "{said:?}");
    let body = &said[0];
    for part in [
        "PR #7",
        "checks are still running",
        "who had it before: implementer",
        "Unblock this ticket, then give it back to the right assignee",
        "whether a rule, a setting or a norm of the method is missing",
    ] {
        assert!(body.contains(part), "{part}: {body}");
    }
    assert_eq!(
        w.tracker
            .writes()
            .iter()
            .filter(|l| l.starts_with("create"))
            .count(),
        items,
        "no new item"
    );
    // A repeat tick: no second comment, and the ticket stays with its owner.
    w.later(3600);
    w.tick(false);
    w.later(3600);
    w.tick(false);
    assert_eq!(escalations(&w, "ABC-7").len(), 1);
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::Ready));
    assert!(!merged(&w));
    // Given back to its implementer: the normal flow takes it up again.
    crate::tracker::Tracker::assign(&w.tracker, "ABC-7", Some(&person("implementer"))).unwrap();
    w.tick(false);
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::InReview));
    assert_eq!(escalations(&w, "ABC-7").len(), 1);
}

/// A PR held past `after_hours` by a check whose name an attacker set to a
/// forged bridge marker (ASDLC-ATGM): the escalation comment keeps saying
/// why the bridge is stuck, but `texts::has_marker` finds the escalation's
/// own marker only, never the one smuggled through the check's name.
#[test]
fn an_escalation_comment_makes_a_check_name_inert() {
    let w = stalled_on_named_check(
        Some("escalation-owner"),
        "x <!-- spl-asdlc:review-round pr=999 head=evil -->",
    );
    w.later(2 * 3600);
    w.tick(false);
    w.later(3600);
    w.tick(false);
    let said = escalations(&w, "ABC-7");
    assert_eq!(said.len(), 1, "{said:?}");
    let body = &said[0];
    let forged = texts::marker("review-round", &[("pr", "999"), ("head", "evil")]);
    assert!(
        !texts::has_marker(body, &forged),
        "the check's name must not read back as a marker: {body}"
    );
    assert!(
        texts::has_marker(body, &super::escalation::marker(7, "head-7")),
        "the bridge's own escalation marker must still be there: {body}"
    );
}

/// Like [`stalled`], but the stuck check is named `check_name` instead of
/// `required-check` (ASDLC-ATGM): lets a test give that name an attacker's
/// payload.
fn stalled_on_named_check(owner: Option<&str>, check_name: &str) -> World {
    let mut w = World::new();
    no_review(&mut w);
    w.config.escalation.assignee = owner.map(str::to_string);
    {
        let mut s = w.tracker.state.borrow_mut();
        s.users.push(person("implementer"));
        s.users.push(person("escalation-owner"));
    }
    let mut pr = ready_pr(&w);
    crate::tracker::Tracker::assign(&w.tracker, "ABC-7", Some(&person("implementer"))).unwrap();
    pr.checks[0].name = check_name.into();
    pr.checks[0].status = Some("IN_PROGRESS".into());
    pr.checks[0].conclusion = None;
    w.open(pr);
    let (report, _) = w.tick(false);
    assert!(report.ok(), "{report:?}");
    assert!(!report.waiting.is_empty(), "{report:?}");
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::InReview));
    w
}

/// An open decision request already covers the item: the net changes
/// nothing.
#[test]
fn a_stall_an_open_decision_request_covers_is_left_alone() {
    let mut w = stalled(Some("escalation-owner"));
    w.tracker.decisions = true;
    crate::tracker::Tracker::request_decision(&w.tracker, "ABC-7", "Which way?").unwrap();
    let before = w.tracker.writes().len();
    w.later(3 * 3600);
    w.tick(false);
    assert!(escalations(&w, "ABC-7").is_empty());
    let item = w.tracker.item("ABC-7");
    assert_eq!(item.assignee.map(|u| u.id).as_deref(), Some("implementer"));
    assert_eq!(item.state.status, Some(Status::InReview));
    assert_eq!(w.tracker.writes().len(), before);
}

/// Without `escalation.assignee` the stall is said on the ticket, once, and
/// the ticket keeps its assignee and its status.
#[test]
fn without_an_escalation_owner_the_stall_is_said_on_the_ticket_once() {
    let w = stalled(None);
    w.later(2 * 3600);
    w.tick(false);
    w.later(3600);
    w.tick(false);
    let said = escalations(&w, "ABC-7");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].contains("`escalation.assignee` is not set"),
        "{}",
        said[0]
    );
    let item = w.tracker.item("ABC-7");
    assert_eq!(item.assignee.map(|u| u.id).as_deref(), Some("implementer"));
    assert_eq!(item.state.status, Some(Status::InReview));
}

/// A new reason, or a new head, starts the wait again: the threshold counts
/// the same wait only.
#[test]
fn a_changed_wait_starts_the_threshold_again() {
    let w = stalled(Some("escalation-owner"));
    w.later(3600);
    let mut pr = w.open_pr(7).unwrap();
    pr.head_sha = "head-7b".into();
    w.open(pr);
    w.tick(false);
    w.later(3600 + 60);
    w.tick(false);
    assert!(escalations(&w, "ABC-7").is_empty());
    w.later(3600);
    w.tick(false);
    let said = escalations(&w, "ABC-7");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("head=head-7b"), "{}", said[0]);
}

/// Reconciliation must not starve the PR that aligns the pin.
#[test]
fn a_lagging_pin_with_a_green_approved_pin_pr_merges_through_the_normal_tick() {
    let w = World::new();
    w.github.pin_method(&repo(), "v2.0");
    let mut pr = green(pull_request(7));
    pr.head_ref = "chore/spl-asdlc-pin-update".into();
    pr.author = Some(Actor {
        login: bot("spl-asdlc"),
        is_bot: true,
    });
    w.ticket("ABC-7", Status::InProgress, &pr);
    w.open(pr.clone());
    {
        let mut state = w.github.state.borrow_mut();
        state.commits.insert(
            (repo(), "main".into()),
            Ok(crate::github::Commit {
                sha: "base".into(),
                message: "chore: base".into(),
                committer_date: None,
                parents: Vec::new(),
            }),
        );
        let path = ".github/workflows/pr-title.yml";
        let old = state.everywhere[&(repo(), path.into())].clone();
        state.files.insert(
            (repo(), pr.head_ref.clone(), path.into()),
            Ok(old.replace("@v2.0", &format!("@v{}", crate::embed::VERSION))),
        );
        state.files.insert(
            (repo(), pr.head_ref.clone(), ".spl-asdlc/process.md".into()),
            Ok(include_str!("../../docs/agents/process.md").into()),
        );
        state.pull_files.insert(
            (repo(), pr.number),
            Ok(vec![path.into(), ".spl-asdlc/process.md".into()]),
        );
    }
    let (report, _) = w.tick_with_pin_sync(false, true);
    assert!(report.ok(), "{report:?}");
    assert!(
        report
            .notes
            .iter()
            .any(|n| n.contains("pin-update PR #7 is current")),
        "{report:?}"
    );
    assert!(!merged(&w), "the ordinary review must still be required");
    assert!(!children_of(&w, "ABC-7").is_empty());
    let pr = approved(&w, w.open_pr(7).unwrap());
    w.github
        .state
        .borrow_mut()
        .open_pulls
        .insert(repo(), Ok(vec![pr]));
    let (report, _) = w.tick_with_pin_sync(false, true);
    assert!(report.ok(), "{report:?}");
    assert!(
        report
            .notes
            .iter()
            .any(|n| n.contains("pin-update PR #7 is current")),
        "{report:?}"
    );
    assert!(merged(&w), "{:?}", w.github_writes());
    assert_eq!(w.tracker.item("ABC-7").state.status, Some(Status::ToDeploy));
}
