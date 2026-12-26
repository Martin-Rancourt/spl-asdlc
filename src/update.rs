//! Stable binary updates, constrained by the host's explicitly chosen major.
//!
//! A release is installed only when this repository's App published it and
//! its archive carries a build provenance attestation of this repository's
//! binaries workflow, run at the release's own tag (ASDLC-9FEC): a token
//! with `contents: write` can create a release and upload an archive and its
//! `SHA256SUMS`, but can neither publish as the App nor write an
//! attestation, which takes `attestations: write`.
//!
//! A tag name is not a barrier: whoever may push a tag `v<X.Y.Z>`, the App's
//! own token included, gets an attestation of `binaries.yml` at that tag for
//! whatever the tag points to. So the commit the attestation names as its
//! source must also be on the default branch or on a release branch
//! (`release/<YYYY-MM-DD-HH-MM>-utc`, the name the cut gives), the branches
//! the review and the release cycle guard (ASDLC-J8BB). That holds against a
//! token the branch rulesets stop; a token on a ruleset's bypass list can
//! still push to those branches, which only the repository's rulesets close.
//!
//! What that check does not stop (ASDLC-N8W3, a risk the owner accepted):
//! whoever holds the App's own token can create a branch of that name at a
//! commit of their own. The App creates the release branches in the cut, so
//! no rule can refuse it the creation, and every record of a cut is one the
//! App writes. Closing it takes a second identity for the cut.
//!
//! The attestation is read from GitHub's store for this repository, but is
//! trusted only once its Sigstore bundle verifies against the pinned
//! public-good trust root (`crate::sigstore`, ASDLC-BAJR): the DSSE
//! signature by the signing certificate's key, the certificate chained to
//! Sigstore's Fulcio, valid when Rekor integrated the entry, and Rekor's
//! signed inclusion promise for this very envelope. The certificate's
//! identity must be [`BUILD_WORKFLOW`] at the release's tag in this
//! repository, issued by GitHub Actions' OIDC, on a GitHub-hosted runner,
//! for the same source commit as the statement. Storing an attestation in
//! GitHub's API is no longer enough: it must be signed by a certificate
//! Fulcio issued to that workflow run.
//!
//! What stays trusted: Sigstore's public-good Fulcio and Rekor (the pinned
//! keys), GitHub Actions' OIDC issuer, and GitHub's answers about the
//! repository's branches. The Rekor entry's Merkle inclusion proof is not
//! checked (its signed inclusion promise is), and a bundle that carries no
//! inclusion promise, such as one from Rekor v2, is refused.
use std::path::{Path, PathBuf};
use std::process::Command;

use semver::Version;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::sigstore::{self, Trust};

const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// The slug of the App that publishes this repository's releases: the
/// bridge's App tags and publishes a release on its GO, and appears as the
/// author `<slug>[bot]` (of every release `v<X.Y.Z>` so far). A release
/// anyone else published, a person or another bot, is never installed by
/// the updater. Bound to [`REPOSITORY`], as both name this repository: a
/// fork that publishes its own releases changes both.
const PUBLISHER_SLUG: &str = "spl-asdlc";

/// The publishing App's bot login, `<slug>[bot]`.
fn publisher() -> String {
    format!("{PUBLISHER_SLUG}[bot]")
}

/// The workflow that builds the archives and attests them. It is a reusable
/// workflow: the attestation's builder is it, whichever workflow called it.
const BUILD_WORKFLOW: &str = ".github/workflows/binaries.yml";

/// The prefix of this repository's release branches: a release's source
/// commit is on one of them, or on the default branch (ASDLC-J8BB).
const RELEASE_BRANCHES: &str = "release/";

/// Whether `branch` has the name the cut gives a release branch,
/// `release/<YYYY-MM-DD-HH-MM>-utc`: no other branch under `release/` counts
/// as one (ASDLC-N8W3).
fn is_release_branch(branch: &str) -> bool {
    let shape = "dddd-dd-dd-dd-dd-utc";
    branch.strip_prefix(RELEASE_BRANCHES).is_some_and(|stamp| {
        stamp.len() == shape.len()
            && stamp.bytes().zip(shape.bytes()).all(|(b, s)| match s {
                b'd' => b.is_ascii_digit(),
                _ => b == s,
            })
    })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunnerConfig {
    pub major: u64,
    pub files: Vec<PathBuf>,
    #[serde(default = "interval")]
    pub interval_seconds: u64,
    pub queue_url: Option<String>,
    pub queue_token: Option<String>,
}
fn interval() -> u64 {
    300
}
impl RunnerConfig {
    fn apply_queue(&self, bridge: &mut crate::config::Bridge) {
        bridge.queue_url = self.queue_url.clone();
        bridge.queue_token = self
            .queue_token
            .as_deref()
            .and_then(|s| s.strip_prefix("env:"))
            .filter(|s| !s.is_empty())
            .map(|s| crate::config::SecretRef::Env(s.into()));
    }

    pub fn queue_checks(&self) -> Vec<crate::doctor::Check> {
        use crate::doctor::{Check, Verdict};
        if self.queue_url.is_none() {
            return vec![Check {
                name: "runner webhook queue".into(),
                verdict: Verdict::Ok,
                detail: "disabled; periodic polling only".into(),
                fix: None,
            }];
        }
        self.files
            .iter()
            .map(|file| match crate::config::Config::load(file) {
                Ok(mut project) => {
                    self.apply_queue(&mut project.bridge);
                    let mut check = crate::doctor::webhook_queue(&project);
                    check.name = format!("runner webhook queue ({})", project.product.repository);
                    check
                }
                Err(_) => Check {
                    name: "runner webhook queue".into(),
                    verdict: Verdict::Invalid,
                    detail: "cannot load served configuration".into(),
                    fix: None,
                },
            })
            .collect()
    }

    pub fn read(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let config: Self = toml::from_str(&text).map_err(|e| e.to_string())?;
        if config.files.is_empty() || config.interval_seconds == 0 {
            return Err("runner needs files and a positive interval_seconds".into());
        }
        Ok(config)
    }
}

#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    author: Option<Author>,
}
#[derive(Debug, Deserialize)]
struct Author {
    login: String,
}
/// Whether the App of [`PUBLISHER_SLUG`] published the release. A login
/// that ends in `[bot]` is an App's: no person can take it.
fn published_by_the_app(r: &Release) -> bool {
    r.author
        .as_ref()
        .is_some_and(|a| a.login.eq_ignore_ascii_case(&publisher()))
}
/// The highest stable release of `major` above `current` that the App
/// published. A release anyone else published is passed over: it is neither
/// installed nor allowed to hold the App's back.
fn candidate(releases: &[Release], current: &Version, major: u64) -> Option<Version> {
    releases
        .iter()
        .filter(|r| !r.draft && !r.prerelease && published_by_the_app(r))
        .filter_map(|r| Version::parse(r.tag_name.strip_prefix('v')?).ok())
        .filter(|v| v.major == major && v.pre.is_empty() && v.build.is_empty() && v > current)
        .max()
}

fn download(url: &str) -> Result<Vec<u8>, String> {
    // Public release endpoints only. Never send the bridge's API credentials.
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(60)))
        .user_agent(concat!("spl-asdlc/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    agent
        .get(url)
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .with_config()
        .limit(64 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| e.to_string())
}
/// What the updater reads, by URL: [`download`], or a test's answers.
type Fetch<'a> = &'a dyn Fn(&str) -> Result<Vec<u8>, String>;

fn slug() -> Result<&'static str, String> {
    REPOSITORY
        .strip_prefix("https://github.com/")
        .ok_or_else(|| "not a GitHub repository".to_string())
}
fn latest(fetch: Fetch, current: &Version, major: u64) -> Result<Option<Version>, String> {
    let slug = slug()?;
    let mut best = None;
    // Do not use /latest: an older major can still receive patches. Exhaust the
    // release list; refuse a truncated history rather than guessing its winner.
    for page in 1..=100 {
        let bytes = fetch(&format!(
            "https://api.github.com/repos/{slug}/releases?per_page=100&page={page}"
        ))?;
        let releases: Vec<Release> = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        if let Some(v) = candidate(&releases, current, major) {
            best = Some(best.map_or(v.clone(), |old: Version| old.max(v)));
        }
        if releases.len() < 100 {
            return Ok(best);
        }
    }
    Err("release history exceeds the update limit".into())
}
fn target() -> Result<&'static str, String> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Ok("x86_64-unknown-linux-gnu"),
        ("macos", "aarch64") => Ok("aarch64-apple-darwin"),
        ("macos", "x86_64") => Ok("x86_64-apple-darwin"),
        ("windows", "x86_64") => Ok("x86_64-pc-windows-msvc"),
        _ => Err("no published binary for this target".into()),
    }
}
fn verify(bytes: &[u8], sums: &[u8], name: &str) -> Result<(), String> {
    let sums = std::str::from_utf8(sums).map_err(|e| e.to_string())?;
    let expected: Vec<_> = sums
        .lines()
        .filter_map(|line| {
            let (hash, file) = line.split_once(char::is_whitespace)?;
            (file.trim().trim_start_matches('*') == name).then_some(hash)
        })
        .collect();
    if expected.len() != 1 || expected[0] != format!("{:x}", Sha256::digest(bytes)) {
        return Err("release archive checksum missing, ambiguous or invalid".into());
    }
    Ok(())
}

/// The predicate of a GitHub build provenance attestation
/// (`actions/attest-build-provenance`) and its build type.
const PROVENANCE: &str = "https://slsa.dev/provenance/v1";
const GITHUB_WORKFLOW_BUILD: &str = "https://actions.github.io/buildtypes/workflow/v1";

