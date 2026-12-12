//! The GitHub → item sync (`docs/reference/livela-contract.md` §5): a pass a
//! host runs beside the bridge, through the same inputs, that keeps a
//! project's tickets current with their PRs even when no surface is open.
//! It does three things and nothing else:
//!
//! - it links a PR that names a ticket of the project to that ticket
//!   ([`names_item`]), as a tracker's own GitHub integration does; a link a
//!   person removed is never laid again, and a link the bridge laid that
//!   the open PR no longer names is removed ([`drop_stale`]);
//! - it records on each open ticket the status of each PR linked to it
//!   ([`PrStatus`]): draft, open with its checks, held by the ticket's
//!   contract ([`held`]), merged, released in a tag, closed.
//! - it mirrors on each open ticket the reviews of each PR linked to it
//!   ([`PrReviews`]), read-only: each reviewer's latest verdict, as GitHub
//!   holds it (BR-ASDLC-038), on a tracker that keeps them.
//!
//! It never moves a status, an assignee, a label or a description: those
//! are the bridge's. It talks to the tracker through the `Tracker` trait and
//! to GitHub through the App, and needs no person's token. The method does
//! not require it.
//!
//! It reads the PRs updated after its checkpoint, oldest first and a bounded
//! number per pass, then the PRs linked to tickets still open, in small
//! batches; its memory (the checkpoint, the links it laid, the PRs it
//! follows) is a file beside the action log, kept by the host. A value
//! already on the item is never written again, so a pass with nothing new
//! writes nothing in the tracker (contract §2).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::action_log::{ActionLog, Outcome};
use crate::config::Config;
use crate::github::{CompareStatus, GitHub, PrState, PullRequest, RepoSlug, Timestamp};
use crate::job::{Host, PassOutcome, RepositoryHost};
use crate::lock::TickLock;
use crate::method::checks::{self, CheckState};
use crate::method::contract::Verdict;
use crate::method::release::shape::Shape;
use crate::method::vocabulary::Status;
use crate::quota::Pace;
use crate::tick::link::link_action_url;
use crate::tracker::{Checks, PrReviews, PrStatus, Tracker};

/// The PRs after the checkpoint one pass handles at most, oldest first: a
/// catch-up spreads over passes instead of failing each one.
const PER_PASS: usize = 50;
/// The followed PRs one pass reads at most, in turn from where the last
/// one stopped.
const FOLLOWED_PER_PASS: usize = 100;
/// The PRs read in one request: GitHub times out on large ones.
const BATCH: usize = 25;

/// One pass for a host that embeds the crate: the configuration read at
/// the repository's default branch with the instance overlay as a value
/// (`crate::embed::read_config`), the GitHub client the host built
/// (`crate::host::app_github`). Its memory goes beside `host.log_path`.
pub fn pass_from_repository(host: &RepositoryHost, github: &dyn GitHub) -> PassOutcome {
    let read = match crate::embed::read_config(github, &host.repository, host.instance.as_ref()) {
        Ok(r) => r,
        Err(e) => return PassOutcome::failed(e.to_string()),
    };
    run(
        &read.config,
        host.tracker,
        github,
        host.budget,
        host.log_path.clone(),
        host.env,
        &Instant::now,
        Remember::Yes,
    )
}

/// One pass from a configuration file on the host's disk, with the GitHub
/// client the configuration asks for.
pub fn pass(host: &Host) -> PassOutcome {
    let config = match Config::load(host.config_path) {
        Ok(c) => c,
        Err(errors) => {
            return PassOutcome::failed(format!(
                "{}: invalid configuration: {errors}",
                host.config_path.display()
            ));
        }
    };
    let github = match crate::host::github(&config, host.env) {
        Ok(g) => g,
        Err(e) => return PassOutcome::failed(e),
    };
    pass_with(host, &config, &github)
}

/// One pass with a given configuration and GitHub client (tests, and hosts
/// that build their own). `host.config_path` is not read.
pub fn pass_with(host: &Host, config: &Config, github: &dyn GitHub) -> PassOutcome {
    pass_with_clock(host, config, github, &Instant::now)
}

/// [`pass_with`] for `sync --dry-run`, with the command line's dry clients:
/// it reads its memory beside `host.log_path` but never writes it, and
/// takes no lock, as a dry tick.
pub(crate) fn dry_pass_with(host: &Host, config: &Config, github: &dyn GitHub) -> PassOutcome {
    run(
        config,
        host.tracker,
        github,
        host.budget,
        host.log_path.clone(),
        host.env,
        &Instant::now,
        Remember::No,
    )
}

