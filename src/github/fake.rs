//! An in-memory GitHub for tests: facts are set by hand, writes are recorded
//! (and applied where a later read must see them), failures are injected.
//!
//! A read nobody scripted answers `Unreadable` ("not scripted"), never an
//! empty list: a test that forgot a fact fails loudly instead of passing on
//! "nothing there". Only lookups by name answer `NotFound` when unscripted:
//! a file, a release, a tag object, a variable (GitHub's 404 for "it does not exist").
//! Writes are recorded and applied where a later read must see them (a
//! merged PR moves to the merged list; labels and branches change).

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

use super::GitHub;
use super::types::*;

#[derive(Default)]
pub struct FakeState {
    pub identity: Option<Identity>,
    pub default_branch: BTreeMap<RepoSlug, String>,
    /// `(repo, name)`: a repository variable; a missing entry is `NotFound`.
    pub variables: HashMap<(RepoSlug, String), Read<Variable>>,
    /// The quotas; none when not scripted (a pass goes at its normal pace).
    pub quota: Option<Read<Vec<Quota>>>,
    pub branches: BTreeMap<RepoSlug, Vec<GitRef>>,
    pub tags: BTreeMap<RepoSlug, Vec<GitRef>>,
    pub tag_objects: HashMap<(RepoSlug, String), AnnotatedTag>,
    pub commits: HashMap<(RepoSlug, String), Read<Commit>>,
    pub compares: HashMap<(RepoSlug, String, String), Read<Comparison>>,
    /// How many compares were read.
    pub compares_read: usize,
    pub conflict_files: HashMap<(RepoSlug, u64), Read<Vec<String>>>,
    /// `(repo, head)`: `head`'s whole history (`since_root`).
    pub histories: HashMap<(RepoSlug, String), Read<Comparison>>,
    /// `(repo, rev, path)`; a missing entry is `NotFound`.
    pub files: HashMap<(RepoSlug, String, String), Read<String>>,
    /// `(repo, rev, path)`: a directory listing scripted as such (a failed
    /// read); otherwise `dir` lists the `files` directly under `path`.
    pub dirs: HashMap<(RepoSlug, String, String), Read<Vec<String>>>,
    /// `(repo, path)`: a file the same at every revision, unless `files`
    /// scripts one at that revision (a project's workflow callers).
    pub everywhere: HashMap<(RepoSlug, String), String>,
    /// Every `file_from` read, as `<source>@<rev> <path> via <repo>`: what
    /// a project's token was asked to read of another repository.
    pub reads_from: Vec<String>,
    pub open_pulls: BTreeMap<RepoSlug, Read<Vec<PullRequest>>>,
    pub merged_pulls: BTreeMap<RepoSlug, Read<Vec<PullRequest>>>,
    /// Closed without merge; none when not scripted.
    pub closed_pulls: BTreeMap<RepoSlug, Read<Vec<PullRequest>>>,
    /// The PR list the GitHub sync walks (`updated_pull_rows`); the PRs
    /// themselves are read from it, the open and the merged lists
    /// (`sync_pulls`).
    pub updated_pulls: BTreeMap<RepoSlug, Read<Vec<PullRequest>>>,
    /// `(repo, number)`: the update time the list gives, when it differs
    /// from the PR's own (a PR updated between the list and its read).
    pub listed_at: HashMap<(RepoSlug, u64), Timestamp>,
    /// Every `sync_pulls` batch, as the numbers asked.
    pub sync_reads: Vec<Vec<u64>>,
    /// A `sync_pulls` batch asking for one of these numbers fails so.
    pub failing_sync_reads: BTreeMap<u64, ReadError>,
    /// A `sync_pulls` batch asking for one of these numbers takes this long
    /// (a slow GitHub, for a pass's time budget): it advances `elapsed`, it
    /// never sleeps.
    pub slow_sync_reads: BTreeMap<u64, std::time::Duration>,
    /// The time this fake has spent answering: the clock a test gives a
    /// pass reads it, so a budget never depends on the runner's speed.
    pub elapsed: std::time::Duration,
    pub pull_files: HashMap<(RepoSlug, u64), Read<Vec<String>>>,
    pub commit_pull_reads: Vec<String>,
    pub commit_pulls: HashMap<(RepoSlug, String), Read<Vec<CommitPull>>>,
    pub required_checks: HashMap<(RepoSlug, String), Read<RequiredChecks>>,
    pub rulesets: BTreeMap<RepoSlug, Read<Vec<Ruleset>>>,
    pub comments: HashMap<(RepoSlug, u64), Read<Vec<Comment>>>,
    /// A missing entry is `NotFound` (the release does not exist).
    pub releases: HashMap<(RepoSlug, String), Read<Release>>,
    pub runs: HashMap<(RepoSlug, String), Read<Vec<WorkflowRun>>>,
    pub jobs: HashMap<(RepoSlug, u64), Read<Vec<Job>>>,
    pub artifacts: HashMap<(RepoSlug, u64), Read<Vec<Artifact>>>,
    /// `(repo, artifact id, path)`: a file inside an artifact's zip.
    pub artifact_files: HashMap<(RepoSlug, u64, String), Read<String>>,
    /// The check runs of each `(repo, sha)`, with what was last written to
    /// them: only the bridge creates check runs here, so an unscripted
    /// commit has none (never `Unreadable`).
    pub check_runs: HashMap<(RepoSlug, String), Vec<(CheckRunInfo, NewCheckRun)>>,
    /// Every check-run write, as one line (`create <repo>@<sha> <name>
    /// <conclusion>`, `update <repo> <id> …`): apart from `writes`, which
    /// they would crowd in every test of a linked PR.
    pub check_run_writes: Vec<String>,
    /// Every check-run read, as `<repo>@<sha> <name>`.
    pub check_run_reads: Vec<String>,
    /// Check-run writes fail so (a missing permission).
    pub failing_check_runs: Option<WriteError>,
    /// Every write, as one line (`merge acme#12 at <sha> squash`, …).
    pub writes: Vec<String>,
    /// Writes whose line starts with a key here fail with that error.
    pub failing_writes: Vec<(String, WriteError)>,
    next_id: u64,
}

