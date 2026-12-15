//! The go of a break-glass patch, run by the command itself with
//! `--publish` (ASDLC-9J6P): no person has to replay shell commands, and a
//! step that fails stops everything before the release tag.
//!
//! The order is the publication's own contract. The publication only
//! deploys a release that is a candidate with a green gate
//! (`asdlc-release-publish.yml`, REQ-CI-076/077), so the go is:
//!
//! 1. a preflight of the rulesets on the release branch: a rule the
//!    launcher's identity cannot bypass refuses the go before any push;
//! 2. the release branch pushed;
//! 3. the candidate tag (`Release-Patch-From:` in its annotation) pushed on
//!    the release commit, which starts the gate;
//! 4. the gate's run on that candidate, waited for until it is green;
//! 5. only then the release tag, pushed, and the GitHub release.
//!
//! Until step 5 nothing is published: a failure leaves at most a branch and
//! a candidate, which the next go or the repaired bridge takes up.

use std::time::{Duration, Instant};

use super::{Git, Ready};
use crate::config::Preparation;

/// The forge the go talks to besides the git remote: GitHub, through `gh`.
pub trait Forge {
    /// The rules on `branch` that would refuse the push of the release
    /// branch and that the current identity cannot bypass, each as a line a
    /// person reads (`ruleset "release" (#12): required_status_checks`).
    /// An error means the rules could not be read.
    fn branch_blockers(&self, repository: &str, branch: &str) -> Result<Vec<String>, String>;
    /// The newest push run of the gate workflow on the candidate `tag` at
    /// `sha`, as the publication reads it.
    fn gate(&self, repository: &str, workflow: &str, sha: &str, tag: &str) -> Result<Gate, String>;
    /// Publish the GitHub release of `tag`, with the notes file.
    fn create_release(
        &self,
        repository: &str,
        tag: &str,
        title: &str,
        notes: &std::path::Path,
    ) -> Result<String, String>;
}

/// The state of the gate on the candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gate {
    /// No run yet, or a run queued or in progress.
    Pending,
    Success,
    /// A completed run that is not green, with its conclusion and link.
    Failed {
        conclusion: String,
        url: String,
    },
}

/// How long the go waits for the gate.
#[derive(Debug, Clone, Copy)]
pub struct Waits {
    /// The longest wait for a green gate.
    pub gate: Duration,
    /// The pause between two reads of the gate.
    pub poll: Duration,
    /// How long a red gate is watched before it is final: the gate's
    /// auto-rerun workflow reruns a failed job once, which brings the run
    /// back to pending.
    pub rerun_grace: Duration,
}

impl Default for Waits {
    fn default() -> Self {
        Waits {
            gate: Duration::from_secs(90 * 60),
            poll: Duration::from_secs(30),
            rerun_grace: Duration::from_secs(5 * 60),
        }
    }
}

/// A patch published.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Published {
    pub candidate: String,
    pub tag: String,
    /// The release's address, as the forge returned it.
    pub release: String,
    /// What the preflight could not establish (rules unreadable), said to
    /// the person without stopping the go: the push itself is the proof.
    pub warnings: Vec<String>,
}