/// [`pass_with`] reading the time from `now`: the tests give it a clock the
/// fake GitHub advances, so a time budget never depends on the runner's
/// speed (ASDLC-HVUN).
pub(crate) fn pass_with_clock(
    host: &Host,
    config: &Config,
    github: &dyn GitHub,
    now: &dyn Fn() -> Instant,
) -> PassOutcome {
    run(
        config,
        host.tracker,
        github,
        host.budget,
        host.log_path.clone(),
        host.env,
        now,
        Remember::Yes,
    )
}

/// Whether a pass writes its memory and takes its lock: a dry run does
/// neither.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Remember {
    Yes,
    No,
}

/// The memory of the sync between its passes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Memory {
    /// The last PR handled, ordered by `(updated_at, number)`. `since` is
    /// absent in a new repository: its first pass starts at history's start.
    since: Option<String>,
    #[serde(default)]
    handled_at_since: BTreeSet<u64>,
    /// `(PR URL, ticket)`: the links the bridge laid, this sync or the
    /// tick's merge pass ([`TickLinks`]). One the tracker no longer has, a
    /// person removed: it is never laid again. One the open PR no longer
    /// names, the sync removes, and forgets (ASDLC-85SU).
    laid: BTreeSet<(String, String)>,
    /// The PRs linked to a ticket still open, by URL, and the PRs whose
    /// last handling failed: read again until every ticket they are linked
    /// to is resolved, or until they go through.
    followed: BTreeMap<String, u64>,
    /// The followed PR the last pass stopped after, when it could not read
    /// them all: the next one goes on from there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    followed_after: Option<String>,
}

/// The file of the sync's memory beside the action log
/// (`<owner>-<name>.sync.json` beside `<owner>-<name>.jsonl`).
pub fn memory_path(log: &Path) -> PathBuf {
    let stem = log
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    log.with_file_name(format!("{stem}.sync.json"))
}

fn load(path: &Path) -> Result<Memory, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text)
            .map_err(|e| format!("{} is not the sync's memory: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Memory::default()),
        Err(e) => Err(format!("{} could not be read: {e}", path.display())),
    }
}

fn save(path: &Path, memory: &Memory) -> std::io::Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        crate::action_log::private_dir(dir)?;
    }
    let text = serde_json::to_string_pretty(memory).expect("the memory serialises");
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// What one pass did, for its line.
#[derive(Default)]
struct Tally {
    read: usize,
    links: usize,
    unlinks: usize,
    statuses: usize,
    reviews: usize,
    failures: Vec<String>,
}