#[derive(Default)]
pub struct FakeGitHub {
    pub state: RefCell<FakeState>,
}

fn not_scripted<T>(what: String) -> Read<T> {
    Err(ReadError::unreadable(what, "not scripted in the fake"))
}

/// The method's repository the fixtures pin a project on.
pub const METHOD_REPO: &str = "example-org/spl-asdlc";
/// The ref the fixtures pin a project on: the crate's own moving major
/// (`v1`, `v2`), so that no fixture is a repository of an older major.
pub const METHOD_REF: &str = concat!("v", env!("CARGO_PKG_VERSION_MAJOR"));
/// Where the fixtures' method texts are read, `<METHOD_REPO>@<METHOD_REF>`.
pub const METHOD_AT: &str = concat!("example-org/spl-asdlc@v", env!("CARGO_PKG_VERSION_MAJOR"));

impl FakeGitHub {
    pub fn new() -> FakeGitHub {
        FakeGitHub::default()
    }

    /// `repo` pinned on the method at `METHOD_REPO@rev` at every revision
    /// (one workflow caller naming it), with this build's texts of the
    /// method at that ref (`crate::method::pin`).
    pub fn pin_method(&self, repo: &RepoSlug, rev: &str) {
        self.pin_caller(repo, METHOD_REPO, rev);
        self.method_texts(&RepoSlug::parse(METHOD_REPO).unwrap(), rev);
    }

    /// `repo`'s workflow caller of the method, at every revision, naming
    /// `method@rev`.
    pub fn pin_caller(&self, repo: &RepoSlug, method: &str, rev: &str) {
        self.state.borrow_mut().everywhere.insert(
            (repo.clone(), ".github/workflows/pr-title.yml".to_string()),
            format!(
                "on: pull_request\njobs:\n  title:\n    uses: {method}/.github/workflows/asdlc-pr-title.yml@{rev}\n"
            ),
        );
    }

    /// This build's texts of the method (its protocols and angles), in the
    /// repository `method` at `rev`.
    pub fn method_texts(&self, method: &RepoSlug, rev: &str) {
        use crate::method::texts::protocol::{self, Job};
        let mut s = self.state.borrow_mut();
        let mut put = |path: String, text: &str| {
            s.files.insert(
                (method.clone(), rev.to_string(), path),
                Ok(text.to_string()),
            );
        };
        for job in [Job::PrAngle, Job::ReleaseAngle, Job::PrConsolidation] {
            put(job.path().to_string(), job.compiled());
        }
        for (key, text) in protocol::ANGLES {
            put(protocol::angle_path(key), text);
        }
    }

    pub fn writes(&self) -> Vec<String> {
        self.state.borrow().writes.clone()
    }

    pub fn fail_writes_starting_with(&self, prefix: &str, status: Option<u16>, detail: &str) {
        self.state.borrow_mut().failing_writes.push((
            prefix.to_string(),
            WriteError {
                what: prefix.to_string(),
                status,
                detail: detail.to_string(),
            },
        ));
    }

    fn record(&self, line: String) -> Write<()> {
        let mut s = self.state.borrow_mut();
        if let Some((_, e)) = s.failing_writes.iter().find(|(p, _)| line.starts_with(p)) {
            let e = e.clone();
            s.writes.push(format!("REFUSED {line}"));
            return Err(e);
        }
        s.writes.push(line);
        Ok(())
    }

    fn check_run_written(&self, line: String) -> Write<()> {
        let mut s = self.state.borrow_mut();
        if let Some(e) = s.failing_check_runs.clone() {
            s.check_run_writes.push(format!("REFUSED {line}"));
            return Err(e);
        }
        s.check_run_writes.push(line);
        Ok(())
    }

    /// A check run written at `sha` shows in the rollup of the open PRs
    /// whose head it is, as GitHub's GraphQL gives it (uppercase, no
    /// workflow): the run replaces the previous one of its name.
    fn roll_up(&self, repo: &RepoSlug, sha: &str, name: &str, conclusion: &str) {
        if let Some(Ok(list)) = self.state.borrow_mut().open_pulls.get_mut(repo) {
            for p in list.iter_mut().filter(|p| p.head_sha == sha) {
                p.checks.retain(|c| {
                    !(c.kind == CheckKind::Run && c.workflow.is_none() && c.name == name)
                });
                p.checks.push(CheckEntry {
                    kind: CheckKind::Run,
                    name: name.to_string(),
                    workflow: None,
                    status: Some("COMPLETED".into()),
                    conclusion: Some(conclusion.to_ascii_uppercase()),
                    started_at: None,
                    details_url: None,
                });
            }
        }
    }