/// Run the go of a prepared patch. Each error says what is already pushed,
/// and that neither the release tag nor the release exists.
pub fn publish(
    prep: &Preparation,
    dir: &std::path::Path,
    remote: &str,
    repository: &str,
    ready: &Ready,
    forge: &dyn Forge,
    waits: Waits,
) -> Result<Published, String> {
    let git = Git { dir };
    let mut warnings = Vec::new();
    let stop = |done: &str, why: String| -> String {
        format!(
            "{why}. Done so far: {done}. Not done: the release tag {} and the release; nothing is published",
            ready.tag
        )
    };

    // 1. The rulesets, before anything leaves the checkout.
    match forge.branch_blockers(repository, &ready.branch) {
        Ok(blockers) if blockers.is_empty() => {}
        Ok(blockers) => {
            return Err(stop(
                "nothing pushed",
                format!(
                    "the rules of {repository} refuse the push of {} to this identity, which cannot bypass them: {}. Add the identity that runs the break-glass (its App) to the bypass list of each ruleset, then run the go again",
                    ready.branch,
                    blockers.join("; ")
                ),
            ));
        }
        Err(e) => warnings.push(format!(
            "the rules on {} could not be read ({e}); the push decides",
            ready.branch
        )),
    }

    // 2. The release branch.
    git.run(&[
        "push",
        "--quiet",
        remote,
        &format!("{0}:refs/heads/{0}", ready.branch),
    ])
    .map_err(|e| {
        stop(
            "nothing pushed",
            format!("the push of {} was refused: {e}", ready.branch),
        )
    })?;
    let pushed = format!("{} pushed", ready.branch);

    // 3. The candidate, a patch's: the gate runs on it.
    let candidate = next_candidate(prep, &git, remote, ready)?;
    git.run(&[
        "tag",
        "-a",
        &candidate,
        &ready.head,
        "-m",
        &format!("Release candidate {candidate}"),
        "-m",
        &format!("Release-Patch-From: {}", ready.from),
    ])
    .map_err(|e| {
        stop(
            &pushed,
            format!("the candidate {candidate} could not be tagged: {e}"),
        )
    })?;
    if let Err(e) = git.run(&["push", "--quiet", remote, &format!("refs/tags/{candidate}")]) {
        let _ = git.run(&["tag", "-d", &candidate]);
        return Err(stop(
            &pushed,
            format!("the push of the candidate {candidate} was refused: {e}"),
        ));
    }
    let pushed = format!("{pushed}, {candidate} pushed");

    // 4. The gate, green on the candidate.
    wait_for_gate(prep, repository, &candidate, ready, forge, waits).map_err(|e| {
        stop(
            &pushed,
            format!(
                "{e}. Once the gate is green on {candidate} (rerun its failed jobs if a test is flaky), finish with: git tag -a {tag} {head} -m 'Release {tag}' -m 'Release-Patch-From: {from}' && git push {remote} refs/tags/{tag} && gh release create {tag} --repo {repository} --title '{product} {version}' --notes-file {notes}",
                tag = ready.tag,
                head = ready.head,
                from = ready.from,
                product = prep.product,
                version = ready.version,
                notes = ready.notes.display(),
            ),
        )
    })?;

    // 5. The release tag, then the release: the publication starts on it.
    git.run(&[
        "tag",
        "-a",
        &ready.tag,
        &ready.head,
        "-m",
        &format!("Release {}", ready.tag),
        "-m",
        &format!("Release-Patch-From: {}", ready.from),
    ])
    .map_err(|e| stop(&pushed, format!("the release tag could not be made: {e}")))?;
    if let Err(e) = git.run(&[
        "push",
        "--quiet",
        remote,
        &format!("refs/tags/{}", ready.tag),
    ]) {
        let _ = git.run(&["tag", "-d", &ready.tag]);
        return Err(stop(
            &pushed,
            format!("the push of {} was refused: {e}", ready.tag),
        ));
    }
    let release = forge
        .create_release(
            repository,
            &ready.tag,
            &format!("{} {}", prep.product, ready.version),
            &ready.notes,
        )
        .map_err(|e| {
            format!(
                "{} is tagged and pushed, but its release could not be created ({e}); publish it with: gh release create {} --repo {repository} --title '{} {}' --notes-file {}",
                ready.tag,
                ready.tag,
                prep.product,
                ready.version,
                ready.notes.display()
            )
        })?;
    Ok(Published {
        candidate,
        tag: ready.tag.clone(),
        release,
        warnings,
    })
}

/// The next candidate of the patch's version: `rc.1`, or the one after the
/// highest already tagged here or on the remote.
fn next_candidate(
    prep: &Preparation,
    git: &Git,
    remote: &str,
    ready: &Ready,
) -> Result<String, String> {
    let version = ready.version.to_string();
    let first = prep
        .candidate_tag
        .replace("{version}", &version)
        .replace("{rc}", "1");
    let (before, after) = prep
        .candidate_tag
        .replace("{version}", &version)
        .split_once("{rc}")
        .map(|(b, a)| (b.to_string(), a.to_string()))
        .ok_or("release.candidate_tag has no {rc}")?;
    let remote_tags = git
        .run(&["ls-remote", "--tags", "--refs", remote])
        .unwrap_or_default();
    let local_tags = git.run(&["tag", "--list"]).unwrap_or_default();
    let highest = remote_tags
        .lines()
        .filter_map(|l| l.split('\t').nth(1)?.strip_prefix("refs/tags/"))
        .chain(local_tags.lines())
        .filter_map(|t| {
            t.strip_prefix(before.as_str())?
                .strip_suffix(after.as_str())?
                .parse::<u64>()
                .ok()
        })
        .max();
    Ok(match highest {
        None => first,
        Some(n) => format!("{before}{}{after}", n + 1),
    })
}

fn wait_for_gate(
    prep: &Preparation,
    repository: &str,
    candidate: &str,
    ready: &Ready,
    forge: &dyn Forge,
    waits: Waits,
) -> Result<(), String> {
    let start = Instant::now();
    let mut red_since: Option<Instant> = None;
    let mut unread = None;
    loop {
        match forge.gate(repository, &prep.gate_workflow, &ready.head, candidate) {
            Ok(Gate::Success) => return Ok(()),
            Ok(Gate::Pending) => {
                red_since = None;
                unread = None;
            }
            Ok(Gate::Failed { conclusion, url }) => {
                let since = *red_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= waits.rerun_grace {
                    return Err(format!(
                        "the gate {} on {candidate} is {conclusion} ({url})",
                        prep.gate_workflow
                    ));
                }
            }
            // A read that fails is retried until the wait ends.
            Err(e) => unread = Some(e),
        }
        if start.elapsed() >= waits.gate {
            return Err(format!(
                "the gate {} on {candidate} was not green after {} minutes{}",
                prep.gate_workflow,
                waits.gate.as_secs() / 60,
                unread.map_or_else(String::new, |e| format!(" (last read: {e})"))
            ));
        }
        std::thread::sleep(waits.poll);
    }
}

