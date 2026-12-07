//! Keep a served repository's callers on the bridge's minor line.

use serde_json::json;
use std::collections::BTreeSet;

use crate::action_log::ActionLog;
use crate::config::Config;
use crate::embed::{VERSION, minor_line};
use crate::github::{GitHub, PullRequest, RepoSlug, same_login};
use crate::method::pin::{self, Pin};
use crate::method::release::prs::parse_angle_branch;
use crate::method::release::shape::Shape;
use crate::method::release::verdict;
use crate::method::vocabulary::Status;
use crate::tracker::{ItemKind, NewItem, Priority};

use super::{Report, Tick};

const LABEL: &str = "spl-asdlc-pin-update";
const BRANCH: &str = "chore/spl-asdlc-pin-update";
const PROCESS: &str = include_str!("../../docs/agents/process.md");

#[cfg(test)]
thread_local! {
    /// The bridge's line a test runs under, in place of the embedded one.
    static LINE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// The minor line of the bridge (`vX.Y`), the one the callers must name.
fn bridge_line() -> String {
    #[cfg(test)]
    if let Some(line) = LINE.with(|l| l.borrow().clone()) {
        return line;
    }
    minor_line(VERSION)
}

#[derive(Debug, Clone)]
pub struct Lag {
    pub pin: Pin,
    pub line: String,
    pub pull: Option<u64>,
    /// The callers name an older major than the bridge's (`v1`, `v1.21`
    /// under a 2.x bridge): the repository is not migrated, and no pin
    /// update PR moves it there by itself (ASDLC-7RBK).
    pub older_major: bool,
}

/// The major of a ref the callers name (`v2`, `v2.0`, `v2.0.1`); `None` for
/// any other ref (a branch, a SHA).
pub fn major_of(rev: &str) -> Option<u64> {
    rev.strip_prefix('v')?.split('.').next()?.parse().ok()
}

impl Lag {
    pub fn refusal(&self) -> String {
        if self.older_major {
            return format!(
                "release cut refused: the workflow callers pin {}, an older major than this bridge's {}; a repository moves to a new major all at once: follow the migration section of the changelog, then cut",
                self.pin.rev, self.line
            );
        }
        let pending = self
            .pull
            .map(|n| format!("; pin-update PR #{n} is open"))
            .unwrap_or_default();
        format!(
            "release cut refused: the workflow callers pin {}, but this bridge runs {}; merge the pin update first{}",
            self.pin.rev, self.line, pending
        )
    }
}

fn workflows(t: &Tick, rev: &str) -> Result<Vec<(String, String)>, String> {
    let names = match t.github.dir(&t.repo, pin::WORKFLOWS, rev) {
        Ok(names) => names,
        Err(e) if e.is_not_found() => return Ok(Vec::new()),
        Err(e) => return Err(e.to_string()),
    };
    names
        .into_iter()
        .filter(|name| name.ends_with(".yml") || name.ends_with(".yaml"))
        .map(|name| {
            let path = format!("{}/{name}", pin::WORKFLOWS);
            t.github
                .file(&t.repo, &path, rev)
                .map(|text| (path, text))
                .map_err(|e| e.to_string())
        })
        .collect()
}

fn open_pin_pull(t: &Tick) -> Result<Option<PullRequest>, String> {
    let pull = t
        .github
        .open_pulls(&t.repo, None)
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|p| p.head_ref == BRANCH && !p.cross_repository);
    let Some(pull) = pull else {
        return Ok(None);
    };
    let identity = t.github.identity().map_err(|e| e.to_string())?;
    let authored_by_bridge = pull
        .author
        .as_ref()
        .is_some_and(|author| same_login(&identity.login(), &author.login));
    if !authored_by_bridge {
        return Err(format!(
            "pin-update branch is used by PR #{} not authored by the bridge",
            pull.number
        ));
    }
    Ok(Some(pull))
}