    /// Check-run writes are refused with this status (a 403: the App lacks
    /// Checks: write).
    pub fn fail_check_runs(&self, status: Option<u16>, detail: &str) {
        self.state.borrow_mut().failing_check_runs = Some(WriteError {
            what: "check run".into(),
            status,
            detail: detail.to_string(),
        });
    }

    pub fn check_run_writes(&self) -> Vec<String> {
        self.state.borrow().check_run_writes.clone()
    }

    fn with_open_pull(&self, repo: &RepoSlug, number: u64, f: impl FnOnce(&mut PullRequest)) {
        if let Some(Ok(list)) = self.state.borrow_mut().open_pulls.get_mut(repo) {
            if let Some(p) = list.iter_mut().find(|p| p.number == number) {
                f(p);
            }
        }
    }

    fn id(&self) -> u64 {
        let mut s = self.state.borrow_mut();
        s.next_id += 1;
        s.next_id
    }
}

impl GitHub for FakeGitHub {
    fn identity(&self) -> Read<Identity> {
        match &self.state.borrow().identity {
            Some(i) => Ok(i.clone()),
            None => not_scripted("identity".into()),
        }
    }

    fn quota(&self, _repo: &RepoSlug) -> Read<Vec<Quota>> {
        self.state.borrow().quota.clone().unwrap_or(Ok(Vec::new()))
    }

    fn default_branch(&self, repo: &RepoSlug) -> Read<String> {
        match self.state.borrow().default_branch.get(repo) {
            Some(b) => Ok(b.clone()),
            None => not_scripted(format!("default branch of {repo}")),
        }
    }

    fn variable(&self, repo: &RepoSlug, name: &str) -> Read<Variable> {
        match self
            .state
            .borrow()
            .variables
            .get(&(repo.clone(), name.to_string()))
        {
            Some(v) => v.clone(),
            None => Err(ReadError::NotFound {
                what: format!("variable {name}"),
            }),
        }
    }

    fn branches(&self, repo: &RepoSlug, prefix: &str) -> Read<Vec<GitRef>> {
        match self.state.borrow().branches.get(repo) {
            Some(b) => Ok(b
                .iter()
                .filter(|r| r.name.starts_with(prefix))
                .cloned()
                .collect()),
            None => not_scripted(format!("branches of {repo}")),
        }
    }

    fn tags(&self, repo: &RepoSlug, prefix: &str) -> Read<Vec<GitRef>> {
        match self.state.borrow().tags.get(repo) {
            Some(t) => Ok(t
                .iter()
                .filter(|r| r.name.starts_with(prefix))
                .cloned()
                .collect()),
            None => not_scripted(format!("tags of {repo}")),
        }
    }

    fn tag_object(&self, repo: &RepoSlug, sha: &str) -> Read<AnnotatedTag> {
        match self
            .state
            .borrow()
            .tag_objects
            .get(&(repo.clone(), sha.to_string()))
        {
            Some(t) => Ok(t.clone()),
            None => Err(ReadError::NotFound {
                what: format!("tag object {sha}"),
            }),
        }
    }

    fn commit(&self, repo: &RepoSlug, rev: &str) -> Read<Commit> {
        match self
            .state
            .borrow()
            .commits
            .get(&(repo.clone(), rev.to_string()))
        {
            Some(c) => c.clone(),
            None => not_scripted(format!("commit {rev}")),
        }
    }

    fn compare(&self, repo: &RepoSlug, base: &str, head: &str) -> Read<Comparison> {
        self.state.borrow_mut().compares_read += 1;
        match self
            .state
            .borrow()
            .compares
            .get(&(repo.clone(), base.to_string(), head.to_string()))
        {
            // Like GitHub's REST compare: a list of 300 files or more is cut
            // at 300 and marked so; the commits stay whole (rule G7CK).
            Some(Ok(c)) if c.files.len() >= COMPARE_FILES_CAP => {
                let mut c = c.clone();
                c.files.truncate(COMPARE_FILES_CAP);
                c.files_cut = true;
                Ok(c)
            }
            Some(c) => c.clone(),
            None => not_scripted(format!("{base}...{head}")),
        }
    }

    fn compare_status(&self, repo: &RepoSlug, base: &str, head: &str) -> Read<CompareStatus> {
        self.state.borrow_mut().compares_read += 1;
        match self
            .state
            .borrow()
            .compares
            .get(&(repo.clone(), base.to_string(), head.to_string()))
        {
            Some(c) => c.clone().map(|c| c.status),
            None => not_scripted(format!("{base}...{head}")),
        }
    }

    fn since_root(&self, repo: &RepoSlug, head: &str) -> Read<Comparison> {
        match self
            .state
            .borrow()
            .histories
            .get(&(repo.clone(), head.to_string()))
        {
            Some(c) => c.clone(),
            None => not_scripted(format!("the history of {head}")),
        }
    }