/// Whether `bundle`, a Sigstore bundle as GitHub's attestations API serves
/// it, attests the build provenance of the archive `name` whose sha256 is
/// `digest`, built on a GitHub-hosted runner by `builder`
/// (`https://github.com/<owner>/<repo>/<workflow>@<ref>`) in `repository`
/// (`https://github.com/<owner>/<repo>`) from its `source` ref
/// (`refs/tags/<tag>`). The bundle must verify against `trust`, signed by
/// a certificate Fulcio issued to `builder` for that same run (module
/// documentation). Returns the source commit the statement names.
fn attests(
    bundle: &Value,
    trust: &Trust,
    repository: &str,
    builder: &str,
    source: &str,
    name: &str,
    digest: &str,
) -> Result<String, String> {
    let verified = sigstore::verify(bundle, trust)?;
    if verified.payload_type != "application/vnd.in-toto+json" {
        return Err("not an in-toto statement".into());
    }
    let statement: Value =
        serde_json::from_slice(&verified.payload).map_err(|e| format!("statement: {e}"))?;
    if statement["_type"].as_str() != Some("https://in-toto.io/Statement/v1")
        || statement["predicateType"].as_str() != Some(PROVENANCE)
    {
        return Err("not a build provenance statement".into());
    }
    let subject = statement["subject"].as_array().is_some_and(|all| {
        all.iter().any(|s| {
            s["name"].as_str() == Some(name)
                && s["digest"]["sha256"]
                    .as_str()
                    .is_some_and(|d| d.eq_ignore_ascii_case(digest))
        })
    });
    if !subject {
        return Err(format!("its subjects do not include {name} at this digest"));
    }
    let definition = &statement["predicate"]["buildDefinition"];
    let same = |v: &Value, want: &str| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case(want));
    if definition["buildType"].as_str() != Some(GITHUB_WORKFLOW_BUILD)
        || !same(
            &definition["externalParameters"]["workflow"]["repository"],
            repository,
        )
    {
        return Err(format!("not built by a workflow of {repository}"));
    }
    let built_by = &statement["predicate"]["runDetails"]["builder"]["id"];
    if !same(built_by, builder) {
        return Err(format!(
            "built by {}, not {builder}",
            built_by.as_str().unwrap_or("an unnamed builder")
        ));
    }
    if definition["internalParameters"]["github"]["runner_environment"].as_str()
        != Some("github-hosted")
    {
        return Err("not built on a GitHub-hosted runner".into());
    }
    let uri = format!("git+{repository}@{source}");
    let commits: Vec<&str> = definition["resolvedDependencies"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| same(&d["uri"], &uri))
        .filter_map(|d| d["digest"]["gitCommit"].as_str())
        .collect();
    let commit = match commits[..] {
        [commit] if commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()) => {
            commit.to_ascii_lowercase()
        }
        _ => return Err(format!("it names no single source commit of {uri}")),
    };
    signed_by(&verified.identity, repository, builder, source, &commit)?;
    Ok(commit)
}

/// The OIDC issuer of GitHub Actions' workflow tokens.
const GITHUB_ACTIONS_ISSUER: &str = "https://token.actions.githubusercontent.com";

/// Whether the signing certificate's `identity` is the run the statement
/// describes: `builder` in `repository`, issued by GitHub Actions, on a
/// GitHub-hosted runner, building `source` at `commit`.
fn signed_by(
    identity: &sigstore::Identity,
    repository: &str,
    builder: &str,
    source: &str,
    commit: &str,
) -> Result<(), String> {
    let is =
        |v: &Option<String>, want: &str| v.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(want));
    if !is(&identity.issuer, GITHUB_ACTIONS_ISSUER) {
        return Err("its signing certificate was not issued to a GitHub Actions run".into());
    }
    if !identity.san.eq_ignore_ascii_case(builder) {
        return Err(format!("signed by {}, not {builder}", identity.san));
    }
    if !is(&identity.source_repository, repository)
        || !is(&identity.source_ref, source)
        || !is(&identity.source_digest, commit)
    {
        return Err(format!(
            "its signing certificate is not for {source} at {commit} of {repository}"
        ));
    }
    if !is(&identity.runner_environment, "github-hosted") {
        return Err("its signing certificate is not of a GitHub-hosted runner".into());
    }
    Ok(())
}

/// Whether `commit` is on the default branch or on a release branch of this
/// repository: that branch's head is the commit or a descendant of it
/// (GitHub's compare of the commit with the branch reads `identical` or
/// `ahead`). Public endpoints, as [`download`]: no credentials.
fn on_a_guarded_branch(fetch: Fetch, slug: &str, commit: &str) -> Result<(), String> {
    let json = |url: String| -> Result<Value, String> {
        fetch(&url).and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()))
    };
    let repository = json(format!("https://api.github.com/repos/{slug}"))?;
    let default = repository["default_branch"]
        .as_str()
        .filter(|b| !b.is_empty())
        .ok_or("the repository names no default branch")?
        .to_string();
    let refs = json(format!(
        "https://api.github.com/repos/{slug}/git/matching-refs/heads/{RELEASE_BRANCHES}"
    ))?;
    let mut branches = vec![default.clone()];
    branches.extend(
        refs.as_array()
            .ok_or("the release branches are unreadable")?
            .iter()
            .filter_map(|r| r["ref"].as_str()?.strip_prefix("refs/heads/"))
            .filter(|b| is_release_branch(b))
            .map(str::to_string),
    );
    for branch in &branches {
        let compare = json(format!(
            "https://api.github.com/repos/{slug}/compare/{commit}...{branch}"
        ))?;
        if matches!(compare["status"].as_str(), Some("identical" | "ahead")) {
            return Ok(());
        }
    }
    Err(format!(
        "its source commit {commit} is on neither {default} nor a {RELEASE_BRANCHES}<YYYY-MM-DD-HH-MM>-utc branch"
    ))
}

/// Check that the archive `name` of the release `tag` has a build provenance
/// attestation of [`BUILD_WORKFLOW`] run at `tag` in this repository, whose
/// source commit is on the default branch or a release branch
/// ([`on_a_guarded_branch`]), and whose bundle verifies against `trust`. A
/// release published before its workflow attested its archives has none,
/// and is not installed.
fn attested(
    fetch: Fetch,
    trust: &Trust,
    tag: &str,
    name: &str,
    archive: &[u8],
) -> Result<(), String> {
    let slug = slug()?;
    let digest = format!("{:x}", Sha256::digest(archive));
    let repository = format!("https://github.com/{slug}");
    let source = format!("refs/tags/{tag}");
    let builder = format!("{repository}/{BUILD_WORKFLOW}@{source}");
    let refused = |why: String| format!("{name} has no valid build provenance attestation: {why}");
    let listing = fetch(&format!(
        "https://api.github.com/repos/{slug}/attestations/sha256:{digest}?per_page=100&predicate_type=provenance"
    ))
    .map_err(refused)?;
    let listing: Value = serde_json::from_slice(&listing).map_err(|e| refused(e.to_string()))?;
    let mut why = "GitHub lists none".to_string();
    for attestation in listing["attestations"].as_array().into_iter().flatten() {
        // The API serves the bundle inline, or at `bundle_url`
        // Snappy-compressed.
        let bundle = match (&attestation["bundle"], attestation["bundle_url"].as_str()) {
            (b, _) if b.is_object() => Ok(b.clone()),
            (_, Some(url)) if url.starts_with("https://") => fetch(url)
                .and_then(|b| unsnappy(&b))
                .and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string())),
            _ => Err("an attestation with no bundle".to_string()),
        };
        match bundle
            .and_then(|b| attests(&b, trust, &repository, &builder, &source, name, &digest))
            .and_then(|commit| on_a_guarded_branch(fetch, slug, &commit))
        {
            Ok(()) => return Ok(()),
            Err(e) => why = e,
        }
    }
    Err(refused(why))
}

/// The largest bundle the updater decompresses.
const MAX_BUNDLE: usize = 16 * 1024 * 1024;