#[allow(clippy::too_many_arguments)]
fn run(
    config: &Config,
    tracker: &dyn Tracker,
    github: &dyn GitHub,
    budget: Option<Duration>,
    log_path: Option<PathBuf>,
    env: &dyn Fn(&str) -> Option<String>,
    now: &dyn Fn() -> Instant,
    remember: Remember,
) -> PassOutcome {
    let started = now();
    let deadline = budget.map(|b| started + b);
    let Some(repo) = RepoSlug::parse(&config.product.repository) else {
        return PassOutcome::failed("product.repository is not <owner>/<repo>");
    };
    let log = log_path.or_else(|| ActionLog::default_path(&repo, env));
    let path = log.as_deref().map(memory_path);
    // One sync at a time per repository; its own lock, apart from the tick's.
    // A dry run writes nothing: no lock, no memory (it is read, below).
    let writable = path.clone().filter(|_| remember == Remember::Yes);
    let _lock = match &writable {
        Some(p) => {
            let lock_path = TickLock::beside(p);
            match TickLock::try_acquire(&lock_path) {
                Ok(Some(l)) => Some(l),
                Ok(None) => {
                    return PassOutcome {
                        ok: true,
                        message: format!(
                            "{repo}: a GitHub sync is already running (lock {}): this one does nothing",
                            lock_path.display()
                        ),
                    };
                }
                Err(e) => {
                    return PassOutcome::failed(format!(
                        "{repo}: the sync's lock {} could not be taken: {e}",
                        lock_path.display()
                    ));
                }
            }
        }
        None => None,
    };
    // The sync can wait: with little left of the GitHub quota, it reads
    // nothing and keeps its checkpoint for a pass after the reset.
    let quota = crate::quota::read(github, &repo);
    if quota.pace() != Pace::Normal {
        return PassOutcome {
            ok: true,
            message: format!(
                "{repo}: GitHub sync skipped, little is left of the GitHub quota: the next pass resumes at the checkpoint; {}",
                quota.line().unwrap_or_default()
            ),
        };
    }
    // Both sides readable before anything is written.
    if let Err(e) = tracker.identity() {
        return PassOutcome::failed(format!("{repo}: the tracker: {e}"));
    }
    if let Err(e) = github.identity() {
        return PassOutcome::failed(format!("{repo}: GitHub identity: {e}"));
    }
    let mut memory = match &path {
        Some(p) => match load(p) {
            Ok(m) => m,
            Err(e) => return PassOutcome::failed(format!("{repo}: {e}")),
        },
        None => Memory::default(),
    };
    let before = memory.clone();
    let since = memory.since.as_deref().and_then(Timestamp::parse);
    let prefixes = match prefixes(config, tracker) {
        Ok(p) => p,
        Err(e) => return PassOutcome::failed(format!("{repo}: the tracker: {e}")),
    };

    let handled: Vec<_> = memory.handled_at_since.iter().copied().collect();
    let rows = match github.updated_pull_rows(&repo, since, &handled, PER_PASS) {
        Ok(r) => r,
        Err(e) => return PassOutcome::failed(format!("{repo}: the PRs after the checkpoint: {e}")),
    };
    let over = || deadline.is_some_and(|d| now() >= d);
    let mut tally = Tally::default();
    let mut releases = Releases::new(config, &repo, github);
    let mut tick_links = TickLinks::new(log, &repo);
    let mut stop = None;
    let mut checkpointed = 0;
    // The PRs handled in this pass, by URL: a followed one is not read twice.
    let mut done = BTreeSet::new();

    // The PRs after the checkpoint, oldest first, read a small batch at a
    // time; the checkpoint moves (and is written) after each one, so a pass
    // stopped by its budget or by GitHub keeps what it did.
    'rows: for batch in rows.chunks(BATCH) {
        if over() {
            stop = Some(Stop::Budget);
            break;
        }
        let numbers: Vec<u64> = batch.iter().map(|r| r.number).collect();
        let pulls = match github.sync_pulls(&repo, &numbers) {
            Ok(p) => p,
            Err(e) => {
                tally
                    .failures
                    .push(format!("the PRs after the checkpoint: {e}"));
                stop = Some(Stop::Unreadable);
                break;
            }
        };
        for row in batch {
            if over() {
                stop = Some(Stop::Budget);
                break 'rows;
            }
            // A PR GitHub no longer knows has nothing left to sync.
            if let Some(pr) = pulls.iter().find(|p| p.number == row.number) {
                tally.read += 1;
                done.insert(pr.url.clone());
                if let Err(e) = handle(
                    tracker,
                    &prefixes,
                    &mut releases,
                    &mut tick_links,
                    pr,
                    &mut memory,
                    &mut tally,
                ) {
                    // Read again with the followed PRs until it goes
                    // through: one PR that fails never holds back the rest.
                    tally.failures.push(format!("PR #{}: {e}", pr.number));
                    memory.followed.insert(pr.url.clone(), pr.number);
                }
            }
            // The list's update time, not the PR's: a PR updated since the
            // list was read is listed again by the next pass, and the
            // checkpoint never jumps past a row this pass did not handle.
            let Some(updated) = row.updated_at else {
                tally.failures.push(format!(
                    "PR #{}: the list gives no update time for the checkpoint",
                    row.number
                ));
                continue;
            };
            if memory.since.as_deref() != Some(&updated.to_string()) {
                memory.since = Some(updated.to_string());
                memory.handled_at_since.clear();
            }
            memory.handled_at_since.insert(row.number);
            checkpointed += 1;
            if let Some(p) = &writable {
                if let Err(e) = save(p, &memory) {
                    tally.failures.push(format!(
                        "the checkpoint after PR #{} could not be written: {e}",
                        row.number
                    ));
                    stop = Some(Stop::Unreadable);
                    break 'rows;
                }
            }
        }
    }

    // The PRs followed, from where the last pass stopped and around, a
    // bounded number per pass: each is read in turn however many there are.
    let mut followed_read = 0;
    if stop.is_none() {
        // A settled PR must not become a permanent GitHub poll. Decide from
        // the tracker facts we already mirrored: an updated PR is still
        // discovered by `updated_pull_rows`, so a reopen or a newly linked
        // PR re-enters the normal path without polling every old PR.
        let settled: Vec<String> = memory
            .followed
            .keys()
            .filter(|url| !done.contains(*url) && !needs_github(tracker, url))
            .cloned()
            .collect();
        for url in settled {
            memory.followed.remove(&url);
        }
        let all: Vec<(String, u64)> = memory
            .followed
            .iter()
            .filter(|(url, _)| !done.contains(*url))
            .map(|(u, n)| (u.clone(), *n))
            .collect();
        let from = memory
            .followed_after
            .as_ref()
            .map_or(0, |after| all.partition_point(|(u, _)| u <= after));
        let mut turn: Vec<(String, u64)> =
            all[from..].iter().chain(&all[..from]).cloned().collect();
        let whole = turn.len() <= FOLLOWED_PER_PASS;
        turn.truncate(FOLLOWED_PER_PASS);
        let mut last = None;
        'followed: for batch in turn.chunks(BATCH) {
            if over() {
                stop = Some(Stop::Budget);
                break;
            }
            let numbers: Vec<u64> = batch.iter().map(|(_, n)| *n).collect();
            let pulls = match github.sync_pulls(&repo, &numbers) {
                Ok(p) => p,
                Err(e) => {
                    tally.failures.push(format!("the PRs followed: {e}"));
                    stop = Some(Stop::Unreadable);
                    break;
                }
            };
            for (url, number) in batch {
                if over() {
                    stop = Some(Stop::Budget);
                    break 'followed;
                }
                match pulls.iter().find(|p| p.number == *number) {
                    None => {
                        memory.followed.remove(url);
                    }
                    Some(pr) => {
                        tally.read += 1;
                        followed_read += 1;
                        if let Err(e) = handle(
                            tracker,
                            &prefixes,
                            &mut releases,
                            &mut tick_links,
                            pr,
                            &mut memory,
                            &mut tally,
                        ) {
                            tally.failures.push(format!("PR #{number}: {e}"));
                        }
                    }
                }
                last = Some(url.clone());
            }
        }
        memory.followed_after = if stop.is_none() && whole {
            None
        } else {
            last.or(memory.followed_after.take())
        };
    }

    let mut message = format!(
        "{repo}: GitHub sync: {} PR(s) read, {} link(s) laid, {} status(es) recorded",
        tally.read, tally.links, tally.statuses
    );
    if tally.unlinks > 0 {
        message.push_str(&format!(
            ", {} link(s) the PR no longer names removed",
            tally.unlinks
        ));
    }
    if tally.reviews > 0 {
        message.push_str(&format!(", {} review mirror(s) recorded", tally.reviews));
    }
    let mut saved = true;
    if let (Some(p), true) = (&writable, memory != before) {
        if let Err(e) = save(p, &memory) {
            message.push_str(&format!(
                "; its memory {} could not be written: {e}",
                p.display()
            ));
            saved = false;
        }
    }
    let at = memory
        .since
        .as_deref()
        .map(|s| format!("after the checkpoint {s}"))
        .unwrap_or_else(|| "at the start of the history".into());
    match stop {
        Some(Stop::Budget) => message.push_str(&format!(
            "; the time budget is spent: the next pass resumes {at}"
        )),
        Some(Stop::Unreadable) => {
            message.push_str(&format!("; stopped: the next pass resumes {at}"))
        }
        None if rows.len() == PER_PASS => message.push_str(&format!(
            "; {PER_PASS} PR(s) after the checkpoint per pass: the next pass goes on {at}"
        )),
        None => {}
    }
    if followed_read > 0 || !memory.followed.is_empty() {
        message.push_str(&format!(
            "; {followed_read} of {} PR(s) followed read",
            memory.followed.len()
        ));
    }
    if let Some(line) = quota.line() {
        message.push_str(&format!("; {line}"));
    }
    // On the job's line: a host keeps one line per pass.
    if !tally.failures.is_empty() {
        const SHOWN: usize = 10;
        message.push_str(&format!(
            "; {} failure(s): {}",
            tally.failures.len(),
            tally
                .failures
                .iter()
                .take(SHOWN)
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join("; ")
        ));
        if tally.failures.len() > SHOWN {
            message.push_str(&format!("; and {} more", tally.failures.len() - SHOWN));
        }
    }
    // A pass the budget stopped after some work is a step of a catch-up;
    // one that could do nothing within it is a failure.
    let stuck = stop == Some(Stop::Budget) && checkpointed == 0 && tally.read == 0;
    PassOutcome {
        ok: !stuck && saved && tally.failures.is_empty(),
        message,
    }
}