    fn file(&self, repo: &RepoSlug, path: &str, rev: &str) -> Read<String> {
        match self
            .state
            .borrow()
            .files
            .get(&(repo.clone(), rev.to_string(), path.to_string()))
        {
            Some(f) => f.clone(),
            None => match self
                .state
                .borrow()
                .everywhere
                .get(&(repo.clone(), path.to_string()))
            {
                Some(text) => Ok(text.clone()),
                None => Err(ReadError::NotFound {
                    what: format!("{path} at {rev}"),
                }),
            },
        }
    }

    fn file_from(&self, repo: &RepoSlug, source: &RepoSlug, path: &str, rev: &str) -> Read<String> {
        self.state
            .borrow_mut()
            .reads_from
            .push(format!("{source}@{rev} {path} via {repo}"));
        self.file(source, path, rev)
    }

    fn dir(&self, repo: &RepoSlug, path: &str, rev: &str) -> Read<Vec<String>> {
        let s = self.state.borrow();
        if let Some(d) = s
            .dirs
            .get(&(repo.clone(), rev.to_string(), path.to_string()))
        {
            return d.clone();
        }
        let prefix = format!("{}/", path.trim_end_matches('/'));
        let mut names: Vec<String> = s
            .files
            .iter()
            .filter(|((r, at, _), text)| r == repo && at == rev && text.is_ok())
            .filter_map(|((_, _, p), _)| p.strip_prefix(&prefix))
            .chain(
                s.everywhere
                    .keys()
                    .filter(|(r, _)| r == repo)
                    .filter_map(|(_, p)| p.strip_prefix(&prefix)),
            )
            .filter(|name| !name.contains('/'))
            .map(str::to_string)
            .collect();
        if names.is_empty() {
            return Err(ReadError::NotFound {
                what: format!("{path} at {rev}"),
            });
        }
        names.sort();
        names.dedup();
        Ok(names)
    }

    fn open_pulls(&self, repo: &RepoSlug, base: Option<&str>) -> Read<Vec<PullRequest>> {
        match self.state.borrow().open_pulls.get(repo) {
            Some(Ok(p)) => Ok(p
                .iter()
                .filter(|p| base.is_none_or(|b| p.base_ref == b))
                .cloned()
                .collect()),
            Some(Err(e)) => Err(e.clone()),
            None => not_scripted(format!("open PRs of {repo}")),
        }
    }

    fn pull(&self, repo: &RepoSlug, number: u64) -> Read<PullRequest> {
        let s = self.state.borrow();
        let lists = [s.open_pulls.get(repo), s.merged_pulls.get(repo)];
        if lists.iter().all(Option::is_none) {
            return not_scripted(format!("PR #{number}"));
        }
        for list in lists.into_iter().flatten() {
            match list {
                Ok(list) => {
                    if let Some(p) = list.iter().find(|p| p.number == number) {
                        return Ok(p.clone());
                    }
                }
                Err(e) => return Err(e.clone()),
            }
        }
        Err(ReadError::NotFound {
            what: format!("PR #{number}"),
        })
    }

    fn updated_pull_rows(
        &self,
        repo: &RepoSlug,
        since: Option<Timestamp>,
        handled_at_since: &[u64],
        limit: usize,
    ) -> Read<Vec<PullRow>> {
        let s = self.state.borrow();
        match s.updated_pulls.get(repo) {
            Some(v) => v.clone().map(|pulls| {
                let mut rows: Vec<PullRow> = pulls
                    .iter()
                    .map(|p| PullRow {
                        number: p.number,
                        updated_at: s
                            .listed_at
                            .get(&(repo.clone(), p.number))
                            .copied()
                            .or(p.updated_at),
                    })
                    .collect();
                rows.sort_by_key(|r| (r.updated_at, r.number));
                rows.retain(|r| match (since, r.updated_at) {
                    (Some(s), Some(u)) if u < s => false,
                    (Some(s), Some(u)) if u == s => !handled_at_since.contains(&r.number),
                    _ => true,
                });
                rows.truncate(limit);
                rows
            }),
            None => not_scripted(format!("updated PRs of {repo}")),
        }
    }

    fn sync_pulls(&self, repo: &RepoSlug, numbers: &[u64]) -> Read<Vec<PullRequest>> {
        let mut s = self.state.borrow_mut();
        s.sync_reads.push(numbers.to_vec());
        if let Some(d) = numbers
            .iter()
            .find_map(|n| s.slow_sync_reads.get(n).copied())
        {
            s.elapsed += d;
        }
        if let Some(e) = numbers.iter().find_map(|n| s.failing_sync_reads.get(n)) {
            return Err(e.clone());
        }
        let lists = [
            s.updated_pulls.get(repo),
            s.open_pulls.get(repo),
            s.merged_pulls.get(repo),
        ];
        if lists.iter().all(Option::is_none) {
            return not_scripted(format!("PRs of {repo}"));
        }
        let mut out = Vec::new();
        for n in numbers {
            let mut found = None;
            for list in lists.iter().flatten() {
                match list {
                    Ok(list) => {
                        if let Some(p) = list.iter().find(|p| p.number == *n) {
                            found = Some(p.clone());
                            break;
                        }
                    }
                    Err(e) => return Err(e.clone()),
                }
            }
            out.extend(found);
        }
        Ok(out)
    }