/// Decompress a Snappy block (`application/x-snappy`, the format of an
/// attestation's `bundle_url`): the length as a varint, then literals and
/// copies of earlier output.
fn unsnappy(input: &[u8]) -> Result<Vec<u8>, String> {
    let bad = || "invalid Snappy data".to_string();
    let mut at = 0usize;
    let mut take = |n: usize| -> Result<&[u8], String> {
        let bytes = input
            .get(at..at.checked_add(n).ok_or_else(bad)?)
            .ok_or_else(bad)?;
        at += n;
        Ok(bytes)
    };
    let mut len = 0usize;
    for shift in (0..=28).step_by(7) {
        let b = take(1)?[0];
        len |= usize::from(b & 0x7f) << shift;
        if b < 0x80 {
            break;
        }
        if shift == 28 {
            return Err(bad());
        }
    }
    if len > MAX_BUNDLE {
        return Err("attestation bundle too large".into());
    }
    let le = |b: &[u8]| {
        b.iter()
            .rev()
            .fold(0usize, |n, &x| (n << 8) | usize::from(x))
    };
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        let tag = take(1)?[0];
        let size = usize::from(tag >> 2);
        let (n, offset) = match tag & 3 {
            0 => {
                let n = match size {
                    0..60 => size,
                    _ => le(take(size - 59)?),
                } + 1;
                out.extend_from_slice(take(n)?);
                continue;
            }
            1 => (
                (size & 7) + 4,
                (usize::from(tag >> 5) << 8) | usize::from(take(1)?[0]),
            ),
            2 => (size + 1, le(take(2)?)),
            _ => (size + 1, le(take(4)?)),
        };
        if offset == 0 || offset > out.len() || out.len() + n > len {
            return Err(bad());
        }
        for _ in 0..n {
            out.push(out[out.len() - offset]);
        }
    }
    if out.len() != len || at != input.len() {
        return Err(bad());
    }
    Ok(out)
}
fn installed(path: &Path) -> Result<Version, String> {
    let out = Command::new(path)
        .arg("--version")
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err("binary version check failed".into());
    }
    let text = String::from_utf8(out.stdout).map_err(|e| e.to_string())?;
    Version::parse(
        text.trim()
            .strip_prefix("spl-asdlc ")
            .ok_or("unexpected binary version output")?,
    )
    .map_err(|e| e.to_string())
}
struct Stage(PathBuf);
impl Drop for Stage {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Update the executable at `path`. A changed major is accepted only because
/// the caller explicitly selected it; even then an older version is refused.
/// The caller must run the returned executable on its next pass.
pub fn update(path: &Path, major: u64) -> Result<Option<Version>, String> {
    update_from(&download, &Trust::public_good(), path, major)
}

/// [`update`], reading through `fetch`. Only a release the App published,
/// whose archive matches its `SHA256SUMS` and has a build provenance
/// attestation of [`BUILD_WORKFLOW`] at the release's tag, from a commit on
/// the default branch or a release branch, signed as `trust` verifies, is
/// installed.
fn update_from(
    fetch: Fetch,
    trust: &Trust,
    path: &Path,
    major: u64,
) -> Result<Option<Version>, String> {
    let path = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
    let lock_path = crate::lock::TickLock::beside(&path);
    let _lock = crate::lock::TickLock::try_acquire(&lock_path)
        .map_err(|e| e.to_string())?
        .ok_or("another updater is running")?;
    let current = installed(&path)?;
    let Some(next) = latest(fetch, &current, major)? else {
        return Ok(None);
    };
    let base = format!("spl-asdlc-v{next}-{}", target()?);
    let suffix = if cfg!(windows) { "zip" } else { "tar.gz" };
    let name = format!("{base}.{suffix}");
    let url = format!("{REPOSITORY}/releases/download/v{next}");
    let archive = fetch(&format!("{url}/{name}"))?;
    let sums = fetch(&format!("{url}/SHA256SUMS"))?;
    verify(&archive, &sums, &name)?;
    attested(fetch, trust, &format!("v{next}"), &name, &archive)?;
    install(&path, &current, &next, &base, &name, &archive, &sums)?;
    Ok(Some(next))
}

fn install(
    path: &Path,
    current: &Version,
    next: &Version,
    base: &str,
    name: &str,
    archive: &[u8],
    sums: &[u8],
) -> Result<(), String> {
    verify(archive, sums, name)?;
    let dir = path.with_file_name(format!(".spl-asdlc-update-{}", std::process::id()));
    std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let stage = Stage(dir);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&stage.0, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| e.to_string())?;
    }
    let archive_path = stage.0.join(name);
    std::fs::write(&archive_path, archive).map_err(|e| e.to_string())?;
    let exe_name = if cfg!(windows) {
        "spl-asdlc.exe"
    } else {
        "spl-asdlc"
    };
    // Extract exactly one regular output stream, never archive paths/links.
    // macOS and Windows ship bsdtar; Linux supplies tar.
    let output = Command::new("tar")
        .arg("-xOf")
        .arg(&archive_path)
        .arg(format!("{base}/{exe_name}"))
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() || output.stdout.is_empty() {
        return Err("cannot extract release binary".into());
    }
    let staged = stage.0.join(exe_name);
    std::fs::write(&staged, output.stdout).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }
    if installed(&staged)? != *next {
        return Err("downloaded binary does not match release version".into());
    }
    let backup = path.with_extension(format!("previous-{current}"));
    #[cfg(not(windows))]
    {
        std::fs::copy(path, &backup).map_err(|e| e.to_string())?;
        std::fs::rename(&staged, path).map_err(|e| e.to_string())?;
    }
    #[cfg(windows)]
    {
        // Windows cannot replace a mapped executable. Move it aside first,
        // retaining its versioned name while an old supervisor still runs it.
        std::fs::rename(path, &backup).map_err(|e| e.to_string())?;
        if let Err(error) = std::fs::rename(&staged, path) {
            std::fs::rename(&backup, path).map_err(|rollback| {
                format!("install: {error}; restore {}: {rollback}", backup.display())
            })?;
            return Err(error.to_string());
        }
    }
    Ok(())
}

/// The commands of one pass after the update, in order, each run by the
/// installed executable over every listed configuration: the bridge's tick,
/// then the GitHub → tracker sync. One that fails costs the next nothing.
fn passes(config: &RunnerConfig) -> Vec<Vec<std::ffi::OsString>> {
    ["tick", "sync"]
        .into_iter()
        .map(|verb| {
            let mut args = vec![verb.into()];
            if verb == "tick" {
                args.push("--sync-pins".into());
            }
            for file in &config.files {
                args.push("--file".into());
                args.push(file.into());
            }
            args
        })
        .collect()
}

/// Configurations whose webhook queue failed. Each is left to periodic
/// polling for an hour, then tried once more: a relay over its plan quota or
/// down is retried once an hour, never in a reconnection loop.
#[derive(Default)]
/// Each failed configuration maps to the moment its queue is tried again.
struct QueueFailures(std::collections::HashMap<PathBuf, std::time::Instant>);

impl QueueFailures {
    const RETRY: std::time::Duration = std::time::Duration::from_secs(3600);

    /// Whether `file` still waits out a failure; an expired one is forgotten.
    fn skips(&mut self, file: &Path) -> bool {
        match self.0.get(file) {
            Some(until) if std::time::Instant::now() < *until => true,
            Some(_) => {
                self.0.remove(file);
                false
            }
            None => false,
        }
    }

    /// Records a failure; true when it is new, so it is reported once.
    fn insert(&mut self, file: PathBuf) -> bool {
        let mut new = false;
        self.0.entry(file).or_insert_with(|| {
            new = true;
            std::time::Instant::now() + Self::RETRY
        });
        new
    }

    #[cfg(test)]
    fn contains(&self, file: &Path) -> bool {
        self.0.contains_key(file)
    }
}

/// Waits until `deadline`, the start of the next periodic pass. Queue
/// workers and the local wake directory only produce coalesced wake flags.
/// GitHub work stays on the supervisor thread; event bodies and wake files
/// can never become command arguments.
fn wait_for_hints(
    config: &RunnerConfig,
    exe: &Path,
    failed: &mut QueueFailures,
    wake_dir: Option<&Path>,
    deadline: std::time::Instant,
) {
    let mut targets = Vec::new();
    let mut groups: std::collections::BTreeMap<String, Vec<PathBuf>> = Default::default();
    for file in &config.files {
        let queued = config.queue_url.is_some() && !failed.skips(file);
        match crate::config::Config::load(file) {
            Ok(mut project) => {
                let group = groups
                    .entry(project.product.repository.to_ascii_lowercase())
                    .or_default();
                let first = group.is_empty();
                group.push(file.clone());
                if queued && first {
                    config.apply_queue(&mut project.bridge);
                    targets.push((file.clone(), project));
                }
            }
            Err(_) if queued => {
                eprintln!(
                    "runner webhook queue: cannot load served configuration; periodic polling for an hour"
                );
                failed.insert(file.clone());
            }
            // Without a queue, the periodic pass reports the configuration.
            Err(_) => {}
        }
    }
    let mut wake = wake_dir.map(|dir| {
        LocalWake::new(
            dir,
            groups
                .iter()
                .filter_map(|(repo, files)| Some((repo.clone(), files.first()?.clone())))
                .collect(),
        )
    });
    wait_on(
        targets,
        deadline,
        failed,
        &|project, wait| {
            crate::relay::pull(
                &project.bridge,
                &project.product.repository,
                wait,
                &crate::host::process_env,
            )
        },
        &mut || wake.as_mut().map(LocalWake::due).unwrap_or_default(),
        &mut |file| {
            let one = RunnerConfig {
                major: config.major,
                files: groups
                    .values()
                    .find(|files| files.first() == Some(&file))
                    .cloned()
                    .unwrap_or_else(|| vec![file]),
                interval_seconds: config.interval_seconds,
                queue_url: None,
                queue_token: None,
            };
            if let Err(e) = run_passes(exe, &one) {
                eprintln!("runner pass: {e}");
            }
        },
    );
}

/// The local wake directory of the runner (`wake/` beside its runner file):
/// a process on the same host (the tracker's runner, after a write the
/// bridge acts on) creates the empty file `wake/<owner>__<repo>` (lowercase)
/// to wake that repository's pass before the periodic deadline. The runner
/// creates the directory, so its presence says the runner reads it; it
/// removes a file as it takes the wake, and wakes a repository at most once
/// per [`LocalWake::MIN_GAP`] (a file that comes sooner waits for it). A
/// file's content is never read; a name no served repository has is left
/// alone.
///
/// The directory is created with the process's own umask, so by default
/// only this account can write into it; it is never widened here. A writer
/// on another account (the tracker's own runner, on a multi-account host)
/// needs the directory opened to it ahead of time through a shared group,
/// not through a wider mode: see `docs/setup/bridge.md`, "Local wake".
struct LocalWake {
    dir: PathBuf,
    repos: Vec<(String, PathBuf)>,
    last: std::collections::HashMap<String, std::time::Instant>,
}

impl LocalWake {
    const MIN_GAP: std::time::Duration = std::time::Duration::from_secs(30);

    /// `repos`: each served repository (lowercase `owner/name`) and the first
    /// runner file that serves it.
    fn new(dir: &Path, repos: Vec<(String, PathBuf)>) -> LocalWake {
        if let Err(e) = std::fs::create_dir_all(dir) {
            eprintln!("runner wake directory {}: {e}", dir.display());
        }
        LocalWake {
            dir: dir.to_path_buf(),
            repos,
            last: Default::default(),
        }
    }

    /// The file that wakes `repository` (`owner/name`).
    fn file_name(repository: &str) -> String {
        repository.to_ascii_lowercase().replace('/', "__")
    }

    /// The runner files to wake now: each repository whose wake file is
    /// there and whose last local wake is older than the gap. Their files
    /// are removed first, so a write after this read wakes again.
    fn due(&mut self) -> Vec<PathBuf> {
        let now = std::time::Instant::now();
        let mut due = Vec::new();
        for (repo, file) in &self.repos {
            let path = self.dir.join(Self::file_name(repo));
            if !path.exists() {
                continue;
            }
            if self
                .last
                .get(repo)
                .is_some_and(|at| now.duration_since(*at) < Self::MIN_GAP)
            {
                continue;
            }
            match std::fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => {
                    eprintln!("runner wake {}: {e}", path.display());
                    continue;
                }
            }
            self.last.insert(repo.clone(), now);
            due.push(file.clone());
        }
        due
    }
}