/// Whether a followed PR can still change a ticket's GitHub facts.
///
/// Tracker errors fail closed: the PR stays followed. Resolved tickets need
/// nothing, and Post Deploy needs only its tracker contract once every linked
/// PR has already been recorded closed or released. A merely merged PR stays
/// followed until a publication turns that fact into `Released`.
fn needs_github(tracker: &dyn Tracker, pr_url: &str) -> bool {
    let Ok(keys) = tracker.items_linked_to_pr(pr_url) else {
        return true;
    };
    // It may be followed because handling (including laying its link) failed.
    // With no tracker link yet there is no settled fact from which to drop it.
    if keys.is_empty() {
        return true;
    }
    keys.into_iter().any(|key| {
        let Ok(item) = tracker.get(&key) else {
            return true;
        };
        if item.archived || item.state.is_resolved() {
            return false;
        }
        if item.state.status != Some(Status::PostDeploy) {
            return true;
        }
        !matches!(
            tracker.pr_status(&key, pr_url),
            Ok(Some(PrStatus::Released(_) | PrStatus::Closed))
        )
    })
}

/// Why a pass stopped before the end of its work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    /// Its time budget is spent.
    Budget,
    /// GitHub could not be read, or the checkpoint written (in the failures).
    Unreadable,
}

/// Link `pr` to the tickets it names, drop the links the bridge laid that
/// it no longer names, then record its status on the tickets it is linked to.
fn handle(
    tracker: &dyn Tracker,
    prefixes: &[String],
    releases: &mut Releases,
    tick_links: &mut TickLinks,
    pr: &PullRequest,
    memory: &mut Memory,
    tally: &mut Tally,
) -> Result<(), String> {
    link(tracker, prefixes, tick_links, pr, memory, tally)?;
    drop_stale(tracker, pr, memory, tally)?;
    record(tracker, releases, pr, memory, tally)
}