    fn merged_pulls(
        &self,
        repo: &RepoSlug,
        base: Option<&str>,
        since: Option<Timestamp>,
        limit: usize,
    ) -> Read<Vec<PullRequest>> {
        match self.state.borrow().merged_pulls.get(repo) {
            Some(Ok(p)) => {
                let list: Vec<PullRequest> = p
                    .iter()
                    .filter(|p| base.is_none_or(|b| p.base_ref == b))
                    .filter(|p| match (since, p.merged_at) {
                        (Some(s), Some(m)) => m >= s,
                        (Some(_), None) => false,
                        (None, _) => true,
                    })
                    .cloned()
                    .collect();
                if list.len() > limit {
                    return Err(ReadError::unreadable(
                        format!("merged PRs of {repo}"),
                        format!("more than {limit} merged PRs"),
                    ));
                }
                Ok(list)
            }
            Some(Err(e)) => Err(e.clone()),
            None => not_scripted(format!("merged PRs of {repo}")),
        }
    }

    fn closed_pulls(
        &self,
        repo: &RepoSlug,
        since: Timestamp,
        limit: usize,
    ) -> Read<Vec<PullRequest>> {
        match self.state.borrow().closed_pulls.get(repo) {
            Some(Ok(p)) => {
                let list: Vec<PullRequest> = p
                    .iter()
                    .filter(|p| p.updated_at.is_none_or(|u| u >= since))
                    .cloned()
                    .collect();
                if list.len() > limit {
                    return Err(ReadError::unreadable(
                        format!("closed PRs of {repo}"),
                        format!("more than {limit} closed PRs"),
                    ));
                }
                Ok(list)
            }
            Some(Err(e)) => Err(e.clone()),
            None => Ok(Vec::new()),
        }
    }

    fn pull_files(&self, repo: &RepoSlug, number: u64) -> Read<Vec<String>> {
        match self.state.borrow().pull_files.get(&(repo.clone(), number)) {
            Some(f) => f.clone(),
            None => not_scripted(format!("files of PR #{number}")),
        }
    }

    fn commit_pulls(&self, repo: &RepoSlug, sha: &str) -> Read<Vec<CommitPull>> {
        let mut state = self.state.borrow_mut();
        state.commit_pull_reads.push(sha.to_string());
        match state.commit_pulls.get(&(repo.clone(), sha.to_string())) {
            Some(p) => p.clone(),
            None => not_scripted(format!("PRs of commit {sha}")),
        }
    }

    fn required_checks(&self, repo: &RepoSlug, branch: &str) -> Read<RequiredChecks> {
        match self
            .state
            .borrow()
            .required_checks
            .get(&(repo.clone(), branch.to_string()))
        {
            Some(r) => r.clone(),
            None => not_scripted(format!("required checks of {branch}")),
        }
    }

    fn rulesets(&self, repo: &RepoSlug) -> Read<Vec<Ruleset>> {
        match self.state.borrow().rulesets.get(repo) {
            Some(r) => r.clone(),
            None => not_scripted(format!("rulesets of {repo}")),
        }
    }

    fn issue_comments(&self, repo: &RepoSlug, number: u64) -> Read<Vec<Comment>> {
        match self.state.borrow().comments.get(&(repo.clone(), number)) {
            Some(c) => c.clone(),
            None => not_scripted(format!("comments of #{number}")),
        }
    }

    fn check_runs(&self, repo: &RepoSlug, sha: &str, name: &str) -> Read<Vec<CheckRunInfo>> {
        let mut s = self.state.borrow_mut();
        s.check_run_reads.push(format!("{repo}@{sha} {name}"));
        Ok(s.check_runs
            .get(&(repo.clone(), sha.to_string()))
            .map(|runs| {
                runs.iter()
                    .filter(|(r, _)| r.name == name)
                    .map(|(r, _)| r.clone())
                    .collect()
            })
            .unwrap_or_default())
    }

    fn release(&self, repo: &RepoSlug, tag: &str) -> Read<Release> {
        match self
            .state
            .borrow()
            .releases
            .get(&(repo.clone(), tag.to_string()))
        {
            Some(r) => r.clone(),
            None => Err(ReadError::NotFound {
                what: format!("release {tag}"),
            }),
        }
    }

    fn workflow_runs(
        &self,
        repo: &RepoSlug,
        workflow: &str,
        branch: Option<&str>,
        head_sha: Option<&str>,
        event: Option<&str>,
    ) -> Read<Vec<WorkflowRun>> {
        match self
            .state
            .borrow()
            .runs
            .get(&(repo.clone(), workflow.to_string()))
        {
            Some(Ok(runs)) => Ok(runs
                .iter()
                .filter(|r| branch.is_none_or(|b| r.head_branch == b))
                .filter(|r| head_sha.is_none_or(|s| r.head_sha == s))
                .filter(|r| event.is_none_or(|e| r.event == e))
                .cloned()
                .collect()),
            Some(Err(e)) => Err(e.clone()),
            None => not_scripted(format!("runs of {workflow}")),
        }
    }