/// How often the wait looks at the local wake directory.
const LOCAL_POLL: std::time::Duration = std::time::Duration::from_secs(1);

#[cfg(test)]
fn wait_on_targets(
    targets: Vec<(PathBuf, crate::config::Config)>,
    deadline: std::time::Instant,
    failed: &mut QueueFailures,
    pull: &(impl Fn(&crate::config::Config, std::time::Duration) -> Result<bool, String> + Sync),
    run: &mut impl FnMut(PathBuf),
) {
    wait_on(targets, deadline, failed, pull, &mut Vec::new, run)
}

fn wait_on(
    targets: Vec<(PathBuf, crate::config::Config)>,
    deadline: std::time::Instant,
    failed: &mut QueueFailures,
    pull: &(impl Fn(&crate::config::Config, std::time::Duration) -> Result<bool, String> + Sync),
    local: &mut impl FnMut() -> Vec<PathBuf>,
    run: &mut impl FnMut(PathBuf),
) {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use std::time::{Duration, Instant};
    std::thread::scope(|scope| {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut pending = Vec::new();
        let mut workers = Vec::new();
        for (file, project) in targets {
            if failed.skips(&file) {
                continue;
            }
            let flag = Arc::new(AtomicBool::new(false));
            pending.push((file.clone(), flag.clone()));
            let tx = tx.clone();
            workers.push(scope.spawn(move || {
                while Instant::now() < deadline {
                    // One connection waits out the whole period: a hibernated
                    // relay bills nothing while it is held open.
                    let wait = deadline.saturating_duration_since(Instant::now());
                    match pull(&project, wait) {
                        Ok(true) => {
                            if !flag.swap(true, Ordering::SeqCst) {
                                let _ = tx.send((file.clone(), None));
                            }
                        }
                        Ok(false) => {}
                        Err(e) => {
                            let _ = tx.send((file.clone(), Some(e)));
                            break;
                        }
                    }
                    std::thread::sleep(
                        Duration::from_millis(100)
                            .min(deadline.saturating_duration_since(Instant::now())),
                    );
                }
            }));
        }
        drop(tx);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let step = left.min(LOCAL_POLL);
            match rx.recv_timeout(step) {
                Ok((file, Some(e))) => {
                    if failed.insert(file) {
                        eprintln!("runner webhook queue: {e}; periodic polling for an hour");
                    }
                }
                Ok((file, None)) => {
                    if let Some((_, flag)) = pending.iter().find(|(p, _)| *p == file) {
                        flag.store(false, Ordering::SeqCst);
                    }
                    run(file);
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                // No queue worker left: the local wake directory alone.
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => std::thread::sleep(step),
            }
            for file in local() {
                run(file);
            }
        }
        for worker in workers {
            let _ = worker.join();
        }
        // A pass may have crossed the deadline while a poll failed. Preserve
        // that failure too, so the next idle period cannot repeat its report.
        for (file, error) in rx.try_iter() {
            if let Some(e) = error {
                if failed.insert(file) {
                    eprintln!("runner webhook queue: {e}; periodic polling for an hour");
                }
            }
        }
    });
}

fn run_passes(exe: &Path, config: &RunnerConfig) -> Result<(), String> {
    for args in passes(config) {
        match Command::new(exe).args(&args).status() {
            Ok(status) if status.success() => {}
            Ok(status) => eprintln!("{} exited with {status}", args[0].to_string_lossy()),
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}

#[cfg(test)]
fn sleep_until(deadline: std::time::Instant) {
    std::thread::sleep(deadline.saturating_duration_since(std::time::Instant::now()));
}

/// One period of the runner: the pass, then the wait for the next one. The
/// period counts from the pass's start, so the next pass starts at
/// `start + interval`, or at once when the pass took longer; passes never
/// overlap, since the next one only starts once `wait` returns.
fn period(
    interval: std::time::Duration,
    pass: impl FnOnce() -> Result<(), String>,
    wait: impl FnOnce(std::time::Instant),
) -> Result<(), String> {
    let deadline = std::time::Instant::now() + interval;
    pass()?;
    wait(deadline);
    Ok(())
}

/// Only a completed installation replaces the supervisor. Update failures keep
/// the current image serving; replacement failures stop before any stale pass.
fn update_supervisor(
    exe: &Path,
    major: u64,
    install: impl FnOnce(&Path, u64) -> Result<Option<Version>, String>,
    replace: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    match install(exe, major) {
        Ok(Some(_)) => replace(),
        Ok(None) => Ok(()),
        Err(error) => {
            eprintln!("update failed; keeping installed binary: {error}");
            Ok(())
        }
    }
}

fn replace_supervisor(
    exe: &Path,
    args: impl IntoIterator<Item = std::ffi::OsString>,
) -> Result<(), String> {
    let mut command = Command::new(exe);
    command.args(args);
    replace_command(command)
}

fn replace_command(mut command: Command) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(format!("replace supervisor: {}", command.exec()))
    }
    #[cfg(not(unix))]
    {
        // The installer moved the mapped old image to its versioned backup.
        // Keep the service parent alive until its replacement exits.
        let status = command
            .status()
            .map_err(|e| format!("replace supervisor: {e}"))?;
        std::process::exit(status.code().unwrap_or(1));
    }
}