/// The links the tick's merge pass laid: the `link <PR URL>` entries done
/// in the action log beside the sync's memory, read once per pass and only
/// when needed. A log that cannot be read says no link is the tick's: the
/// link is then kept, as a person's would be.
struct TickLinks {
    log: Option<PathBuf>,
    repo: String,
    pairs: Option<BTreeSet<(String, String)>>,
}

impl TickLinks {
    fn new(log: Option<PathBuf>, repo: &RepoSlug) -> TickLinks {
        TickLinks {
            log,
            repo: repo.to_string(),
            pairs: None,
        }
    }

    /// Whether the tick laid the link of `url` on `key`.
    fn laid(&mut self, url: &str, key: &str) -> bool {
        let (log, repo) = (&self.log, &self.repo);
        self.pairs
            .get_or_insert_with(|| {
                let entries = log
                    .as_deref()
                    .and_then(|p| ActionLog::read(p).ok())
                    .map(|(e, _)| e)
                    .unwrap_or_default();
                entries
                    .into_iter()
                    .filter(|e| &e.repo == repo && e.outcome == Outcome::Done)
                    .filter_map(|e| {
                        let url = link_action_url(&e.action)?.to_string();
                        Some((url, e.object))
                    })
                    .collect()
            })
            .iter()
            .any(|(u, k)| u == url && k.eq_ignore_ascii_case(key))
    }
}

/// Whether the PR still names the ticket `key`, by any rule the bridge
/// links on: the sync's ([`names_item`]) or the tracker's item links in the
/// body, which the tick reads too. In doubt, it does: the link stays.
fn still_named(tracker: &dyn Tracker, pr: &PullRequest, key: &str) -> bool {
    names_item(key, &pr.head_ref, &pr.title, &pr.body)
        || tracker
            .keys_in_text(&pr.body)
            .iter()
            .any(|k| k.eq_ignore_ascii_case(key))
}