    fn run_jobs(&self, repo: &RepoSlug, run_id: u64) -> Read<Vec<Job>> {
        match self.state.borrow().jobs.get(&(repo.clone(), run_id)) {
            Some(j) => j.clone(),
            None => not_scripted(format!("jobs of run {run_id}")),
        }
    }

    fn run_artifacts(&self, repo: &RepoSlug, run_id: u64) -> Read<Vec<Artifact>> {
        match self.state.borrow().artifacts.get(&(repo.clone(), run_id)) {
            Some(a) => a.clone(),
            None => not_scripted(format!("artifacts of run {run_id}")),
        }
    }

    fn artifact_file(&self, repo: &RepoSlug, artifact_id: u64, path: &str) -> Read<String> {
        match self
            .state
            .borrow()
            .artifact_files
            .get(&(repo.clone(), artifact_id, path.to_string()))
        {
            Some(f) => f.clone(),
            None => not_scripted(format!("{path} in artifact {artifact_id}")),
        }
    }

    fn merge_pull(
        &self,
        repo: &RepoSlug,
        number: u64,
        head_sha: &str,
        method: MergeMethod,
    ) -> Write<String> {
        self.record(format!(
            "merge {repo}#{number} at {head_sha} {}",
            method.as_str()
        ))?;
        let merge_sha = format!("merge-of-{number}");
        let mut s = self.state.borrow_mut();
        let moved = match s.open_pulls.get_mut(repo) {
            Some(Ok(list)) => list
                .iter()
                .position(|p| p.number == number)
                .map(|i| list.remove(i)),
            _ => None,
        };
        if let Some(mut pull) = moved {
            pull.state = PrState::Merged;
            pull.merged_at = Some(Timestamp::now());
            pull.merge_commit_sha = Some(merge_sha.clone());
            pull.merged_by = s.identity.as_ref().map(|i| Actor {
                login: i.login(),
                is_bot: matches!(i, Identity::App { .. }),
            });
            if let Ok(list) = s
                .merged_pulls
                .entry(repo.clone())
                .or_insert_with(|| Ok(Vec::new()))
            {
                list.insert(0, pull);
            }
        }
        Ok(merge_sha)
    }

    fn draft_pull(&self, repo: &RepoSlug, number: u64) -> Write<()> {
        self.record(format!("draft-pull {repo}#{number}"))?;
        if let Some(Ok(prs)) = self.state.borrow_mut().open_pulls.get_mut(repo) {
            if let Some(pr) = prs.iter_mut().find(|p| p.number == number) {
                pr.draft = true;
            }
        }
        Ok(())
    }
    fn ready_pull(&self, repo: &RepoSlug, number: u64) -> Write<()> {
        self.record(format!("ready-pull {repo}#{number}"))?;
        if let Some(Ok(prs)) = self.state.borrow_mut().open_pulls.get_mut(repo) {
            if let Some(pr) = prs.iter_mut().find(|p| p.number == number) {
                pr.draft = false;
            }
        }
        Ok(())
    }
    fn conflict_files(&self, repo: &RepoSlug, pr: &PullRequest) -> Read<Vec<String>> {
        self.state
            .borrow()
            .conflict_files
            .get(&(repo.clone(), pr.number))
            .cloned()
            .unwrap_or_else(|| Err(ReadError::unreadable("conflicting paths", "not scripted")))
    }

    fn update_branch(&self, repo: &RepoSlug, number: u64, head_sha: &str) -> Write<()> {
        self.record(format!("update-branch {repo}#{number} at {head_sha}"))
    }

    fn reset_branch(&self, repo: &RepoSlug, branch: &str, sha: &str) -> Write<()> {
        self.record(format!("reset-branch {repo} {branch} at {sha}"))?;
        if let Some(reference) = self
            .state
            .borrow_mut()
            .branches
            .get_mut(repo)
            .and_then(|branches| branches.iter_mut().find(|r| r.name == branch))
        {
            reference.sha = sha.to_string();
        }
        Ok(())
    }

    fn delete_branch(&self, repo: &RepoSlug, branch: &str) -> Write<()> {
        self.record(format!("delete-branch {repo} {branch}"))?;
        if let Some(list) = self.state.borrow_mut().branches.get_mut(repo) {
            list.retain(|b| b.name != branch);
        }
        Ok(())
    }

    fn create_tag(&self, repo: &RepoSlug, tag: &str, sha: &str, message: &str) -> Write<()> {
        self.record(format!("create-tag {repo} {tag} at {sha}"))?;
        let object = format!("tag-object-{tag}");
        let mut s = self.state.borrow_mut();
        s.tag_objects.insert(
            (repo.clone(), object.clone()),
            AnnotatedTag {
                name: tag.to_string(),
                message: message.to_string(),
                tagger_date: None,
                target_sha: sha.to_string(),
                target_type: ObjectType::Commit,
            },
        );
        s.tags.entry(repo.clone()).or_default().push(GitRef {
            name: tag.to_string(),
            sha: object,
            object_type: ObjectType::Tag,
        });
        Ok(())
    }