/// GitHub through the `gh` command, with the identity it is logged in as
/// (`GH_TOKEN`, or `gh auth`).
pub struct GhForge;

fn gh(args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new("gh")
        .args(args)
        .output()
        .map_err(|e| format!("gh could not run: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "gh {} failed: {}",
            args.first().copied().unwrap_or_default(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The rule types that never refuse the push of a new branch whose commits
/// descend from a published tag.
const HARMLESS: &[&str] = &["deletion", "non_fast_forward", "required_linear_history"];

/// Of the rules on a branch (`GET /repos/{r}/rules/branches/{branch}`), the
/// rulesets that can refuse the push, with their rule types: `(id, types)`.
pub fn blocking_rulesets(rules: &serde_json::Value) -> Vec<(u64, Vec<String>)> {
    let mut out: Vec<(u64, Vec<String>)> = Vec::new();
    for rule in rules.as_array().into_iter().flatten() {
        let Some(kind) = rule["type"].as_str() else {
            continue;
        };
        if HARMLESS.contains(&kind) {
            continue;
        }
        let id = rule["ruleset_id"].as_u64().unwrap_or(0);
        match out.iter_mut().find(|(i, _)| *i == id) {
            Some((_, kinds)) => kinds.push(kind.to_string()),
            None => out.push((id, vec![kind.to_string()])),
        }
    }
    out
}

/// Whether the identity reading a ruleset (`GET /repos/{r}/rulesets/{id}`)
/// can bypass it on a direct push: only `always` lets a push through.
pub fn can_bypass(ruleset: &serde_json::Value) -> bool {
    ruleset["current_user_can_bypass"].as_str() == Some("always")
}

impl Forge for GhForge {
    fn branch_blockers(&self, repository: &str, branch: &str) -> Result<Vec<String>, String> {
        let rules: serde_json::Value = serde_json::from_str(&gh(&[
            "api",
            &format!("repos/{repository}/rules/branches/{branch}"),
        ])?)
        .map_err(|e| format!("the rules are not JSON: {e}"))?;
        let mut blockers = Vec::new();
        for (id, kinds) in blocking_rulesets(&rules) {
            let ruleset: serde_json::Value = serde_json::from_str(&gh(&[
                "api",
                &format!("repos/{repository}/rulesets/{id}?includes_parents=true"),
            ])?)
            .map_err(|e| format!("the ruleset {id} is not JSON: {e}"))?;
            if !can_bypass(&ruleset) {
                blockers.push(format!(
                    "ruleset \"{}\" (#{id}): {}",
                    ruleset["name"].as_str().unwrap_or("?"),
                    kinds.join(", ")
                ));
            }
        }
        Ok(blockers)
    }

    fn gate(&self, repository: &str, workflow: &str, sha: &str, tag: &str) -> Result<Gate, String> {
        let runs: serde_json::Value = serde_json::from_str(&gh(&[
            "api",
            &format!(
                "repos/{repository}/actions/workflows/{workflow}/runs?head_sha={sha}&event=push&per_page=100"
            ),
        ])?)
        .map_err(|e| format!("the gate's runs are not JSON: {e}"))?;
        Ok(gate_of(&runs, sha, tag))
    }

    fn create_release(
        &self,
        repository: &str,
        tag: &str,
        title: &str,
        notes: &std::path::Path,
    ) -> Result<String, String> {
        let notes = notes.to_string_lossy();
        Ok(gh(&[
            "release",
            "create",
            tag,
            "--repo",
            repository,
            "--verify-tag",
            "--title",
            title,
            "--notes-file",
            &notes,
        ])?
        .trim()
        .to_string())
    }
}

/// The gate as the publication reads it: the newest push run on the
/// candidate's tag and commit decides.
pub fn gate_of(runs: &serde_json::Value, sha: &str, tag: &str) -> Gate {
    let run = runs["workflow_runs"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| r["head_sha"] == sha && r["head_branch"] == tag && r["event"] == "push");
    let Some(run) = run else {
        return Gate::Pending;
    };
    match (run["status"].as_str(), run["conclusion"].as_str()) {
        (Some("completed"), Some("success")) => Gate::Success,
        (Some("completed"), conclusion) => Gate::Failed {
            conclusion: conclusion.unwrap_or("unknown").to_string(),
            url: run["html_url"].as_str().unwrap_or_default().to_string(),
        },
        _ => Gate::Pending,
    }
}