/// Remove from the tracker each link the bridge laid on an open PR
/// ([`Memory::laid`]) that the PR no longer names in its branch, its title
/// or its body (ASDLC-85SU): a renamed PR is then judged on the links it
/// still has. A link a person laid is never in the memory, so never
/// removed; nor is one on a merged or closed PR, which a release reads. A
/// tracker that removes no link keeps them all.
fn drop_stale(
    tracker: &dyn Tracker,
    pr: &PullRequest,
    memory: &mut Memory,
    tally: &mut Tally,
) -> Result<(), String> {
    if pr.state != PrState::Open {
        return Ok(());
    }
    let stale: Vec<String> = memory
        .laid
        .iter()
        .filter(|(url, key)| *url == pr.url && !still_named(tracker, pr, key))
        .map(|(_, key)| key.clone())
        .collect();
    if stale.is_empty() || !tracker.unlinks_prs() {
        return Ok(());
    }
    let linked = tracker
        .items_linked_to_pr(&pr.url)
        .map_err(|e| e.to_string())?;
    for key in stale {
        // Gone already: a person removed it, and the memory keeps it so
        // that it is never laid again.
        if !linked.iter().any(|k| k.eq_ignore_ascii_case(&key)) {
            continue;
        }
        tracker
            .unlink_pr(&key, &pr.url)
            .map_err(|e| e.to_string())?;
        // Forgotten: a PR that names the ticket again is linked again.
        memory.laid.remove(&(pr.url.clone(), key));
        tally.unlinks += 1;
    }
    Ok(())
}

/// The prefixes of the project's tickets: `tracker.team_keys`, or the
/// tracker's team key.
fn prefixes(config: &Config, tracker: &dyn Tracker) -> crate::tracker::TResult<Vec<String>> {
    if !config.tracker.team_keys.is_empty() {
        return Ok(config.tracker.team_keys.clone());
    }
    Ok(vec![tracker.team_key()?])
}

/// Link `pr` to each ticket of the project it names and does not link yet.
/// A link already there that the tick laid is noted as the bridge's, so that
/// it is dropped too once the PR no longer names it.
fn link(
    tracker: &dyn Tracker,
    prefixes: &[String],
    tick_links: &mut TickLinks,
    pr: &PullRequest,
    memory: &mut Memory,
    tally: &mut Tally,
) -> Result<(), String> {
    let mut keys = candidates(prefixes, &[&pr.head_ref, &pr.title, &pr.body]);
    keys.extend(tracker.keys_in_text(&pr.body));
    keys.sort();
    keys.dedup();
    let named: Vec<String> = keys
        .into_iter()
        .filter(|k| names_item(k, &pr.head_ref, &pr.title, &pr.body))
        .collect();
    if named.is_empty() {
        return Ok(());
    }
    let linked = tracker
        .items_linked_to_pr(&pr.url)
        .map_err(|e| e.to_string())?;
    for key in named {
        let item = match tracker.get(&key) {
            Ok(i) => i,
            Err(e) if e.is_not_found() => continue,
            Err(e) => return Err(e.to_string()),
        };
        let pair = (pr.url.clone(), item.key.clone());
        if memory.laid.contains(&pair) {
            continue;
        }
        if linked.iter().any(|k| k.eq_ignore_ascii_case(&item.key)) {
            if tick_links.laid(&pr.url, &item.key) {
                memory.laid.insert(pair);
            }
            continue;
        }
        tracker
            .link_pr(&item.key, &pr.url, &pr.title)
            .map_err(|e| e.to_string())?;
        memory.laid.insert(pair);
        tally.links += 1;
    }
    Ok(())
}