    fn create_release(&self, repo: &RepoSlug, tag: &str, name: &str, body: &str) -> Write<Release> {
        self.record(format!("create-release {repo} {tag} {name}"))?;
        let identity = self.state.borrow().identity.clone();
        let release = Release {
            id: self.id(),
            tag: tag.to_string(),
            url: format!("https://github.com/{repo}/releases/tag/{tag}"),
            body: body.to_string(),
            draft: false,
            prerelease: false,
            published_at: None,
            author: identity.map(|i| Actor {
                login: i.login(),
                is_bot: true,
            }),
        };
        self.state
            .borrow_mut()
            .releases
            .insert((repo.clone(), tag.to_string()), Ok(release.clone()));
        Ok(release)
    }

    fn delete_release(&self, repo: &RepoSlug, release_id: u64) -> Write<()> {
        self.record(format!("delete-release {repo} {release_id}"))?;
        self.state.borrow_mut().releases.retain(|(r, _), release| {
            r != repo || !release.as_ref().is_ok_and(|x| x.id == release_id)
        });
        Ok(())
    }

    fn delete_tag(&self, repo: &RepoSlug, tag: &str) -> Write<()> {
        self.record(format!("delete-tag {repo} {tag}"))?;
        if let Some(list) = self.state.borrow_mut().tags.get_mut(repo) {
            list.retain(|t| t.name != tag);
        }
        Ok(())
    }

    fn create_branch(&self, repo: &RepoSlug, branch: &str, sha: &str) -> Write<()> {
        self.record(format!("create-branch {repo} {branch} at {sha}"))?;
        self.state
            .borrow_mut()
            .branches
            .entry(repo.clone())
            .or_default()
            .push(GitRef {
                name: branch.to_string(),
                sha: sha.to_string(),
                object_type: ObjectType::Commit,
            });
        Ok(())
    }

    fn add_labels(&self, repo: &RepoSlug, number: u64, labels: &[String]) -> Write<()> {
        self.record(format!("add-labels {repo}#{number} {}", labels.join(", ")))?;
        self.with_open_pull(repo, number, |p| {
            for l in labels {
                if !p.labels.contains(l) {
                    p.labels.push(l.clone());
                }
            }
        });
        Ok(())
    }

    fn remove_label(&self, repo: &RepoSlug, number: u64, label: &str) -> Write<()> {
        self.record(format!("remove-label {repo}#{number} {label}"))?;
        self.with_open_pull(repo, number, |p| p.labels.retain(|l| l != label));
        Ok(())
    }

    fn comment(&self, repo: &RepoSlug, number: u64, body: &str) -> Write<Comment> {
        self.record(format!("comment {repo}#{number} {body}"))?;
        let id = self.id();
        let identity = self.state.borrow().identity.clone();
        let comment = Comment {
            id,
            author: identity.map(|i| Actor {
                login: i.login(),
                is_bot: matches!(i, Identity::App { .. }),
            }),
            body: body.to_string(),
            created_at: None,
            url: format!("https://github.com/{repo}/issues/{number}#issuecomment-{id}"),
        };
        let mut s = self.state.borrow_mut();
        if let Ok(list) = s
            .comments
            .entry((repo.clone(), number))
            .or_insert_with(|| Ok(Vec::new()))
        {
            list.push(comment.clone());
        }
        Ok(comment)
    }

    fn create_check_run(&self, repo: &RepoSlug, run: &NewCheckRun) -> Write<u64> {
        let line = format!(
            "create {repo}@{} {} {}",
            run.head_sha, run.name, run.conclusion
        );
        self.check_run_written(line)?;
        let id = self.id();
        let identity = self.state.borrow().identity.clone();
        let app = match identity {
            Some(Identity::App { slug, .. }) => Some(slug),
            _ => None,
        };
        self.state
            .borrow_mut()
            .check_runs
            .entry((repo.clone(), run.head_sha.clone()))
            .or_default()
            .push((
                CheckRunInfo {
                    id,
                    name: run.name.clone(),
                    app,
                    conclusion: Some(run.conclusion.clone()),
                    external_id: Some(run.external_id.clone()),
                },
                run.clone(),
            ));
        self.roll_up(repo, &run.head_sha, &run.name, &run.conclusion);
        Ok(id)
    }

    fn update_check_run(&self, repo: &RepoSlug, id: u64, run: &NewCheckRun) -> Write<()> {
        self.check_run_written(format!(
            "update {repo} {id} {} {}",
            run.name, run.conclusion
        ))?;
        let mut sha = None;
        for ((_, at), runs) in self.state.borrow_mut().check_runs.iter_mut() {
            if let Some((info, written)) = runs.iter_mut().find(|(r, _)| r.id == id) {
                info.conclusion = Some(run.conclusion.clone());
                info.external_id = Some(run.external_id.clone());
                *written = run.clone();
                sha = Some(at.clone());
            }
        }
        if let Some(sha) = sha {
            self.roll_up(repo, &sha, &run.name, &run.conclusion);
        }
        Ok(())
    }