/// Supervise short-lived ticks and syncs, checking updates before each
/// pass. The supervisor itself remains tiny; all bridge work runs in the
/// installed image.
pub fn runner(file: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut failed = QueueFailures::default();
    // `wake/` beside the runner file (`LocalWake`).
    let wake_dir = file.parent().unwrap_or_else(|| Path::new("")).join("wake");
    loop {
        let config = RunnerConfig::read(file)?;
        period(
            std::time::Duration::from_secs(config.interval_seconds),
            || {
                update_supervisor(&exe, config.major, update, || {
                    replace_supervisor(&exe, std::env::args_os().skip(1))
                })?;
                run_passes(&exe, &config)
            },
            |deadline| wait_for_hints(&config, &exe, &mut failed, Some(&wake_dir), deadline),
        )?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sigstore::testing::{Forgery, TestSigstore};
    use base64::Engine;
    use std::time::{Duration, Instant};

    #[test]
    fn unchanged_or_failed_updates_never_relaunch() {
        for result in [Ok(None), Err("offline".into())] {
            update_supervisor(
                Path::new("unused"),
                1,
                |_, _| result,
                || panic!("must not relaunch without an installation"),
            )
            .unwrap();
        }
        assert!(
            update_supervisor(
                Path::new("unused"),
                1,
                |_, _| Ok(Some(Version::new(1, 1, 0))),
                || Err("cannot launch".into()),
            )
            .is_err()
        );
    }

    #[test]
    fn installed_update_enters_the_replacement_supervisor() {
        // Next to the test binary, in the build's own output directory: the
        // shared temporary directory would let another local account
        // pre-create this predictable name and fail the test (ASDLC-RT6Q).
        let current = std::env::current_exe().unwrap();
        let dir = current
            .parent()
            .unwrap()
            .join(format!("spl-supervisor-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let cleanup = Stage(dir);
        let exe = cleanup.0.join(if cfg!(windows) {
            "runner.exe"
        } else {
            "runner"
        });
        std::fs::copy(&current, &exe).unwrap();
        let mut child = Command::new(&exe);
        child
            .args([
                "--exact",
                "update::tests::replacement_supervisor_child",
                "--nocapture",
            ])
            .env("SPL_TEST_SUPERVISOR", "old");
        // Parallel tests may fork while copy() has the output open: their
        // pre-exec child briefly retains that fd on Linux (ETXTBSY).
        let mut attempts = 0;
        let output = loop {
            match child.output() {
                Err(error) if cfg!(unix) && error.raw_os_error() == Some(26) && attempts < 100 => {
                    attempts += 1;
                    std::thread::sleep(Duration::from_millis(10));
                }
                result => break result.unwrap(),
            }
        };
        assert!(output.status.success(), "{output:?}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(stdout.contains("replacement passes and wait"), "{stdout}");
        assert!(!stdout.contains("stale supervisor continued"), "{stdout}");
    }

    #[test]
    fn replacement_supervisor_child() {
        let Ok(stage) = std::env::var("SPL_TEST_SUPERVISOR") else {
            return;
        };
        if stage == "new" {
            let config: RunnerConfig =
                toml::from_str("major = 1\nfiles = ['config.toml']").unwrap();
            period(
                Duration::ZERO,
                || {
                    assert!(
                        passes(&config)
                            .iter()
                            .any(|args| args.contains(&"--sync-pins".into()))
                    );
                    Ok(())
                },
                |_| println!("replacement passes and wait"),
            )
            .unwrap();
            return;
        }
        let exe = std::env::current_exe().unwrap();
        update_supervisor(
            &exe,
            1,
            |path, _| {
                // Exercise the mapped-image rename used by the Windows installer.
                let backup = path.with_extension("previous-1.0.0");
                std::fs::rename(path, &backup).unwrap();
                std::fs::copy(&backup, path).unwrap();
                Ok(Some(Version::new(1, 1, 0)))
            },
            || {
                // This child is single-threaded except for the test harness;
                // pass the replacement stage through its command environment.
                let mut command = Command::new(&exe);
                command.args(std::env::args_os().skip(1));
                command.env("SPL_TEST_SUPERVISOR", "new");
                replace_command(command)
            },
        )
        .unwrap();
        panic!("stale supervisor continued");
    }

    #[test]
    fn a_short_pass_leaves_the_next_one_at_its_start_plus_the_interval() {
        // No wall-clock upper bound (ASDLC-JFY3): the deadline handed to the
        // wait is compared with the instants the pass itself saw.
        let interval = Duration::from_millis(300);
        let mut pass_started = None;
        let mut pass_ended = None;
        let mut next = None;
        period(
            interval,
            || {
                pass_started = Some(Instant::now());
                std::thread::sleep(Duration::from_millis(100));
                pass_ended = Some(Instant::now());
                Ok(())
            },
            |deadline| {
                next = Some(deadline);
                sleep_until(deadline);
            },
        )
        .unwrap();
        let (deadline, started, ended) =
            (next.unwrap(), pass_started.unwrap(), pass_ended.unwrap());
        // Counted from the pass's start, not its end.
        assert!(deadline <= started + interval, "counted from the start");
        assert!(deadline < ended + interval, "not from the end");
        assert!(
            Instant::now() >= deadline,
            "the wait lasts until the deadline"
        );
    }

    #[test]
    fn a_pass_longer_than_the_interval_is_followed_at_once() {
        let interval = Duration::from_millis(100);
        let mut waited = None;
        period(
            interval,
            || {
                std::thread::sleep(Duration::from_millis(250));
                Ok(())
            },
            |deadline| {
                assert!(deadline <= Instant::now(), "the deadline already passed");
                let before = Instant::now();
                sleep_until(deadline);
                waited = Some(before.elapsed());
            },
        )
        .unwrap();
        // Not another interval: a bound as long as the interval itself, which
        // a loaded machine does not miss on a zero-length sleep (ASDLC-JFY3).
        assert!(waited.unwrap() < interval, "{:?}", waited.unwrap());
    }

    #[test]
    fn a_failed_pass_skips_the_wait() {
        let error = period(
            Duration::from_secs(60),
            || Err("spawn".into()),
            |_| panic!("no wait after a failed pass"),
        );
        assert_eq!(error, Err("spawn".into()));
    }

    #[test]
    fn a_queue_event_wakes_the_runner_before_the_pass_deadline() {
        // Ordered against the deadline the wait received, never against a
        // wall-clock bound a loaded runner can miss (ASDLC-JFY3).
        let interval = Duration::from_millis(400);
        let mut wakes = Vec::new();
        let mut periodic = None;
        let mut returned = None;
        let pulled = std::sync::atomic::AtomicBool::new(false);
        period(
            interval,
            || {
                std::thread::sleep(Duration::from_millis(50));
                Ok(())
            },
            |deadline| {
                periodic = Some(deadline);
                wait_on_targets(
                    vec![("a.toml".into(), crate::config::spec_example::config())],
                    deadline,
                    &mut Default::default(),
                    &|_, _| Ok(!pulled.swap(true, std::sync::atomic::Ordering::SeqCst)),
                    &mut |file| wakes.push((file, Instant::now())),
                );
                returned = Some(Instant::now());
            },
        )
        .unwrap();
        let (deadline, returned) = (periodic.unwrap(), returned.unwrap());
        assert_eq!(wakes.len(), 1);
        assert!(
            wakes[0].1 < deadline,
            "the queue event woke the runner before the deadline"
        );
        // The wake does not end the periodic wait: it still lasts until the deadline.
        assert!(
            returned >= deadline,
            "the wake did not cut the periodic wait short"
        );
    }

    /// A scratch directory under the system's temporary directory.
    fn wake_scratch(name: &str) -> PathBuf {
        // Only characters every platform accepts in a file name.
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("spl-asdlc-wake-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_local_wake_file_wakes_its_repository_once_and_is_taken() {
        let dir = wake_scratch("once");
        let mut wake = LocalWake::new(
            &dir,
            vec![
                ("acme/app".into(), "a.toml".into()),
                ("acme/other".into(), "b.toml".into()),
            ],
        );
        assert!(dir.is_dir(), "the runner creates its wake directory");
        assert!(wake.due().is_empty(), "no file, no wake");
        // A name no served repository has is left alone.
        std::fs::write(dir.join("someone__else"), "").unwrap();
        std::fs::write(dir.join(LocalWake::file_name("Acme/App")), "ignored").unwrap();
        assert_eq!(wake.due(), vec![PathBuf::from("a.toml")]);
        assert!(!dir.join("acme__app").exists(), "the wake is taken");
        assert!(dir.join("someone__else").exists());
        // Within the gap, a new file waits; it is not lost.
        std::fs::write(dir.join("acme__app"), "").unwrap();
        assert!(wake.due().is_empty());
        assert!(dir.join("acme__app").exists());
        // The gap past, it wakes.
        wake.last.insert(
            "acme/app".into(),
            Instant::now() - LocalWake::MIN_GAP - Duration::from_secs(1),
        );
        assert_eq!(wake.due(), vec![PathBuf::from("a.toml")]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_local_wake_runs_its_pass_before_the_deadline_without_a_queue() {
        let started = Instant::now();
        let duration = Duration::from_millis(1500);
        let mut given = false;
        let mut wakes = Vec::new();
        wait_on(
            Vec::new(),
            started + duration,
            &mut Default::default(),
            &|_, _| panic!("no queue to pull"),
            &mut || {
                if given {
                    Vec::new()
                } else {
                    given = true;
                    vec![PathBuf::from("a.toml")]
                }
            },
            &mut |file| wakes.push((file, started.elapsed())),
        );
        assert_eq!(wakes.len(), 1, "{wakes:?}");
        assert!(wakes[0].1 < duration, "{wakes:?}");
        assert!(
            started.elapsed() >= duration,
            "a wake does not cut the periodic wait short"
        );
    }

    #[test]
    fn relay_wakes_only_its_repository_before_the_periodic_deadline() {
        let project = crate::config::spec_example::config();
        let repository = project.product.repository.clone();
        let other = {
            let mut p = project.clone();
            p.product.repository = "other/repo".into();
            p
        };
        let started = Instant::now();
        let duration = Duration::from_millis(350);
        let mut wakes = Vec::new();
        wait_on_targets(
            vec![("a.toml".into(), project), ("b.toml".into(), other)],
            started + duration,
            &mut Default::default(),
            &|p, _| Ok(p.product.repository == repository),
            &mut |file| wakes.push((file, started.elapsed())),
        );
        assert!(!wakes.is_empty());
        assert!(wakes.iter().all(|(file, _)| file == Path::new("a.toml")));
        assert!(wakes[0].1 < duration);
        assert!(
            started.elapsed() >= duration,
            "wakes do not advance the periodic deadline"
        );
    }

    #[test]
    fn empty_and_dead_queues_preserve_the_periodic_wait() {
        for dead in [false, true] {
            let started = Instant::now();
            let duration = Duration::from_millis(50);
            let mut failed = QueueFailures::default();
            let calls = std::sync::atomic::AtomicUsize::new(0);
            let pull = |_: &crate::config::Config, _| {
                calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if dead {
                    Err("queue unavailable".into())
                } else {
                    Ok(false)
                }
            };
            for _ in 0..2 {
                wait_on_targets(
                    vec![("a.toml".into(), crate::config::spec_example::config())],
                    Instant::now() + duration,
                    &mut failed,
                    &pull,
                    &mut |_| panic!("no wake"),
                );
            }
            assert!(started.elapsed() >= duration * 2);
            assert_eq!(failed.contains(Path::new("a.toml")), dead);
            if dead {
                assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
                // An hour later the queue is tried once more.
                failed.0.insert("a.toml".into(), Instant::now());
                wait_on_targets(
                    vec![("a.toml".into(), crate::config::spec_example::config())],
                    Instant::now() + duration,
                    &mut failed,
                    &pull,
                    &mut |_| panic!("no wake"),
                );
                assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
                assert!(failed.contains(Path::new("a.toml")));
            }
        }
    }

    #[test]
    fn hints_coalesce_while_a_repository_pass_is_busy() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        let calls = AtomicUsize::new(0);
        let busy = AtomicBool::new(false);
        let mut runs = 0;
        wait_on_targets(
            vec![("a.toml".into(), crate::config::spec_example::config())],
            Instant::now() + Duration::from_secs(1),
            &mut Default::default(),
            &|_, _| {
                let call = calls.fetch_add(1, Ordering::SeqCst);
                if call == 1 || call == 2 {
                    while !busy.load(Ordering::SeqCst) {
                        std::thread::yield_now();
                    }
                }
                Ok(call < 3)
            },
            &mut |_| {
                runs += 1;
                busy.store(true, Ordering::SeqCst);
                while calls.load(Ordering::SeqCst) < 3 {
                    std::thread::yield_now();
                }
            },
        );
        assert_eq!(runs, 2);
        assert!(calls.load(Ordering::SeqCst) > runs);
    }

    #[test]
    fn runner_doctor_reports_disabled_without_queue_and_rejects_missing_credentials() {
        let mut c: RunnerConfig = toml::from_str("major = 1\nfiles = ['missing.toml']").unwrap();
        assert_eq!(
            c.queue_checks()[0].detail,
            "disabled; periodic polling only"
        );
        c.queue_url = Some("https://relay.example.org".into());
        c.queue_token = Some("literal-secret-is-not-a-reference".into());
        let mut p = crate::config::spec_example::config();
        c.apply_queue(&mut p.bridge);
        assert_eq!(
            crate::relay::pull(&p.bridge, &p.product.repository, Duration::ZERO, &|_| None)
                .unwrap_err(),
            "missing queue_token reference"
        );
    }

    /// An App's bot login.
    fn bot(slug: &str) -> String {
        format!("{slug}[bot]")
    }
    fn releases() -> Vec<Release> {
        let app = format!(r#""author":{{"login":"{}"}}"#, publisher());
        serde_json::from_str(
            &r#"[
            {"tag_name":"v2.0.0",APP}, {"tag_name":"v1.19.0",APP},
            {"tag_name":"v1.18.5",APP}, {"tag_name":"v1.20.0-rc.1",APP},
            {"tag_name":"v1.21.0","prerelease":true,APP},
            {"tag_name":"v1.22.0","draft":true,APP}, {"tag_name":"staging",APP},
            {"tag_name":"v1.24.0","author":{"login":"WORKFLOW"}},
            {"tag_name":"v1.25.0","author":{"login":"a-writer"}},
            {"tag_name":"v1.26.0"}
        ]"#
            .replace("APP", &app)
            .replace("WORKFLOW", &bot("github-actions")),
        )
        .unwrap()
    }
    #[test]
    fn only_a_release_the_app_published_is_a_candidate() {
        // ASDLC-9FEC: v1.24.0 to v1.26.0 were published by a workflow's
        // token, a person and nobody known: passed over, never installed,
        // and they do not hold back the App's v1.19.0.
        assert_eq!(
            candidate(&releases(), &Version::new(1, 18, 0), 1),
            Some(Version::new(1, 19, 0))
        );
        assert_eq!(
            candidate(&releases()[7..], &Version::new(1, 18, 0), 1),
            None
        );
        let upper: Vec<Release> = serde_json::from_str(&format!(
            r#"[{{"tag_name":"v1.19.0","author":{{"login":"{}"}}}}]"#,
            publisher().to_uppercase()
        ))
        .unwrap();
        assert_eq!(
            candidate(&upper, &Version::new(1, 18, 0), 1),
            Some(Version::new(1, 19, 0)),
            "GitHub logins are case-insensitive"
        );
    }
    #[test]
    fn updates_patches_and_minors_without_crossing_the_requested_major() {
        assert_eq!(
            candidate(&releases(), &Version::new(1, 18, 0), 1),
            Some(Version::new(1, 19, 0))
        );
        assert_eq!(
            candidate(&releases()[2..3], &Version::new(1, 18, 0), 1),
            Some(Version::new(1, 18, 5))
        );
        assert_eq!(
            candidate(&releases(), &Version::new(1, 18, 0), 2),
            Some(Version::new(2, 0, 0))
        );
    }
    #[test]
    fn never_downgrades_even_when_config_requests_an_older_major() {
        assert_eq!(candidate(&releases(), &Version::new(2, 0, 0), 1), None);
        assert_eq!(candidate(&releases(), &Version::new(1, 19, 0), 1), None);
        assert_eq!(candidate(&releases(), &Version::new(1, 23, 0), 1), None);
    }
    #[test]
    fn checksum_must_name_the_exact_archive_once() {
        let hash = format!("{:x}", Sha256::digest(b"archive"));
        assert!(
            verify(
                b"archive",
                format!("{hash}  a.tar.gz\n").as_bytes(),
                "a.tar.gz"
            )
            .is_ok()
        );
        assert!(
            verify(
                b"changed",
                format!("{hash}  a.tar.gz\n").as_bytes(),
                "a.tar.gz"
            )
            .is_err()
        );
        assert!(
            verify(
                b"archive",
                format!("{hash}  other.tar.gz\n").as_bytes(),
                "a.tar.gz"
            )
            .is_err()
        );
        assert!(
            verify(
                b"archive",
                format!("{hash}  a.tar.gz\n{hash}  a.tar.gz\n").as_bytes(),
                "a.tar.gz"
            )
            .is_err()
        );
    }
    /// A Snappy block of literals only, as a test's `bundle_url` serves it.
    fn snappy(data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut n = data.len();
        loop {
            let b = (n & 0x7f) as u8;
            n >>= 7;
            if n == 0 {
                out.push(b);
                break;
            }
            out.push(b | 0x80);
        }
        for chunk in data.chunks(65536) {
            // Tag 61: the literal's length minus one in two bytes.
            out.push(61 << 2);
            out.extend_from_slice(&((chunk.len() - 1) as u16).to_le_bytes());
            out.extend_from_slice(chunk);
        }
        out
    }
    #[test]
    fn a_snappy_block_is_decompressed_and_a_broken_one_refused() {
        // "abc", then a copy of 6 bytes 3 back (tag 1), then a copy of 2
        // bytes 9 back (tag 2): "abcabcabcab".
        let block = [11, 8, b'a', b'b', b'c', 0x09, 3, 0x06, 9, 0];
        assert_eq!(unsnappy(&block).unwrap(), b"abcabcabcab");
        let long = vec![7u8; 70_000];
        assert_eq!(unsnappy(&snappy(&long)).unwrap(), long);
        // A copy before the start, a short or overlong block, a huge length.
        for broken in [
            &[3, 0x09, 3][..],
            &[4, 8, b'a', b'b'][..],
            &[1, 0, b'a', b'b'][..],
            &[0xff, 0xff, 0xff, 0xff, 0x0f][..],
        ] {
            assert!(unsnappy(broken).is_err(), "{broken:?}");
        }
    }

    /// The release the update tests publish: v1.1.0 of this host's target.
    struct Published {
        name: String,
        archive: Vec<u8>,
        sums: Vec<u8>,
    }
    /// The source commit of the update tests' release, on the default branch.
    const ON_MAIN: &str = "1111111111111111111111111111111111111111";
    /// A build provenance bundle of `subject` (name, sha256), built by
    /// `builder` on `runner` from the source commit `commit` of the tag
    /// v1.1.0.
    fn bundle(subject: (&str, &str), builder: &str, runner: &str) -> Value {
        bundle_of(subject, builder, runner, ON_MAIN)
    }
    fn bundle_of(subject: (&str, &str), builder: &str, runner: &str, commit: &str) -> Value {
        signed(
            &statement(subject, builder, runner, commit),
            &identity(builder, runner, commit),
            &Forgery::default(),
        )
    }
    /// The test Sigstore every update test signs with, and the trust that
    /// verifies it.
    fn test_sigstore() -> &'static TestSigstore {
        static SIGSTORE: std::sync::OnceLock<TestSigstore> = std::sync::OnceLock::new();
        SIGSTORE.get_or_init(TestSigstore::new)
    }
    /// The identity Fulcio gives the run of `builder` on `runner` at the tag
    /// v1.1.0, from `commit`.
    fn identity(builder: &str, runner: &str, commit: &str) -> sigstore::Identity {
        sigstore::Identity {
            san: builder.to_string(),
            issuer: Some(GITHUB_ACTIONS_ISSUER.to_string()),
            runner_environment: Some(runner.to_string()),
            source_repository: Some(REPOSITORY.to_string()),
            source_digest: Some(commit.to_string()),
            source_ref: Some("refs/tags/v1.1.0".to_string()),
        }
    }
    /// `statement` in a bundle signed by a certificate of `identity`, as
    /// `forgery` departs from an honest Sigstore.
    fn signed(statement: &Value, identity: &sigstore::Identity, forgery: &Forgery) -> Value {
        test_sigstore().bundle(statement.to_string().as_bytes(), identity, forgery)
    }
    /// A build provenance statement of `subject`, as [`bundle_of`] signs it.
    fn statement(subject: (&str, &str), builder: &str, runner: &str, commit: &str) -> Value {
        let repository = REPOSITORY;
        serde_json::json!({
            "_type": "https://in-toto.io/Statement/v1",
            "subject": [
                {"name": "other.tar.gz", "digest": {"sha256": "00"}},
                {"name": subject.0, "digest": {"sha256": subject.1}}
            ],
            "predicateType": PROVENANCE,
            "predicate": {
                "buildDefinition": {
                    "buildType": GITHUB_WORKFLOW_BUILD,
                    "externalParameters": {"workflow": {
                        "ref": "refs/tags/v1.1.0",
                        "repository": repository,
                        "path": ".github/workflows/release-publish.yml"
                    }},
                    "internalParameters": {"github": {
                        "event_name": "release",
                        "runner_environment": runner
                    }},
                    "resolvedDependencies": [{
                        "uri": format!("git+{repository}@refs/tags/v1.1.0"),
                        "digest": {"gitCommit": commit}
                    }]
                },
                "runDetails": {"builder": {"id": builder}}
            }
        })
    }

    /// The App's release v1.1.0 of this host's target, staged in a fresh
    /// directory beside the installed v1.0.0 it would replace.
    #[cfg(unix)]
    struct Fixture {
        stage: Stage,
        path: PathBuf,
        release: Published,
        digest: String,
        builder: String,
    }
    #[cfg(unix)]
    const OLD: &[u8] = b"#!/bin/sh\necho spl-asdlc 1.0.0\n";
    #[cfg(unix)]
    fn fixture(label: &str) -> Fixture {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("spl-update-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let stage = Stage(dir);
        let path = stage.0.join("spl-asdlc");
        let base = format!("spl-asdlc-v1.1.0-{}", target().unwrap());
        let name = format!("{base}.tar.gz");
        std::fs::create_dir(stage.0.join(&base)).unwrap();
        let binary = stage.0.join(&base).join("spl-asdlc");
        std::fs::write(&binary, "#!/bin/sh\necho spl-asdlc 1.1.0\n").unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
        let tar = Command::new("tar")
            .arg("-czf")
            .arg("-")
            .arg("-C")
            .arg(&stage.0)
            .arg(&base)
            .output()
            .unwrap();
        assert!(tar.status.success());
        let digest = format!("{:x}", Sha256::digest(&tar.stdout));
        let release = Published {
            sums: format!("{digest}  {name}\n").into_bytes(),
            name,
            archive: tar.stdout,
        };
        let builder = format!(
            "https://github.com/{}/.github/workflows/binaries.yml@refs/tags/v1.1.0",
            slug().unwrap()
        );
        Fixture {
            stage,
            path,
            release,
            digest,
            builder,
        }
    }
    /// What GitHub lists for an archive's digest.
    #[cfg(unix)]
    fn listing(bundles: &[Value]) -> Vec<u8> {
        let all: Vec<Value> = bundles
            .iter()
            .map(|b| serde_json::json!({"bundle": b, "repository_id": 1}))
            .collect();
        serde_json::json!({ "attestations": all })
            .to_string()
            .into_bytes()
    }
    /// One update of `fx`'s installed v1.0.0: `author` published v1.1.0,
    /// GitHub lists `attestations` for its archive's digest (`None`: a 404),
    /// and `heads` are the repository's branches with the commits each holds
    /// (the default branch `main` first). Returns the result and whether the
    /// installed binary was replaced.
    #[cfg(unix)]
    fn try_update(
        fx: &Fixture,
        author: &str,
        attestations: Option<Vec<u8>>,
        heads: &[(&str, &[&str])],
    ) -> (Result<Option<Version>, String>, bool) {
        use std::os::unix::fs::PermissionsExt;
        let slug = slug().unwrap();
        let (path, release, digest) = (&fx.path, &fx.release, &fx.digest);
        std::fs::write(path, OLD).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let releases = format!(
            r#"[{{"tag_name":"v1.1.0","author":{{"login":"{author}"}}}},
                {{"tag_name":"v1.0.0","author":{{"login":"{}"}}}}]"#,
            publisher()
        );
        let good = bundle((&release.name, digest), &fx.builder, "github-hosted");
        let api = format!("https://api.github.com/repos/{slug}");
        let fetch = |url: &str| -> Result<Vec<u8>, String> {
            let assets = format!("{REPOSITORY}/releases/download/v1.1.0/");
            if url.starts_with(&format!("{api}/releases?")) {
                Ok(releases.clone().into_bytes())
            } else if url == format!("{assets}{}", release.name) {
                Ok(release.archive.clone())
            } else if url == format!("{assets}SHA256SUMS") {
                Ok(release.sums.clone())
            } else if url.starts_with(&format!("{api}/attestations/sha256:{digest}?")) {
                attestations
                    .clone()
                    .ok_or_else(|| "http status: 404".to_string())
            } else if url == "https://blob.example/bundle.json.sn" {
                Ok(snappy(good.to_string().as_bytes()))
            } else if url == api {
                Ok(serde_json::json!({"default_branch": heads[0].0})
                    .to_string()
                    .into_bytes())
            } else if url == format!("{api}/git/matching-refs/heads/release/") {
                let refs: Vec<Value> = heads
                    .iter()
                    .filter(|(b, _)| b.starts_with("release/"))
                    .map(|(b, _)| serde_json::json!({"ref": format!("refs/heads/{b}")}))
                    .collect();
                Ok(Value::from(refs).to_string().into_bytes())
            } else if let Some(range) = url.strip_prefix(&format!("{api}/compare/")) {
                let (commit, branch) = range.split_once("...").ok_or("bad compare")?;
                let (_, held) = heads
                    .iter()
                    .find(|(b, _)| *b == branch)
                    .ok_or_else(|| format!("http status: 404 for {branch}"))?;
                let status = if held.contains(&commit) {
                    "ahead"
                } else {
                    "diverged"
                };
                Ok(serde_json::json!({ "status": status })
                    .to_string()
                    .into_bytes())
            } else {
                Err(format!("unexpected {url}"))
            }
        };
        let result = update_from(&fetch, &test_sigstore().trust(), path, 1);
        (result, std::fs::read(path).unwrap() != OLD)
    }

    /// ASDLC-9FEC. update: a release whose author is not the configured
    /// App, or whose archive has no valid attestation, is not installed.
    #[test]
    #[cfg(unix)]
    fn update_a_release_whose_author_is_not_the_configured_app_or_whose_archive_has_no_valid_attestation_is_not_installed()
     {
        let fx = fixture("origin");
        let (release, digest, builder) = (&fx.release, &fx.digest, &fx.builder);
        let path = &fx.path;
        let slug = slug().unwrap();
        let good = bundle((&release.name, digest), builder, "github-hosted");
        let heads: &[(&str, &[&str])] = &[("main", &[ON_MAIN])];
        let run = |author: &str, attestations: Option<Vec<u8>>| {
            try_update(&fx, author, attestations, heads)
        };

        // Published by anyone but the App: not even a candidate.
        for author in [
            "a-writer".to_string(),
            bot("github-actions"),
            bot("other-app"),
            PUBLISHER_SLUG.to_string(),
        ] {
            let (result, replaced) = run(&author, Some(listing(std::slice::from_ref(&good))));
            assert_eq!(result, Ok(None), "{author}");
            assert!(!replaced, "{author}");
        }
        // Published by the App, but the archive has no valid attestation.
        let refused = [
            ("none", None),
            ("an empty list", Some(listing(&[]))),
            (
                "another workflow",
                Some(listing(&[bundle(
                    (&release.name, digest),
                    &format!(
                        "https://github.com/{slug}/.github/workflows/evil.yml@refs/tags/v1.1.0"
                    ),
                    "github-hosted",
                )])),
            ),
            (
                "the binaries workflow of a branch",
                Some(listing(&[bundle(
                    (&release.name, digest),
                    &format!(
                        "https://github.com/{slug}/.github/workflows/binaries.yml@refs/heads/x"
                    ),
                    "github-hosted",
                )])),
            ),
            (
                "another repository",
                Some(listing(&[bundle(
                    (&release.name, digest),
                    "https://github.com/someone/fork/.github/workflows/binaries.yml@refs/tags/v1.1.0",
                    "github-hosted",
                )])),
            ),
            (
                "another archive",
                Some(listing(&[bundle(
                    ("spl-asdlc-v1.0.0-other.tar.gz", digest),
                    builder,
                    "github-hosted",
                )])),
            ),
            (
                "a self-hosted runner",
                Some(listing(&[bundle(
                    (&release.name, digest),
                    builder,
                    "self-hosted",
                )])),
            ),
            (
                "another predicate",
                Some(listing(&[{
                    let mut b = good.clone();
                    b["dsseEnvelope"]["payloadType"] = "text/plain".into();
                    b
                }])),
            ),
        ];
        for (what, attestations) in refused {
            let (result, replaced) = run(&publisher(), attestations);
            let e = result.unwrap_err();
            assert!(
                e.contains("has no valid build provenance attestation"),
                "{what}: {e}"
            );
            assert!(!replaced, "{what}");
        }
        // The App's release with its attestation, inline or at
        // `bundle_url`, is installed; a wrong one beside it changes nothing.
        let at_url = serde_json::json!({ "attestations": [
            {"bundle": null, "bundle_url": "https://blob.example/bundle.json.sn"}
        ]})
        .to_string()
        .into_bytes();
        let wrong = bundle((&release.name, digest), builder, "self-hosted");
        for attestations in [listing(&[wrong, good.clone()]), at_url] {
            let (result, replaced) = run(&publisher(), Some(attestations));
            assert_eq!(result, Ok(Some(Version::new(1, 1, 0))));
            assert!(replaced);
            assert_eq!(installed(path).unwrap(), Version::new(1, 1, 0));
        }
    }

    /// ASDLC-N8W3: only the name the cut gives is a release branch.
    #[test]
    fn a_release_branch_is_one_the_cut_names() {
        assert!(is_release_branch("release/2026-01-01-00-00-utc"));
        for other in [
            "release/1.1",
            "release/crafted",
            "release/2026-01-01-00-00",
            "release/2026-01-01-00-00-utc-x",
            "release/x/2026-01-01-00-00-utc",
            "release/2026-0a-01-00-00-utc",
            "2026-01-01-00-00-utc",
        ] {
            assert!(!is_release_branch(other), "{other}");
        }
    }

    /// ASDLC-J8BB. update: an archive whose attestation names binaries.yml at
    /// the release tag but a source commit outside the default and release
    /// branches is not installed.
    #[test]
    #[cfg(unix)]
    fn update_an_archive_whose_attestation_names_binaries_yml_at_the_release_tag_but_a_source_commit_outside_the_default_and_release_branches_is_not_installed()
     {
        let fx = fixture("source");
        let (release, digest, builder) = (&fx.release, &fx.digest, &fx.builder);
        let pushed = "2222222222222222222222222222222222222222";
        let on_release = "3333333333333333333333333333333333333333";
        let of = |commit: &str| {
            Some(listing(&[bundle_of(
                (&release.name, digest),
                builder,
                "github-hosted",
                commit,
            )]))
        };
        let heads: &[(&str, &[&str])] = &[
            ("main", &[ON_MAIN]),
            ("release/2026-01-01-00-00-utc", &[on_release]),
            ("release/crafted", &[pushed]),
            ("feature/x", &[pushed]),
        ];
        // A tag on a commit no guarded branch holds, an unprotected
        // branch's and one under release/ the cut did not name included
        // (ASDLC-N8W3): the attestation is genuine, the release refused.
        let (result, replaced) = try_update(&fx, &publisher(), of(pushed), heads);
        let e = result.unwrap_err();
        assert!(
            e.contains("has no valid build provenance attestation"),
            "{e}"
        );
        assert!(
            e.contains(&format!("its source commit {pushed} is on neither main")),
            "{e}"
        );
        assert!(!replaced);
        // No source commit, a short one, or one of another ref: refused.
        let without = |deps: Value| {
            let mut s = statement((&release.name, digest), builder, "github-hosted", ON_MAIN);
            s["predicate"]["buildDefinition"]["resolvedDependencies"] = deps;
            signed(
                &s,
                &identity(builder, "github-hosted", ON_MAIN),
                &Forgery::default(),
            )
        };
        let no_source = without(serde_json::json!([]));
        let other_ref = without(serde_json::json!([{
            "uri": format!("git+{REPOSITORY}@refs/heads/feature/x"),
            "digest": {"gitCommit": ON_MAIN}
        }]));
        for attestations in [
            Some(listing(&[no_source])),
            Some(listing(&[other_ref])),
            of("1111"),
        ] {
            let (result, replaced) = try_update(&fx, &publisher(), attestations, heads);
            let e = result.unwrap_err();
            assert!(e.contains("names no single source commit"), "{e}");
            assert!(!replaced);
        }
        // From the default branch or a release branch: installed.
        for commit in [ON_MAIN, on_release] {
            let (result, replaced) = try_update(&fx, &publisher(), of(commit), heads);
            assert_eq!(result, Ok(Some(Version::new(1, 1, 0))), "{commit}");
            assert!(replaced, "{commit}");
        }
        drop(fx.stage);
    }

    /// ASDLC-BAJR. update: an attestation whose statement is the right
    /// provenance but whose Sigstore signature, certificate or log entry is
    /// not genuine, or whose certificate names another run, is refused, and
    /// nothing is installed.
    #[test]
    #[cfg(unix)]
    fn an_attestation_whose_payload_matches_but_whose_signature_is_invalid_is_refused() {
        let fx = fixture("signature");
        let (release, digest, builder) = (&fx.release, &fx.digest, &fx.builder);
        let slug = slug().unwrap();
        let heads: &[(&str, &[&str])] = &[("main", &[ON_MAIN])];
        let honest = statement((&release.name, digest), builder, "github-hosted", ON_MAIN);
        let id = identity(builder, "github-hosted", ON_MAIN);
        let forged = |f: Forgery| signed(&honest, &id, &f);
        let issued_to = |i: sigstore::Identity| signed(&honest, &i, &Forgery::default());
        let mut no_signature = forged(Forgery::default());
        no_signature["dsseEnvelope"]["signatures"][0]["sig"] = "".into();
        let mut swapped = forged(Forgery::default());
        swapped["dsseEnvelope"]["payload"] = base64::engine::general_purpose::STANDARD
            .encode(format!("{honest:#}"))
            .into();
        let refused = [
            (
                "signed by a key that is not the certificate's",
                forged(Forgery {
                    other_key: true,
                    ..Forgery::default()
                }),
                "DSSE signature is not",
            ),
            (
                "no signature",
                forged(Forgery {
                    unsigned: true,
                    ..Forgery::default()
                }),
                "exactly one signature",
            ),
            ("an empty signature", no_signature, "empty signature"),
            (
                "the statement re-encoded after signing",
                swapped,
                "another payload",
            ),
            (
                "a certificate of another CA",
                forged(Forgery {
                    foreign_ca: true,
                    ..Forgery::default()
                }),
                "not the pinned Fulcio's",
            ),
            (
                "an inclusion promise of another log",
                forged(Forgery {
                    foreign_log: true,
                    ..Forgery::default()
                }),
                "not the pinned log's",
            ),
            (
                "no inclusion promise",
                forged(Forgery {
                    no_promise: true,
                    ..Forgery::default()
                }),
                "no inclusion promise",
            ),
            (
                "a log entry of another payload",
                forged(Forgery {
                    other_logged_payload: true,
                    ..Forgery::default()
                }),
                "another payload",
            ),
            (
                "a certificate expired when logged",
                forged(Forgery {
                    expired: true,
                    ..Forgery::default()
                }),
                "not valid when the log integrated",
            ),
            (
                "a certificate of another workflow",
                issued_to(sigstore::Identity {
                    san: format!(
                        "https://github.com/{slug}/.github/workflows/evil.yml@refs/tags/v1.1.0"
                    ),
                    ..id.clone()
                }),
                "signed by",
            ),
            (
                "a certificate of another issuer",
                issued_to(sigstore::Identity {
                    issuer: Some("https://issuer.example".into()),
                    ..id.clone()
                }),
                "not issued to a GitHub Actions run",
            ),
            (
                "a certificate with no issuer",
                issued_to(sigstore::Identity {
                    issuer: None,
                    ..id.clone()
                }),
                "not issued to a GitHub Actions run",
            ),
            (
                "a certificate of another commit",
                issued_to(sigstore::Identity {
                    source_digest: Some("2".repeat(40)),
                    ..id.clone()
                }),
                "is not for refs/tags/v1.1.0",
            ),
            (
                "a certificate of another ref",
                issued_to(sigstore::Identity {
                    source_ref: Some("refs/heads/x".into()),
                    ..id.clone()
                }),
                "is not for refs/tags/v1.1.0",
            ),
            (
                "a certificate of another repository",
                issued_to(sigstore::Identity {
                    source_repository: Some("https://github.com/someone/fork".into()),
                    ..id.clone()
                }),
                "is not for refs/tags/v1.1.0",
            ),
            (
                "a certificate of a self-hosted runner",
                issued_to(sigstore::Identity {
                    runner_environment: Some("self-hosted".into()),
                    ..id.clone()
                }),
                "not of a GitHub-hosted runner",
            ),
        ];
        for (what, bundle, why) in refused {
            let (result, replaced) = try_update(&fx, &publisher(), Some(listing(&[bundle])), heads);
            let e = result.unwrap_err();
            assert!(
                e.contains("has no valid build provenance attestation") && e.contains(why),
                "{what}: {e}"
            );
            assert!(!replaced, "{what}");
        }
        // The same statement, honestly signed: installed.
        let (result, replaced) = try_update(
            &fx,
            &publisher(),
            Some(listing(&[forged(Forgery::default())])),
            heads,
        );
        assert_eq!(result, Ok(Some(Version::new(1, 1, 0))));
        assert!(replaced);
        drop(fx.stage);
    }

    /// The attestation GitHub stores for the Linux archive of the published
    /// release v2.6.0, as its API served it (base64, so that its log ids
    /// are not read as instance identifiers). A fork that publishes its own
    /// releases records one of its own.
    fn recorded_v2_6_0() -> Value {
        let text: String = include_str!("sigstore/v2.6.0-x86_64-unknown-linux-gnu.bundle.b64")
            .lines()
            .collect();
        let json = base64::engine::general_purpose::STANDARD
            .decode(text)
            .unwrap();
        serde_json::from_slice(&json).unwrap()
    }

    /// ASDLC-BAJR. The real attestation of a published release verifies
    /// against the pinned public-good trust; altered, or against another
    /// trust, it does not.
    #[test]
    fn the_recorded_attestation_of_v2_6_0_verifies_against_the_pinned_public_good_trust() {
        let bundle = recorded_v2_6_0();
        let name = "spl-asdlc-v2.6.0-x86_64-unknown-linux-gnu.tar.gz";
        let digest = "510fc2034a5bfb910d6a1c5e10a4fccdf4f509cf32b2374a42a394b25416a643";
        let source = "refs/tags/v2.6.0";
        let builder = format!("{REPOSITORY}/{BUILD_WORKFLOW}@{source}");
        let check = |b: &Value, trust: &Trust| {
            attests(b, trust, REPOSITORY, &builder, source, name, digest)
        };
        let public_good = Trust::public_good();
        assert_eq!(
            check(&bundle, &public_good),
            Ok("f9152f2c9a8fb1cbf0106837a01475987ca2833f".to_string())
        );
        // Another trust root.
        assert!(check(&bundle, &test_sigstore().trust()).is_err());
        // Its statement altered, re-encoded with no other change.
        let mut altered = bundle.clone();
        let payload = base64::engine::general_purpose::STANDARD
            .decode(bundle["dsseEnvelope"]["payload"].as_str().unwrap())
            .unwrap();
        let mut statement: Value = serde_json::from_slice(&payload).unwrap();
        statement["predicate"]["runDetails"]["builder"]["id"] = builder.clone().into();
        altered["dsseEnvelope"]["payload"] = base64::engine::general_purpose::STANDARD
            .encode(statement.to_string())
            .into();
        assert!(check(&altered, &public_good).is_err());
        // Its signature swapped for its log's inclusion promise.
        let mut resigned = bundle.clone();
        resigned["dsseEnvelope"]["signatures"][0]["sig"] = bundle["verificationMaterial"]
            ["tlogEntries"][0]["inclusionPromise"]["signedEntryTimestamp"]
            .clone();
        assert!(check(&resigned, &public_good).is_err());
        // Another release's archive.
        assert!(
            attests(
                &bundle,
                &public_good,
                REPOSITORY,
                &builder.replace("v2.6.0", "v2.6.1"),
                "refs/tags/v2.6.1",
                name,
                digest
            )
            .is_err()
        );
    }

    #[test]
    fn runner_config_requires_an_explicit_major() {
        assert!(toml::from_str::<RunnerConfig>("files = ['config.toml']").is_err());
        let c: RunnerConfig = toml::from_str("major = 2\nfiles = ['config.toml']").unwrap();
        assert_eq!(c.major, 2);
        assert_eq!(c.interval_seconds, 300);
    }

    /// ASDLC-9TXU: each pass runs the tick, then the GitHub sync, over every
    /// listed configuration.
    #[test]
    fn a_pass_runs_the_tick_then_the_sync_over_every_file() {
        let c: RunnerConfig =
            toml::from_str("major = 1\nfiles = ['a/config.toml', 'b/config.toml']").unwrap();
        let passes: Vec<Vec<String>> = passes(&c)
            .iter()
            .map(|a| a.iter().map(|s| s.to_string_lossy().into_owned()).collect())
            .collect();
        let files = ["--file", "a/config.toml", "--file", "b/config.toml"];
        let with = |verb: &str| {
            std::iter::once(verb)
                .chain(files)
                .map(str::to_string)
                .collect::<Vec<_>>()
        };
        let mut tick = with("tick");
        tick.insert(1, "--sync-pins".into());
        assert_eq!(passes, vec![tick, with("sync")]);
        // Both are commands of the program, with the files as `tick` takes them.
        for args in &passes {
            let argv = std::iter::once("spl-asdlc").chain(args.iter().map(String::as_str));
            crate::cli::parses(argv).unwrap();
        }
    }

    #[test]
    #[cfg(unix)]
    fn installation_checks_version_and_preserves_a_rollback_binary() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("spl-update-test-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let cleanup = Stage(dir);
        let path = cleanup.0.join("spl-asdlc");
        let old = b"#!/bin/sh\necho spl-asdlc 1.0.0\n";
        std::fs::write(&path, old).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let base = "spl-asdlc-v1.1.0-test";
        let input = cleanup.0.join(base);
        std::fs::create_dir(&input).unwrap();
        let binary = input.join("spl-asdlc");
        for (reported, succeeds) in [("9.0.0", false), ("1.1.0", true)] {
            std::fs::write(&binary, format!("#!/bin/sh\necho spl-asdlc {reported}\n")).unwrap();
            let archive = Command::new("tar")
                .arg("-czf")
                .arg("-")
                .arg("-C")
                .arg(&cleanup.0)
                .arg(base)
                .output()
                .unwrap();
            assert!(archive.status.success());
            let sums = format!("{:x}  a.tar.gz\n", Sha256::digest(&archive.stdout));
            let result = install(
                &path,
                &Version::new(1, 0, 0),
                &Version::new(1, 1, 0),
                base,
                "a.tar.gz",
                &archive.stdout,
                sums.as_bytes(),
            );
            assert_eq!(result.is_ok(), succeeds, "{result:?}");
            if !succeeds {
                assert_eq!(std::fs::read(&path).unwrap(), old);
            }
        }
        assert_eq!(installed(&path).unwrap(), Version::new(1, 1, 0));
        assert_eq!(
            std::fs::read(path.with_extension("previous-1.0.0")).unwrap(),
            old
        );
    }
}