/// Record the status of `pr` on each open ticket it is linked to, and
/// follow it while one is open.
fn record(
    tracker: &dyn Tracker,
    releases: &mut Releases,
    pr: &PullRequest,
    memory: &mut Memory,
    tally: &mut Tally,
) -> Result<(), String> {
    let linked = tracker
        .items_linked_to_pr(&pr.url)
        .map_err(|e| e.to_string())?;
    let mut open = Vec::new();
    for key in linked {
        match tracker.get(&key) {
            Ok(item) if !item.state.is_resolved() && !item.archived => open.push(item),
            Ok(_) => {}
            Err(e) if e.is_not_found() => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    if open.is_empty() {
        memory.followed.remove(&pr.url);
        return Ok(());
    }
    memory.followed.insert(pr.url.clone(), pr.number);
    let keys: Vec<String> = open.iter().map(|i| i.key.clone()).collect();
    mirror_reviews(tracker, pr, &keys, tally)?;
    if !tracker.holds_pr_status() {
        return Ok(());
    }
    let base = status_of(pr, releases)?;
    for item in open {
        let key = item.key;
        let status =
            held(&base, &Verdict::of(Some(&item.description))).unwrap_or_else(|| base.clone());
        if tracker
            .pr_status(&key, &pr.url)
            .map_err(|e| e.to_string())?
            .as_ref()
            == Some(&status)
        {
            continue;
        }
        tracker
            .record_pr_status(&key, &pr.url, &status)
            .map_err(|e| e.to_string())?;
        tally.statuses += 1;
    }
    Ok(())
}

/// Mirror the PR's GitHub reviews on each open ticket linked to it,
/// read-only (BR-ASDLC-038): GitHub is the source, the tracker only shows
/// them. A review list GitHub cut is never mirrored partial.
fn mirror_reviews(
    tracker: &dyn Tracker,
    pr: &PullRequest,
    open: &[String],
    tally: &mut Tally,
) -> Result<(), String> {
    if !tracker.holds_pr_reviews() || pr.truncated.iter().any(|t| t == "reviews") {
        return Ok(());
    }
    let reviews = PrReviews::of(&pr.reviews);
    for key in open {
        let known = tracker
            .pr_reviews(key, &pr.url)
            .map_err(|e| e.to_string())?;
        if known.as_ref() == Some(&reviews) || (known.is_none() && reviews.0.is_empty()) {
            continue;
        }
        tracker
            .record_pr_reviews(key, &pr.url, &reviews)
            .map_err(|e| e.to_string())?;
        tally.reviews += 1;
    }
    Ok(())
}

/// The held status of an open PR whose ticket's contract the bridge holds
/// (rule C9VD: the same [`Verdict`] as the gate, the hold comment and the
/// `spl-asdlc / contract` check), with the verdict's missing parts; `None`
/// when the contract is complete or the PR is not open and ready. A PR whose
/// checks fail stays failing: the bridge waits on its CI before it reads
/// the contract. A held PR is never recorded as passing (rule 4HQX).
pub fn held(status: &PrStatus, verdict: &Verdict) -> Option<PrStatus> {
    match status {
        PrStatus::Open(Checks::Failing) => None,
        PrStatus::Open(_) if verdict.holds() => Some(PrStatus::Held(verdict.missing().to_vec())),
        _ => None,
    }
}

/// Where a PR stands, from GitHub alone.
fn status_of(pr: &PullRequest, releases: &mut Releases) -> Result<PrStatus, String> {
    Ok(match pr.state {
        PrState::Closed => PrStatus::Closed,
        PrState::Merged => match pr.merge_commit_sha.as_deref() {
            Some(sha) => match releases.containing(sha)? {
                Some(tag) => PrStatus::Released(tag),
                None => PrStatus::Merged,
            },
            None => PrStatus::Merged,
        },
        PrState::Open if pr.draft => PrStatus::Draft,
        PrState::Open => PrStatus::Open(match checks::state(&pr.checks, &BTreeSet::new()) {
            CheckState::Green => Checks::Passing,
            CheckState::Red => Checks::Failing,
            CheckState::None => Checks::None,
            CheckState::Pending | CheckState::Unreadable => Checks::Pending,
        }),
    })
}

/// The release tags of the product, read once per pass, oldest version
/// first, and which one first holds a commit.
struct Releases<'a> {
    shape: Shape,
    repo: &'a RepoSlug,
    github: &'a dyn GitHub,
    tags: Option<Vec<String>>,
    found: BTreeMap<String, Option<String>>,
}

impl<'a> Releases<'a> {
    fn new(config: &Config, repo: &'a RepoSlug, github: &'a dyn GitHub) -> Releases<'a> {
        Releases {
            shape: Shape::of(&config.product.name, &config.release),
            repo,
            github,
            tags: None,
            found: BTreeMap::new(),
        }
    }

    /// The oldest release tag whose commit holds `sha`, or `None`.
    fn containing(&mut self, sha: &str) -> Result<Option<String>, String> {
        if let Some(t) = self.found.get(sha) {
            return Ok(t.clone());
        }
        if self.tags.is_none() {
            let mut tags: Vec<_> = self
                .github
                .tags(self.repo, self.shape.release_tag_prefix())
                .map_err(|e| e.to_string())?
                .into_iter()
                .filter_map(|t| self.shape.parse_release(&t.name).map(|v| (v, t.name)))
                .collect();
            tags.sort();
            self.tags = Some(tags.into_iter().map(|(_, n)| n).collect());
        }
        let tags = self.tags.as_deref().unwrap_or_default();
        let holds = |tag: &str| -> Result<bool, String> {
            self.github
                .compare_status(self.repo, sha, tag)
                .map(|s| matches!(s, CompareStatus::Ahead | CompareStatus::Identical))
                .map_err(|e| e.to_string())
        };
        // Not in the newest release: in none. A release holds what the
        // ones before it hold, so the oldest that holds it is found by
        // halves: a few compares, not one per release (hundreds of tags
        // made one PR take most of a pass's budget).
        let found = match tags.last() {
            Some(newest) if holds(newest)? => {
                let (mut lo, mut hi) = (0, tags.len() - 1);
                while lo < hi {
                    let mid = lo + (hi - lo) / 2;
                    if holds(&tags[mid])? {
                        hi = mid;
                    } else {
                        lo = mid + 1;
                    }
                }
                Some(tags[lo].clone())
            }
            _ => None,
        };
        self.found.insert(sha.to_string(), found.clone());
        Ok(found)
    }
}