    fn update_comment(&self, repo: &RepoSlug, comment_id: u64, body: &str) -> Write<()> {
        self.record(format!("update-comment {repo} {comment_id} {body}"))?;
        let mut s = self.state.borrow_mut();
        for list in s.comments.values_mut().flatten() {
            if let Some(c) = list.iter_mut().find(|c| c.id == comment_id) {
                c.body = body.to_string();
            }
        }
        Ok(())
    }

    fn put_file(
        &self,
        repo: &RepoSlug,
        branch: &str,
        path: &str,
        content: &str,
        message: &str,
    ) -> Write<String> {
        self.record(format!("put-file {repo} {branch} {path} ({message})"))?;
        self.state.borrow_mut().files.insert(
            (repo.clone(), branch.to_string(), path.to_string()),
            Ok(content.to_string()),
        );
        Ok(format!("commit-{}", self.id()))
    }

    fn commit_files(
        &self,
        repo: &RepoSlug,
        branch: &str,
        parent: &str,
        files: &[(String, String)],
        message: &str,
    ) -> Write<String> {
        let paths: Vec<String> = files.iter().map(|(p, _)| p.clone()).collect();
        let tip = self
            .state
            .borrow()
            .branches
            .get(repo)
            .and_then(|l| l.iter().find(|b| b.name == branch))
            .map(|b| b.sha.clone());
        if tip.as_deref() != Some(parent) {
            let line = format!("REFUSED commit-files {repo} {branch} on {parent}");
            self.state.borrow_mut().writes.push(line);
            return Err(WriteError {
                what: format!("{branch} moved"),
                status: Some(422),
                detail: format!("{branch} is not at {parent}: not a fast forward"),
            });
        }
        let sha = format!("commit-{}", self.id());
        self.record(format!(
            "commit-files {repo} {branch} on {parent} -> {sha} {} ({message})",
            paths.join(",")
        ))?;
        let mut s = self.state.borrow_mut();
        for (path, content) in files {
            for rev in [sha.as_str(), branch] {
                s.files.insert(
                    (repo.clone(), rev.to_string(), path.clone()),
                    Ok(content.clone()),
                );
            }
        }
        if let Some(b) = s
            .branches
            .get_mut(repo)
            .and_then(|l| l.iter_mut().find(|b| b.name == branch))
        {
            b.sha = sha.clone();
        }
        let ahead = Comparison {
            status: CompareStatus::Ahead,
            ahead_by: 1,
            behind_by: 0,
            commits: vec![CommitSummary {
                sha: sha.clone(),
                first_parent: Some(parent.to_string()),
                subject: message.lines().next().unwrap_or_default().to_string(),
                picked_from: None,
                committed_at: None,
            }],
            files: paths,
            files_cut: false,
            base_committed_at: None,
        };
        for head in [sha.as_str(), branch] {
            s.compares.insert(
                (repo.clone(), parent.to_string(), head.to_string()),
                Ok(ahead.clone()),
            );
        }
        Ok(sha)
    }

    fn create_pull(
        &self,
        repo: &RepoSlug,
        head: &str,
        base: &str,
        title: &str,
        _body: &str,
    ) -> Write<u64> {
        self.record(format!("create-pull {repo} {head} -> {base} {title}"))?;
        Ok(1000 + self.id())
    }

    fn dispatch_workflow(
        &self,
        repo: &RepoSlug,
        workflow: &str,
        git_ref: &str,
        inputs: &[(String, String)],
    ) -> Write<()> {
        let inputs = inputs
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(" ");
        self.record(format!("dispatch {repo} {workflow} on {git_ref} {inputs}"))
    }

    fn request_reviewers(&self, repo: &RepoSlug, number: u64, logins: &[String]) -> Write<()> {
        self.record(format!(
            "request-reviewers {repo}#{number} {}",
            logins.join(", ")
        ))
    }

    fn dismiss_review(
        &self,
        repo: &RepoSlug,
        number: u64,
        review_id: u64,
        message: &str,
    ) -> Write<()> {
        self.record(format!(
            "dismiss-review {repo}#{number} {review_id}: {message}"
        ))?;
        self.with_open_pull(repo, number, |p| {
            for r in p.reviews.iter_mut().filter(|r| r.id == Some(review_id)) {
                r.state = "DISMISSED".into();
            }
        });
        Ok(())
    }
}

/// A plain open PR for tests: green-less (no checks), no review, on `main`.
pub fn pull_request(number: u64) -> PullRequest {
    PullRequest {
        number,
        url: format!("https://github.com/example-org/acme/pull/{number}"),
        title: format!("feat: change {number}"),
        body: String::new(),
        state: PrState::Open,
        draft: false,
        author: Some(Actor {
            login: "author-login".into(),
            is_bot: false,
        }),
        base_ref: "main".into(),
        head_ref: format!("feat/change-{number}"),
        cross_repository: false,
        head_sha: format!("head-{number}"),
        labels: Vec::new(),
        mergeable: Mergeable::Mergeable,
        merge_state: "CLEAN".into(),
        additions: 10,
        deletions: 2,
        created_at: None,
        updated_at: None,
        merged_at: None,
        merged_by: None,
        merge_commit_sha: None,
        checks: Vec::new(),
        reviews: Vec::new(),
        threads: Vec::new(),
        truncated: Vec::new(),
    }
}