pub fn lag(t: &Tick) -> Result<Option<Lag>, String> {
    let default = t
        .github
        .default_branch(&t.repo)
        .map_err(|e| e.to_string())?;
    let files = workflows(t, &default)?;
    let pin = match pin::resolve(&files) {
        Ok(pin) => pin,
        Err(pin::PinError::NoCaller) => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let line = bridge_line();
    if let (Some(pinned), Some(ours)) = (major_of(&pin.rev), major_of(&line))
        && pinned < ours
    {
        return Ok(Some(Lag {
            pin,
            line,
            pull: None,
            older_major: true,
        }));
    }
    // A moving major (`v1`) deliberately chooses compatibility over the
    // bridge's minor line; only a project already following minor lines is
    // automatically advanced within its major.
    let minor = pin.rev.strip_prefix('v').is_some_and(|v| {
        let mut parts = v.split('.');
        matches!(
            (parts.next(), parts.next(), parts.next()),
            (Some(_), Some(_), None)
        )
    });
    if pin.rev == line || !minor {
        return Ok(None);
    }
    let pull = open_pin_pull(t)?.map(|p| p.number);
    Ok(Some(Lag {
        pin,
        line,
        pull,
        older_major: false,
    }))
}

/// What a running cycle of the previous major left in the repository
/// (ASDLC-7RBK): open step PRs (`qa/<candidate>/<angle>`) and verdict files
/// committed on a release branch in flight. Each is one line; none, the
/// repository holds nothing of the old release process.
pub fn leftovers(t: &Tick) -> Result<Vec<String>, String> {
    leftovers_of(t.config, t.github, &t.repo, super::release_steps::held(t))
}

/// [`leftovers`], for the doctor too. A tracker that holds no release steps
/// (`holds_steps` false) runs the file-based QA, whose PRs and verdict
/// files are its process, not leftovers: nothing then.
pub fn leftovers_of(
    config: &Config,
    github: &dyn GitHub,
    repo: &RepoSlug,
    holds_steps: bool,
) -> Result<Vec<String>, String> {
    if !holds_steps {
        return Ok(Vec::new());
    }
    let release = &config.release;
    let mut out = Vec::new();
    for pull in github
        .open_pulls(repo, None)
        .map_err(|e| format!("the open PRs: {e}"))?
    {
        if let Some((candidate, angle)) = parse_angle_branch(&pull.head_ref) {
            out.push(format!(
                "the step PR #{} ({angle} of {candidate}) is open",
                pull.number
            ));
        }
    }
    let shape = Shape::of(&config.product.name, release);
    let root = release
        .record
        .split("{candidate}")
        .next()
        .unwrap_or_default()
        .trim_end_matches('/')
        .to_string();
    let branches = github
        .branches(repo, &release.branch_prefix)
        .map_err(|e| format!("the release branches: {e}"))?;
    for branch in branches.iter().filter(|b| shape.is_release_branch(&b.name)) {
        let candidates = match github.dir(repo, &root, &branch.name) {
            Ok(c) => c,
            Err(e) if e.is_not_found() => continue,
            Err(e) => return Err(format!("{root} on {}: {e}", branch.name)),
        };
        for candidate in candidates {
            let path = verdict::path(&release.record, &candidate);
            match github.file(repo, &path, &branch.name) {
                Ok(_) => out.push(format!(
                    "the verdict file {path} is committed on {}",
                    branch.name
                )),
                Err(e) if e.is_not_found() => {}
                Err(e) => return Err(format!("{path} on {}: {e}", branch.name)),
            }
        }
    }
    Ok(out)
}

/// Why the bridge refuses to cut a cycle in this repository, if it does:
/// its callers lag the bridge's line or name an older major, or a running
/// cycle of the old process left step PRs or verdict files in it. The one
/// refusal of a cut (ASDLC-Z4RH, ASDLC-7RBK).
pub fn cut_refusal(t: &Tick) -> Result<Option<String>, String> {
    if let Some(lag) = lag(t)? {
        return Ok(Some(lag.refusal()));
    }
    let left = leftovers(t)?;
    if left.is_empty() {
        return Ok(None);
    }
    Ok(Some(format!(
        "release cut refused: the repository is only partly migrated to the release process of {}: {}; finish or abandon that cycle, then cut",
        bridge_line(),
        left.join("; ")
    )))
}

fn edited(text: &str, pin: &Pin, line: &str) -> String {
    let caller = regex::Regex::new(&format!(
        r"({}/\.github/workflows/asdlc-[^\s@]+\.ya?ml)@{}",
        regex::escape(&pin.repo.to_string()),
        regex::escape(&pin.rev)
    ))
    .expect("escaped pin is a regex");
    caller.replace_all(text, format!("${{1}}@{line}")).replace(
        &format!("spl-asdlc-version: {}", pin.rev),
        &format!("spl-asdlc-version: {line}"),
    )
}

fn open_pull_is_current(
    t: &Tick,
    pull: &PullRequest,
    lag: &Lag,
    files: &[(String, String)],
) -> bool {
    let mut expected = BTreeSet::new();
    for (path, text) in files {
        let next = edited(text, &lag.pin, &lag.line);
        if next != *text {
            expected.insert(path.clone());
            if !matches!(t.github.file(&t.repo, path, BRANCH), Ok(current) if current == next) {
                return false;
            }
        }
    }

    let default_process = t
        .github
        .file(&t.repo, ".spl-asdlc/process.md", &pull.base_ref);
    if !matches!(default_process, Ok(ref text) if text == PROCESS) {
        expected.insert(".spl-asdlc/process.md".to_string());
    }
    if !matches!(t.github.file(&t.repo, ".spl-asdlc/process.md", BRANCH), Ok(text) if text == PROCESS)
    {
        return false;
    }

    match t.github.pull_files(&t.repo, pull.number) {
        Ok(paths) => paths.into_iter().collect::<BTreeSet<_>>() == expected,
        Err(_) => false,
    }
}

/// Reconcile the pin. `false` holds all later passes until the PR is merged.
pub fn reconcile(t: &Tick, log: &mut ActionLog, report: &mut Report) -> bool {
    let lag = match lag(t) {
        Ok(None) => return true,
        // A new major is a migration, never an automatic pin update: the
        // cut is refused until the repository has moved (ASDLC-7RBK).
        Ok(Some(lag)) if lag.older_major => {
            report.notes.push(lag.refusal());
            return true;
        }
        Ok(Some(lag)) => lag,
        Err(e) => {
            t.unreadable(report, "workflow pin", e);
            return false;
        }
    };
    let open = match open_pin_pull(t) {
        Ok(pull) => pull,
        Err(e) => {
            t.unreadable(report, "workflow pin", e);
            return false;
        }
    };
    let default = match t.github.default_branch(&t.repo) {
        Ok(v) => v,
        Err(e) => {
            t.unreadable(report, "workflow pin", e);
            return false;
        }
    };
    let files = match workflows(t, &default) {
        Ok(v) => v,
        Err(e) => {
            t.unreadable(report, "workflow pin", e);
            return false;
        }
    };
    let base = match t.github.commit(&t.repo, &default) {
        Ok(c) => c.sha,
        Err(e) => {
            t.unreadable(report, "workflow pin", e);
            return false;
        }
    };
    // An open pin PR is the one durable change in flight. Leave the bridge's
    // completed edit alone so its own push cannot start an endless refresh
    // loop. A changed or extra file means another writer touched the branch;
    // reset that branch before rebuilding the deterministic edit.
    if let Some(pull) = open {
        if open_pull_is_current(t, &pull, &lag, &files) {
            report.notes.push(format!(
                "workflow pin {} lags {}; pin-update PR #{} is current",
                lag.pin.rev, lag.line, pull.number
            ));
            return false;
        }
        if t.act(
            log,
            report,
            "workflow pin",
            "reset pin-update branch",
            json!({"branch": BRANCH, "base": base}),
            || {
                t.github
                    .reset_branch(&t.repo, BRANCH, &base)
                    .map_err(|e| e.to_string())
            },
        )
        .is_none()
        {
            return false;
        }
        if !write_files(t, log, report, &lag, files) {
            return false;
        }
        report.notes.push(format!(
            "workflow pin {} lags {}; refreshed pin-update PR #{}",
            lag.pin.rev, lag.line, pull.number
        ));
        return false;
    }
    let marker = format!("spl-asdlc:pin-update line={}", lag.line);
    match t.tracker.label_exists(LABEL) {
        Ok(true) => {}
        Ok(false) => {
            if t.act(
                log,
                report,
                "workflow pin",
                "ensure pin-update label",
                json!({"label": LABEL}),
                || t.tracker.ensure_label(LABEL).map_err(|e| e.to_string()),
            )
            .is_none()
            {
                return false;
            }
        }
        Err(e) => {
            t.unreadable(report, "workflow pin", e);
            return false;
        }
    }
    let existing = match t.tracker.find_labelled_containing(LABEL, &marker) {
        Ok(items) => items.into_iter().find(|i| !i.state.is_resolved()),
        Err(e) => {
            t.unreadable(report, "workflow pin", e);
            return false;
        }
    };
    let ticket = match existing {
        Some(item) => item,
        None => {
            let description = format!(
                "## Goal\nThe repository's SPL-ASDLC callers and process page follow the bridge's {} minor line.\n\n## Acceptance criteria\n- [x] Every SPL-ASDLC caller under `.github/workflows/` pins `{}`.\n- [x] `.spl-asdlc/process.md` is the unchanged page shipped by that line.\n\n## Business rules\nNone.\n\n## Release note\nInternal tooling improvements.\n\n<!-- {} -->",
                lag.line, lag.line, marker
            );
            let item = NewItem {
                title: format!("Move SPL-ASDLC to {}", lag.line),
                description,
                labels: vec![LABEL.into()],
                status: Status::Ready,
                priority: Some(Priority::High),
                assignee: None,
                parent: None,
                kind: ItemKind::Ticket,
            };
            match t.act(
                log,
                report,
                "workflow pin",
                "create pin-update ticket",
                json!({"line": lag.line}),
                || t.tracker.create_item(&item).map_err(|e| e.to_string()),
            ) {
                Some(item) => item,
                None => return false,
            }
        }
    };
    let branch_exists = match t.github.branches(&t.repo, BRANCH) {
        Ok(branches) => branches.iter().any(|b| b.name == BRANCH),
        Err(e) => {
            t.unreadable(report, "workflow pin", e);
            return false;
        }
    };
    let branch_action = if branch_exists {
        "reset pin-update branch"
    } else {
        "create pin-update branch"
    };
    if t.act(
        log,
        report,
        "workflow pin",
        branch_action,
        json!({"branch": BRANCH, "base": base}),
        || {
            if branch_exists {
                t.github.reset_branch(&t.repo, BRANCH, &base)
            } else {
                t.github.create_branch(&t.repo, BRANCH, &base)
            }
            .map_err(|e| e.to_string())
        },
    )
    .is_none()
    {
        return false;
    }
    if !write_files(t, log, report, &lag, files) {
        return false;
    }
    let title = format!("chore: move SPL-ASDLC to {} ({})", lag.line, ticket.key);
    let body = format!(
        "Moves every workflow caller and the process page to the bridge's minor line.\n\n{}\n\nlivela://item/{}",
        ticket.url, ticket.id
    );
    let pull = t.act(
        log,
        report,
        "workflow pin",
        "open pin-update PR",
        json!({"branch": BRANCH, "ticket": ticket.key}),
        || {
            t.github
                .create_pull(&t.repo, BRANCH, &default, &title, &body)
                .map_err(|e| e.to_string())
        },
    );
    if let Some(number) = pull {
        report.notes.push(format!(
            "workflow pin {} lags {}; opened pin-update PR #{number}",
            lag.pin.rev, lag.line
        ));
    }
    false
}

fn write_files(
    t: &Tick,
    log: &mut ActionLog,
    report: &mut Report,
    lag: &Lag,
    files: Vec<(String, String)>,
) -> bool {
    for (path, text) in files {
        let next = edited(&text, &lag.pin, &lag.line);
        if next != text
            && t.act(
                log,
                report,
                "workflow pin",
                "update workflow pin",
                json!({"path": path, "line": lag.line}),
                || {
                    t.github
                        .put_file(
                            &t.repo,
                            BRANCH,
                            &path,
                            &next,
                            &format!("chore: move SPL-ASDLC to {}", lag.line),
                        )
                        .map_err(|e| e.to_string())
                },
            )
            .is_none()
        {
            return false;
        }
    }
    let process_current = t.github.file(&t.repo, ".spl-asdlc/process.md", BRANCH);
    if !matches!(process_current, Ok(ref text) if text == PROCESS) {
        let update = t.act(
            log,
            report,
            "workflow pin",
            "update process page",
            json!({"line": lag.line}),
            || {
                t.github
                    .put_file(
                        &t.repo,
                        BRANCH,
                        ".spl-asdlc/process.md",
                        PROCESS,
                        &format!("chore: refresh SPL-ASDLC {} process page", lag.line),
                    )
                    .map_err(|e| e.to_string())
            },
        );
        if update.is_none() {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::fake::{FakeGitHub, pull_request};
    use crate::github::{Actor, Commit, GitRef, Identity, ObjectType, RepoSlug, Timestamp};
    use crate::notify::Recorder;
    use crate::tracker::fake::FakeTracker;

    fn pin(rev: &str) -> Pin {
        Pin {
            repo: crate::github::RepoSlug::parse("example-org/spl-asdlc").unwrap(),
            rev: rev.into(),
        }
    }

    #[test]
    fn a_lagging_method_pin_is_rewritten_and_holds_release_cuts() {
        let old = pin("v1.19");
        let workflow = "uses: example-org/spl-asdlc/.github/workflows/asdlc-pr-checks.yml@v1.19\n  spl-asdlc-version: v1.19\n";
        let changed = edited(workflow, &old, "v1.20");
        assert!(changed.contains("asdlc-pr-checks.yml@v1.20"));
        assert!(changed.contains("spl-asdlc-version: v1.20"));

        let lag = Lag {
            pin: old,
            line: "v1.20".into(),
            pull: Some(42),
            older_major: false,
        };
        assert_eq!(
            lag.refusal(),
            "release cut refused: the workflow callers pin v1.19, but this bridge runs v1.20; merge the pin update first; pin-update PR #42 is open"
        );
    }

    /// A pin of an older major is a migration, refused with its reason
    /// (ASDLC-7RBK); a ref that names no version has no major.
    #[test]
    fn an_older_major_pin_refuses_the_cut_and_says_to_migrate() {
        assert_eq!(major_of("v1"), Some(1));
        assert_eq!(major_of("v1.21"), Some(1));
        assert_eq!(major_of("v2.0.3"), Some(2));
        assert_eq!(major_of("main"), None);
        assert_eq!(major_of("0123abcd"), None);
        let lag = Lag {
            pin: pin("v1"),
            line: "v2.0".into(),
            pull: None,
            older_major: true,
        };
        let why = lag.refusal();
        assert!(
            why.contains("pin v1, an older major than this bridge's v2.0"),
            "{why}"
        );
        assert!(why.contains("all at once"), "{why}");
    }

    #[test]
    fn an_up_to_date_pin_needs_no_edit_and_an_open_pr_is_named_once() {
        let current = pin("v1.20");
        let workflow = "uses: example-org/spl-asdlc/.github/workflows/asdlc-pr-title.yml@v1.20\n";
        assert_eq!(edited(workflow, &current, "v1.20"), workflow);
        let lag = Lag {
            pin: pin("v1.19"),
            line: "v1.20".into(),
            pull: Some(7),
            older_major: false,
        };
        assert_eq!(lag.refusal().matches("PR #7").count(), 1);
    }

    #[test]
    fn an_open_bridge_pin_pr_already_up_to_date_is_not_rewritten_on_the_next_pass() {
        LINE.with(|l| *l.borrow_mut() = Some("v1.21".into()));
        let repo = RepoSlug::parse("example-org/acme").unwrap();
        let github = FakeGitHub::new();
        github.pin_caller(&repo, "example-org/spl-asdlc", "v1.20");
        let workflow_path = ".github/workflows/pr-title.yml";
        let updated_workflow = "on: pull_request\njobs:\n  title:\n    uses: example-org/spl-asdlc/.github/workflows/asdlc-pr-title.yml@v1.21\n";
        let mut pull = pull_request(42);
        pull.head_ref = BRANCH.into();
        pull.base_ref = "main".into();
        pull.head_sha = "bridge-edit".into();
        pull.author = Some(Actor {
            login: format!("{}[bot]", "example-app"),
            is_bot: true,
        });
        {
            let mut state = github.state.borrow_mut();
            state.identity = Some(Identity::App {
                slug: "example-app".into(),
                app_id: "1".into(),
            });
            state.default_branch.insert(repo.clone(), "main".into());
            state.commits.insert(
                (repo.clone(), "main".into()),
                Ok(Commit {
                    sha: "trusted-base".into(),
                    message: "base".into(),
                    committer_date: None,
                    parents: Vec::new(),
                }),
            );
            state.open_pulls.insert(repo.clone(), Ok(vec![pull]));
            state.files.insert(
                (repo.clone(), BRANCH.into(), workflow_path.into()),
                Ok(updated_workflow.into()),
            );
            state.files.insert(
                (repo.clone(), BRANCH.into(), ".spl-asdlc/process.md".into()),
                Ok(PROCESS.into()),
            );
            state.pull_files.insert(
                (repo.clone(), 42),
                Ok(vec![workflow_path.into(), ".spl-asdlc/process.md".into()]),
            );
        }
        let config = crate::config::spec_example::config();
        let tracker = FakeTracker::new("ABC");
        let signal = Recorder::default();
        let tick = Tick {
            config: &config,
            repo: repo.clone(),
            github: &github,
            tracker: &tracker,
            signal: &signal,
            github_login: "example-app".into(),
            now: Timestamp::parse("2026-12-01T12:00:00Z").unwrap(),
            deadline: None,
            dry_run: false,
            method_texts: Default::default(),
            low_quota: false,
        };
        let mut log = ActionLog::in_memory();
        let mut report = Report::default();

        assert!(!reconcile(&tick, &mut log, &mut report));
        assert!(github.writes().is_empty());

        github
            .state
            .borrow_mut()
            .pull_files
            .get_mut(&(repo, 42))
            .unwrap()
            .as_mut()
            .unwrap()
            .push("foreign.txt".into());
        assert!(!reconcile(&tick, &mut log, &mut report));
        assert!(github.writes().iter().any(|write| write.starts_with(
            "reset-branch example-org/acme chore/spl-asdlc-pin-update at trusted-base"
        )));
    }

    #[test]
    fn a_preexisting_pin_update_branch_with_foreign_commits_is_reset_or_refused() {
        LINE.with(|l| *l.borrow_mut() = Some("v1.21".into()));
        let repo = RepoSlug::parse("example-org/acme").unwrap();
        let github = FakeGitHub::new();
        github.pin_caller(&repo, "example-org/spl-asdlc", "v1.20");
        let mut foreign = pull_request(42);
        foreign.head_ref = BRANCH.into();
        foreign.head_sha = "foreign-commit".into();
        foreign.author = Some(Actor {
            login: "collaborator".into(),
            is_bot: false,
        });
        {
            let mut state = github.state.borrow_mut();
            state.identity = Some(Identity::App {
                slug: "example-app".into(),
                app_id: "1".into(),
            });
            state.default_branch.insert(repo.clone(), "main".into());
            state.open_pulls.insert(repo.clone(), Ok(vec![foreign]));
            state.branches.insert(
                repo.clone(),
                vec![GitRef {
                    name: BRANCH.into(),
                    sha: "foreign-commit".into(),
                    object_type: ObjectType::Commit,
                }],
            );
        }
        let config = crate::config::spec_example::config();
        let tracker = FakeTracker::new("ABC");
        let signal = Recorder::default();
        let tick = Tick {
            config: &config,
            repo,
            github: &github,
            tracker: &tracker,
            signal: &signal,
            github_login: "example-app".into(),
            now: Timestamp::parse("2026-12-01T12:00:00Z").unwrap(),
            deadline: None,
            dry_run: false,
            method_texts: Default::default(),
            low_quota: false,
        };
        let mut log = ActionLog::in_memory();
        let mut report = Report::default();

        assert!(!reconcile(&tick, &mut log, &mut report));
        assert!(
            report
                .failures
                .iter()
                .any(|failure| { failure.contains("PR #42 not authored by the bridge") })
        );
        assert!(github.writes().is_empty());
    }

    #[test]
    fn a_preexisting_unclaimed_pin_branch_is_reset_before_the_bridge_writes_it() {
        LINE.with(|l| *l.borrow_mut() = Some("v1.21".into()));
        let repo = RepoSlug::parse("example-org/acme").unwrap();
        let github = FakeGitHub::new();
        github.pin_caller(&repo, "example-org/spl-asdlc", "v1.20");
        {
            let mut state = github.state.borrow_mut();
            state.identity = Some(Identity::App {
                slug: "example-app".into(),
                app_id: "1".into(),
            });
            state.default_branch.insert(repo.clone(), "main".into());
            state.open_pulls.insert(repo.clone(), Ok(Vec::new()));
            state.commits.insert(
                (repo.clone(), "main".into()),
                Ok(Commit {
                    sha: "trusted-base".into(),
                    message: "base".into(),
                    committer_date: None,
                    parents: Vec::new(),
                }),
            );
            state.branches.insert(
                repo.clone(),
                vec![GitRef {
                    name: BRANCH.into(),
                    sha: "foreign-commit".into(),
                    object_type: ObjectType::Commit,
                }],
            );
        }
        let config = crate::config::spec_example::config();
        let tracker = FakeTracker::new("ABC");
        let signal = Recorder::default();
        let tick = Tick {
            config: &config,
            repo,
            github: &github,
            tracker: &tracker,
            signal: &signal,
            github_login: "example-app".into(),
            now: Timestamp::parse("2026-12-01T12:00:00Z").unwrap(),
            deadline: None,
            dry_run: false,
            method_texts: Default::default(),
            low_quota: false,
        };
        let mut log = ActionLog::in_memory();
        let mut report = Report::default();

        assert!(!reconcile(&tick, &mut log, &mut report));
        let writes = github.writes();
        let reset = writes
            .iter()
            .position(|write| {
                write == "reset-branch example-org/acme chore/spl-asdlc-pin-update at trusted-base"
            })
            .expect("the pre-existing branch is reset");
        let first_file = writes
            .iter()
            .position(|write| {
                write.starts_with("put-file example-org/acme chore/spl-asdlc-pin-update")
            })
            .expect("the bridge writes the pin update");
        assert!(reset < first_file);
    }
}