/// The identifiers of the shape `<prefix>-<code>` in the texts, for each
/// prefix, as written (the tracker resolves them).
fn candidates(prefixes: &[String], texts: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for text in texts {
        let lower = text.to_ascii_lowercase();
        for prefix in prefixes {
            let needle = format!("{}-", prefix.to_ascii_lowercase());
            let mut from = 0;
            while let Some(k) = lower[from..].find(&needle) {
                let start = from + k;
                let code_start = start + needle.len();
                let code: String = text[code_start..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric())
                    .collect();
                let before_ok = start == 0 || !text.as_bytes()[start - 1].is_ascii_alphanumeric();
                if before_ok && !code.is_empty() {
                    out.push(format!("{}-{code}", &text[start..code_start - 1]));
                }
                from = start + 1;
            }
        }
    }
    out
}

/// The spans of `<letters and digits>-<code>` in `hay`, the code matched
/// without case and followed by no letter or digit; the prefix is any short
/// run before the dash (the human prefix of a Livela id may change).
fn id_spans(hay: &str, code: &str) -> Vec<(usize, usize)> {
    let h = hay.to_ascii_lowercase();
    let needle = format!("-{}", code.to_ascii_lowercase());
    let bytes = h.as_bytes();
    let alnum = |i: usize| bytes.get(i).is_some_and(|b| b.is_ascii_alphanumeric());
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(k) = h[from..].find(&needle) {
        let dash = from + k;
        let end = dash + needle.len();
        let mut start = dash;
        while start > 0 && alnum(start - 1) && dash - (start - 1) <= 8 {
            start -= 1;
        }
        if start < dash && (start == 0 || !alnum(start - 1)) && !alnum(end) {
            out.push((start, end));
        }
        from = dash + 1;
    }
    out
}

const ITEM_SCHEME: &str = "livela://item/";

/// Whether a PR names the ticket `key` (`TD-7K3F`), by the rules a tracker
/// links on (Livela's `pr_names_item`, which `docs/agents/process.md` step 5
/// asks of a PR): its branch (`claude/td-7k3f-fix`: the id right after the
/// start or a `/`, then a `-` or the end), its title (`feat: … (TD-7K3F)`),
/// or its body on purpose only: a line that starts with `Refs`, `Closes`,
/// `Fixes`, `Resolves` or `Linear:` followed by the id or a link carrying
/// it, or the item's address `livela://item/TD-7K3F`. A body that mentions a
/// ticket in passing names none.
pub fn names_item(key: &str, branch: &str, title: &str, body: &str) -> bool {
    let Some(code) = key
        .rsplit('-')
        .next()
        .filter(|c| !c.is_empty() && *c != key)
    else {
        return false;
    };
    let b = branch.as_bytes();
    let in_branch = id_spans(branch, code)
        .into_iter()
        .any(|(s, e)| (s == 0 || b[s - 1] == b'/') && (e == b.len() || b[e] == b'-'));
    if in_branch || !id_spans(title, code).is_empty() {
        return true;
    }
    let item_link = body.match_indices(ITEM_SCHEME).any(|(i, m)| {
        let id: String = body[i + m.len()..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect();
        id_spans(&id, code)
            .into_iter()
            .any(|(s, e)| s == 0 && e == id.len())
    });
    item_link
        || body.lines().any(|l| {
            let l = l
                .trim_start()
                .trim_start_matches(['-', '*', '>'])
                .trim_start();
            let lower = l.to_ascii_lowercase();
            ["refs", "closes", "fixes", "resolves", "linear"]
                .iter()
                .any(|w| {
                    // The word itself (not "referenced"), then a colon or a
                    // space, then the id.
                    lower
                        .strip_prefix(w)
                        .is_some_and(|rest| rest.starts_with(':') || rest.starts_with(' '))
                        && !id_spans(&l[w.len()..], code).is_empty()
                })
        })
}

#[cfg(test)]
mod tests;
