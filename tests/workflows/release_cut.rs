//! `release-cut` (REQ-CI-035..054): its steps run as shipped against a real
//! repository and a bare `origin`, with `gh` stubbed where GitHub answers.

use std::path::Path;

use regex::Regex;

use crate::harness::{
    Ran, Repo, Scratch, calls, path_with, run_body, run_owned, step, stub, workflow,
};

const CUT: &str = ".github/workflows/asdlc-release-cut.yml";

fn body(job: &str, id: &str) -> String {
    run_body(&step(&workflow(CUT), job, id))
}

/// The cut job's environment, as the job-level `env:` sets it, plus `extra`.
fn env(stubs: &Path, extra: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
    let mut e: Vec<(&'static str, String)> = vec![
        ("PATH", path_with(stubs)),
        ("ACTION", "candidate".into()),
        ("DRY_RUN", "false".into()),
        ("CANDIDATE_TAG", "acme-v{version}-rc.{rc}".into()),
        ("RELEASE_TAG", "acme-v{version}".into()),
        ("BRANCH_PREFIX", "release/".into()),
        ("DEFAULT_BRANCH", "main".into()),
        ("GH_REPO", "example-org/acme".into()),
    ];
    for (k, v) in extra {
        e.retain(|(key, _)| key != k);
        e.push((k, v.to_string()));
    }
    e
}

fn exec(job: &str, id: &str, repo: &Repo, stubs: &Path, extra: &[(&'static str, &str)]) -> Ran {
    run_owned(&body(job, id), &env(stubs, extra), &repo.dir.0)
}

fn refused(r: &Ran, words: &str) {
    assert_eq!(r.code, 1, "expected a refusal: {}", r.log);
    assert!(r.log.contains("::error"), "{}", r.log);
    assert!(r.log.contains(words), "expected {words:?} in: {}", r.log);
}

fn ok(r: &Ran) {
    assert_eq!(r.code, 0, "{}", r.log);
}

const BRANCH: &str = "release/2026-10-07-12-00-utc";

/// A repository whose origin holds `main` and, when `branch`, the release
/// branch `BRANCH` checked out locally.
fn cycle(branch: bool) -> (Repo, Scratch) {
    let (repo, origin) = Repo::with_origin();
    if branch {
        repo.git(&["checkout", "-q", "-b", BRANCH]);
        repo.git(&["push", "-q", "origin", BRANCH]);
    }
    (repo, origin)
}

// ---------------------------------------------------------------- preflight

fn preflight(extra: &[(&'static str, &str)]) -> Ran {
    let dir = Scratch::new("preflight");
    let mut e = vec![
        ("ACTION", "open".to_string()),
        ("CLASS", String::new()),
        ("ROUTINE_BECAUSE", String::new()),
        ("CANDIDATE_TAG", "acme-v{version}-rc.{rc}".into()),
        ("RELEASE_TAG", "acme-v{version}".into()),
        ("SPL_REPOSITORY", "example-org/spl-asdlc".into()),
        ("SPL_VERSION", "latest".into()),
        ("CONFIG_FILE", ".spl-asdlc/config.toml".into()),
        ("BRANCH_PREFIX", "release/".into()),
        ("DEFAULT_BRANCH", "main".into()),
    ];
    for (k, v) in extra {
        e.retain(|(key, _)| key != k);
        e.push((k, v.to_string()));
    }
    run_owned(&body("preflight", "validate"), &e, &dir.0)
}

#[test]
fn preflight_accepts_both_gestures_and_an_empty_or_named_class() {
    for action in ["open", "candidate"] {
        for class in ["", "routine", "sensible"] {
            ok(&preflight(&[("ACTION", action), ("CLASS", class)]));
        }
    }
    ok(&preflight(&[
        ("CLASS", "routine"),
        ("ROUTINE_BECAUSE", "docs only"),
    ]));
    ok(&preflight(&[
        ("CANDIDATE_TAG", "v{version}-rc.{rc}"),
        ("RELEASE_TAG", "v{version}"),
        ("BRANCH_PREFIX", "rel/cycles/"),
    ]));
    // A minor line `v<X.Y>` is a channel too: its newest published patch.
    for channel in [
        "latest",
        "staging",
        "v0.4.0",
        "v10.20.30",
        "v1.2",
        "v0.4",
        "v10.20",
    ] {
        ok(&preflight(&[("SPL_VERSION", channel)]));
    }
    ok(&preflight(&[("FORCE_VERSION", "2.0.0")]));
}

#[test]
fn preflight_refuses_what_it_cannot_cut_before_touching_anything() {
    let cases: &[(&[(&'static str, &str)], &str)] = &[
        (&[("ACTION", "close")], "Unknown action 'close'"),
        (&[("ACTION", "")], "Unknown action ''"),
        (
            &[("CLASS", "Routine")],
            "Expected 'routine', 'sensible', or empty",
        ),
        (&[("CLASS", "unclassified")], "Unknown release class"),
        (
            &[("CLASS", "sensible"), ("ROUTINE_BECAUSE", "why")],
            "only applies to the class 'routine'",
        ),
        (
            &[("ROUTINE_BECAUSE", "why")],
            "only applies to the class 'routine' (the class is 'computed')",
        ),
        (
            &[("CANDIDATE_TAG", "acme-v{version}")],
            "must hold {rc} exactly once",
        ),
        (
            &[("CANDIDATE_TAG", "acme-rc.{rc}-v{version}")],
            "must name {version} before {rc}",
        ),
        (
            &[("RELEASE_TAG", "acme-v{version}-{x}")],
            "holds a placeholder other than",
        ),
        (
            &[("RELEASE_TAG", "acme v{version}")],
            "may hold letters, digits",
        ),
        (
            &[("RELEASE_TAG", "acme-v{version}{version}")],
            "{version} exactly once",
        ),
        (
            &[("BRANCH_PREFIX", "release")],
            "must be a path ending in '/'",
        ),
        (&[("SPL_REPOSITORY", "spl-asdlc")], "is not <owner>/<repo>"),
        (
            &[("SPL_VERSION", "main")],
            "spl-asdlc-version 'main' is not a channel",
        ),
        (&[("SPL_VERSION", "0.4.0")], "is not a channel"),
        (&[("SPL_VERSION", "v1")], "is not a channel"),
        (&[("SPL_VERSION", "1.2")], "is not a channel"),
        (&[("SPL_VERSION", "v1.2.x")], "is not a channel"),
        (&[("SPL_VERSION", "v1.2.")], "is not a channel"),
        (&[("SPL_VERSION", "v1.x")], "is not a channel"),
        (&[("SPL_VERSION", "")], "is not a channel"),
        (&[("CONFIG_FILE", "../x.toml")], "inside the repository"),
        (&[("CONFIG_FILE", "/etc/x")], "inside the repository"),
        (&[("CONFIG_FILE", "")], "inside the repository"),
        (&[("FORCE_VERSION", "1.2")], "version '1.2' is not X.Y.Z"),
        (&[("FORCE_VERSION", "v1.2.0")], "is not X.Y.Z"),
        (
            &[("ACTION", "candidate"), ("FORCE_VERSION", "1.2.0")],
            "version only applies to 'open'",
        ),
    ];
    for (extra, words) in cases {
        let r = preflight(extra);
        refused(&r, words);
    }
}

// ------------------------------------------------------------ find the cycle

fn find(repo: &Repo, action: &str, dispatched: &str) -> Ran {
    let stubs = Scratch::new("stubs");
    exec(
        "cut",
        "cycle",
        repo,
        &stubs.0,
        &[("ACTION", action), ("DISPATCHED_REF", dispatched)],
    )
}

#[test]
fn open_names_a_utc_minute_branch_from_the_default_branch_tip() {
    let (repo, _origin) = cycle(false);
    let before = utc_minute();
    let r = find(&repo, "open", "main");
    ok(&r);
    let branch = r.output("branch").unwrap();
    let shape = Regex::new(r"^release/[0-9]{4}-[0-9]{2}-[0-9]{2}-[0-9]{2}-[0-9]{2}-utc$").unwrap();
    assert!(shape.is_match(&branch), "{branch}");
    let after = utc_minute();
    assert!(
        branch == format!("release/{before}-utc") || branch == format!("release/{after}-utc"),
        "{branch} is not the UTC minute ({before}..{after})"
    );
}

fn utc_minute() -> String {
    let out = std::process::Command::new("date")
        .args(["-u", "+%Y-%m-%d-%H-%M"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn open_refuses_while_a_cycle_is_in_flight_and_names_it() {
    let (repo, _origin) = cycle(false);
    repo.git(&[
        "push",
        "-q",
        "origin",
        "main:refs/heads/release/2026-10-01-08-30-utc",
    ]);
    let r = find(&repo, "open", "main");
    refused(&r, "already in flight: release/2026-10-01-08-30-utc");
    // Any branch under the prefix counts, whatever its shape.
    let (repo, _origin) = cycle(false);
    repo.git(&["push", "-q", "origin", "main:refs/heads/release/2026-09-05"]);
    refused(&find(&repo, "open", "main"), "release/2026-09-05");
}

#[test]
fn open_refuses_when_origin_cannot_be_read() {
    let (repo, origin) = cycle(false);
    repo.git(&[
        "remote",
        "set-url",
        "origin",
        &origin.0.join("gone").display().to_string(),
    ]);
    refused(
        &find(&repo, "open", "main"),
        "Could not list the release branches",
    );
}

#[test]
fn open_refuses_a_default_branch_that_moved() {
    let (repo, _origin) = cycle(false);
    repo.write("src/new.rs", "pub fn n() {}\n");
    repo.commit("newer");
    repo.git(&["push", "-q", "origin", "main"]);
    repo.git(&["reset", "-q", "--hard", "HEAD~1"]);
    refused(
        &find(&repo, "open", "main"),
        "main moved while this run started",
    );
}

#[test]
fn a_candidate_is_cut_on_the_one_release_branch_from_origin() {
    // Nothing in flight.
    let (repo, _origin) = cycle(false);
    refused(
        &find(&repo, "candidate", "main"),
        "No release branch is in flight",
    );
    // Dispatched anywhere else than the branch in flight.
    let (repo, _origin) = cycle(true);
    repo.git(&["checkout", "-q", "main"]);
    refused(
        &find(&repo, "candidate", "main"),
        &format!("dispatch the cut on '{BRANCH}', not on 'main'"),
    );
    // On the branch: found on origin, checked out, equal to its remote.
    let r = find(&repo, "candidate", BRANCH);
    ok(&r);
    assert_eq!(r.output("branch").as_deref(), Some(BRANCH));
    assert_eq!(repo.git(&["rev-parse", "--abbrev-ref", "HEAD"]), BRANCH);
    // Two branches break the one-cycle invariant.
    repo.git(&[
        "push",
        "-q",
        "origin",
        "main:refs/heads/release/2026-10-08-09-00-utc",
    ]);
    refused(
        &find(&repo, "candidate", "main"),
        "Several release branches",
    );
    // The retired date-only shape is not a release branch.
    let (repo, _origin) = cycle(false);
    repo.git(&["push", "-q", "origin", "main:refs/heads/release/2026-09-05"]);
    refused(
        &find(&repo, "candidate", "release/2026-09-05"),
        "'release/2026-09-05' is not a release branch",
    );
}

#[test]
fn modified_tracked_files_refuse_the_cut() {
    let (repo, _origin) = cycle(true);
    repo.write("README.md", "edited\n");
    refused(
        &find(&repo, "candidate", BRANCH),
        "Tracked files are modified",
    );
}

// ------------------------------------- open: the published binary, prepared

/// This host's target, as the binary step maps `uname`.
pub(crate) fn target() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("x86_64-unknown-linux-gnu"),
        ("macos", "aarch64") => Some("aarch64-apple-darwin"),
        ("macos", "x86_64") => Some("x86_64-apple-darwin"),
        _ => None,
    }
}

/// The SHA-256 of a file, as `sha256sum` (or `shasum -a 256`) prints it.
fn sha256(path: &Path) -> String {
    let try_tool = |cmd: &str, args: &[&str]| {
        std::process::Command::new(cmd)
            .args(args)
            .arg(path)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
    };
    let line = try_tool("sha256sum", &[])
        .or_else(|| try_tool("shasum", &["-a", "256"]))
        .expect("a sha256 tool");
    line.split_whitespace().next().unwrap().to_string()
}

/// The release `tag` of the method as `gh release download` serves it from
/// `serve/<tag>/`: the archive of this host's target, holding this crate's
/// own binary, and its SHA256SUMS. `tamper` changes the archive after its
/// sum was taken.
pub(crate) fn published(serve: &Path, tag: &str, tamper: bool) -> String {
    let t = target().expect("a published target");
    let name = if tag == "staging" {
        format!("spl-asdlc-staging-{t}")
    } else {
        format!("spl-asdlc-{tag}-{t}")
    };
    let build = serve.join("build").join(&name);
    std::fs::create_dir_all(&build).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_spl-asdlc"), build.join("spl-asdlc")).unwrap();
    let out = serve.join(tag);
    std::fs::create_dir_all(&out).unwrap();
    let archive = out.join(format!("{name}.tar.gz"));
    let tar = std::process::Command::new("tar")
        .arg("-czf")
        .arg(&archive)
        .arg("-C")
        .arg(serve.join("build"))
        .arg(&name)
        .output()
        .unwrap();
    assert!(tar.status.success(), "tar");
    std::fs::write(
        out.join("SHA256SUMS"),
        format!(
            "{}  {name}.tar.gz\n{}  spl-asdlc-{tag}-other-target.zip\n",
            sha256(&archive),
            "0".repeat(64)
        ),
    )
    .unwrap();
    if tamper {
        std::fs::write(&archive, "not the archive that was summed").unwrap();
    }
    name
}

/// A `gh` that names `latest` the latest release, lists `serve/releases.json`
/// for the releases API (failing when there is none), and serves
/// `serve/<tag>/` for `release download`. A release's publisher is
/// `serve/<tag>/author`, else the method's App; its archive's attestation
/// verifies unless `serve/<tag>/unattested` exists, and `serve/old-gh`
/// makes `gh` one with no `attestation` command (ASDLC-9CS7).
pub(crate) fn gh_releases(stubs: &Path, serve: &Path, latest: &str) {
    stub(
        stubs,
        "gh",
        &format!(
            r#"case "$1 $2" in
  "release view") echo "{latest}" ;;
  "api --paginate") cat "{serve}/releases.json" ;;
  "api repos/"*"/releases/tags/"*)
    tag="${{2##*/}}"
    if [ -f "{serve}/$tag/author" ]; then cat "{serve}/$tag/author"; else echo "{PUBLISHER}"; fi
    ;;
  "attestation verify")
    if [ -f "{serve}/old-gh" ]; then echo 'unknown command "attestation" for "gh"' >&2; exit 1; fi
    ref=''; repo=''
    while [ $# -gt 0 ]; do
      case "$1" in
        --source-ref) ref="$2"; shift 2 ;;
        --repo) repo="$2"; shift 2 ;;
        *) shift ;;
      esac
    done
    tag="${{ref#refs/tags/}}"
    if [ -f "{serve}/$tag/unattested" ]; then echo "Error: no attestations found for subject" >&2; exit 1; fi
    # gh's `--format json`: the statement of each verified attestation,
    # its source commit `{serve}/<tag>/commit` (ASDLC-GDGT), its source
    # ref `{serve}/<tag>/source` when another than the tag.
    commit="{ON_MAIN}"; source="$ref"
    if [ -f "{serve}/$tag/commit" ]; then commit="$(cat "{serve}/$tag/commit")"; fi
    if [ -f "{serve}/$tag/source" ]; then source="$(cat "{serve}/$tag/source")"; fi
    printf '[{{"verificationResult":{{"statement":{{"predicate":{{"buildDefinition":{{"resolvedDependencies":[{{"uri":"git+https://github.com/%s@%s","digest":{{"gitCommit":"%s"}}}}]}}}}}}}}}}]\n' "$repo" "$source" "$commit"
    ;;
  "api repos/"*"/git/matching-refs/heads/release/")
    # The cut's branch, and any other `{serve}/release-branches` lists.
    echo "{RELEASE_BRANCH}"
    if [ -f "{serve}/release-branches" ]; then cat "{serve}/release-branches"; fi
    ;;
  "api repos/"*"/compare/"*)
    # A commit is on main, or on the one branch `{serve}/on-<commit>` names.
    range="${{2##*/compare/}}"; commit="${{range%%...*}}"; branch="${{range#*...}}"
    on=main
    if [ -f "{serve}/on-$commit" ]; then on="$(cat "{serve}/on-$commit")"; fi
    if [ "$branch" = "$on" ]; then echo ahead; else echo diverged; fi
    ;;
  "api repos/"*) echo main ;;
  "release download")
    tag="$3"; dir=''; patterns=()
    shift 3
    while [ $# -gt 0 ]; do
      case "$1" in
        --dir) dir="$2"; shift 2 ;;
        --pattern) patterns+=("$2"); shift 2 ;;
        *) shift ;;
      esac
    done
    for p in "${{patterns[@]}}"; do cp "{serve}/$tag/$p" "$dir/" || exit 1; done
    ;;
  *) echo "unexpected gh $*" >&2; exit 1 ;;
esac"#,
            serve = serve.display()
        ),
    );
}

/// The source commit the fake `gh` attests a release built from, unless its
/// `<tag>/commit` names another: on `main`, unless `on-<commit>` names
/// another branch (ASDLC-GDGT).
pub(crate) const ON_MAIN: &str = "1111111111111111111111111111111111111111";

/// The release branch the fake `gh` always lists.
pub(crate) const RELEASE_BRANCH: &str = "release/2026-01-01-00-00-utc";

/// The login of the App that publishes the method's releases: the
/// repository's name, `spl-asdlc`, and `[bot]`.
pub(crate) const PUBLISHER: &str = concat!("spl-asdlc", "[bot]");

fn binary(stubs: &Path, channel: &str) -> Ran {
    let (repo, _origin) = cycle(false);
    exec(
        "cut",
        "binary",
        &repo,
        stubs,
        &[
            ("ACTION", "open"),
            ("SPL_REPOSITORY", "example-org/spl-asdlc"),
            ("SPL_VERSION", channel),
            ("GH_TOKEN", "a-token"),
        ],
    )
}

#[test]
fn open_runs_the_published_binary_of_its_channel_checked_against_its_sums() {
    if target().is_none() {
        return;
    }
    let serve = Scratch::new("serve");
    let stubs = Scratch::new("stubs");
    let name = published(&serve.0, "v9.9.9", false);
    listed(&serve.0, &[release("v9.9.9", false, false)]);
    gh_releases(&stubs.0, &serve.0, "v9.9.9");
    let r = binary(&stubs.0, "latest");
    ok(&r);
    let bin = r.output("bin").expect("the binary's path");
    assert!(bin.ends_with(&format!("{name}/spl-asdlc")), "{bin}");
    // The download's `mktemp -d` is the run's own scratch, gone with it: a
    // run leaves no archive in the system's temporary directory.
    assert!(
        !std::path::Path::new(&bin).exists(),
        "{bin} outlived its run"
    );
    assert!(r.log.contains("checksum verified"), "{}", r.log);
    let seen = calls(&stubs.0, "gh");
    // `latest` reads the releases, to take the newest that carries the
    // binary (ASDLC-789V).
    assert_eq!(
        seen[0],
        "api --paginate repos/example-org/spl-asdlc/releases?per_page=100"
    );
    assert!(
        seen[1].starts_with(&format!(
            "release download v9.9.9 --repo example-org/spl-asdlc --pattern {name}.tar.gz --pattern SHA256SUMS --dir "
        )),
        "{seen:?}"
    );
    // A release tag is that release: nothing asks which is the latest.
    let stubs = Scratch::new("stubs");
    let name = published(&serve.0, "v1.2.3", false);
    gh_releases(&stubs.0, &serve.0, "v9.9.9");
    let r = binary(&stubs.0, "v1.2.3");
    ok(&r);
    assert!(r.output("bin").unwrap().contains(&name));
    // One download, then its publisher, its attestation (ASDLC-9CS7) and
    // where its source commit is (ASDLC-GDGT): on the default branch, the
    // first compared.
    let seen = calls(&stubs.0, "gh");
    assert_eq!(seen.len(), 6, "{seen:?}");
    assert!(seen[0].starts_with("release download v1.2.3 "), "{seen:?}");
    assert_eq!(
        seen[1],
        "api repos/example-org/spl-asdlc/releases/tags/v1.2.3 --jq .author.login // \"\""
    );
    assert!(
        seen[2].starts_with(&format!(
            "attestation verify {}",
            std::path::Path::new(&r.output("bin").unwrap())
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .join(format!("{name}.tar.gz"))
                .display()
        )),
        "{seen:?}"
    );
    assert!(
        seen[2].ends_with(
            "--repo example-org/spl-asdlc --signer-workflow example-org/spl-asdlc/.github/workflows/binaries.yml --source-ref refs/tags/v1.2.3 --deny-self-hosted-runners --format json"
        ),
        "{seen:?}"
    );
    assert_eq!(
        seen[3..],
        [
            "api repos/example-org/spl-asdlc --jq .default_branch // \"\"".to_string(),
            "api repos/example-org/spl-asdlc/git/matching-refs/heads/release/ --jq .[].ref | ltrimstr(\"refs/heads/\")".to_string(),
            format!("api repos/example-org/spl-asdlc/compare/{ON_MAIN}...main --jq .status"),
        ],
        "{seen:?}"
    );
    // The staging channel is the rolling prerelease, built for Linux only.
    let stubs = Scratch::new("stubs");
    if target() == Some("x86_64-unknown-linux-gnu") {
        let name = published(&serve.0, "staging", false);
        gh_releases(&stubs.0, &serve.0, "v9.9.9");
        let r = binary(&stubs.0, "staging");
        ok(&r);
        assert!(r.output("bin").unwrap().contains(&name));
    } else {
        gh_releases(&stubs.0, &serve.0, "v9.9.9");
        refused(&binary(&stubs.0, "staging"), "The staging channel builds");
    }
}

/// One release as the releases API lists it, its binaries attached: this
/// host's archive and SHA256SUMS, both uploaded.
pub(crate) fn release(tag: &str, draft: bool, prerelease: bool) -> String {
    let t = target().unwrap_or("no-target");
    with_assets(
        tag,
        draft,
        prerelease,
        &[
            (&format!("spl-asdlc-{tag}-{t}.tar.gz"), "uploaded"),
            ("SHA256SUMS", "uploaded"),
        ],
    )
}

/// One release with the assets `(name, state)` of `assets` only.
pub(crate) fn with_assets(
    tag: &str,
    draft: bool,
    prerelease: bool,
    assets: &[(&str, &str)],
) -> String {
    let assets: Vec<String> = assets
        .iter()
        .map(|(name, state)| format!(r#"{{"name":"{name}","state":"{state}"}}"#))
        .collect();
    format!(
        r#"{{"tag_name":"{tag}","draft":{draft},"prerelease":{prerelease},"author":{{"login":"{PUBLISHER}"}},"assets":[{}]}}"#,
        assets.join(",")
    )
}

/// `release` as `login` published it, not the App.
pub(crate) fn published_by(release: &str, login: &str) -> String {
    release.replace(
        &format!(r#""author":{{"login":"{PUBLISHER}"}}"#),
        &format!(r#""author":{{"login":"{login}"}}"#),
    )
}

/// `serve/releases.json`, the releases API's one page.
pub(crate) fn listed(serve: &Path, releases: &[String]) {
    std::fs::write(
        serve.join("releases.json"),
        format!("[{}]\n", releases.join(",")),
    )
    .unwrap();
}

#[test]
fn a_minor_line_runs_its_newest_published_patch() {
    if target().is_none() {
        return;
    }
    let serve = Scratch::new("serve");
    // Two pages, newest first by date: the line's newest patch by version
    // is v1.2.10, published before v1.2.3 and ranked above v1.2.9; the
    // draft, the prerelease, the candidate and the other lines are ignored.
    let first = [
        release("v1.2.3", false, false),
        release("v1.2.12", true, false),
        release("v1.2.11", false, true),
        release("v1.3.0", false, false),
        release("v1.20.1", false, false),
    ];
    let second = [
        release("v1.2.10", false, false),
        release("v1.2.9-rc.1", false, false),
        release("v1.2.9", false, false),
        release("v11.2.99", false, false),
        release("staging", false, true),
    ];
    std::fs::write(
        serve.0.join("releases.json"),
        format!("[{}]\n[{}]\n", first.join(","), second.join(",")),
    )
    .unwrap();
    let name = published(&serve.0, "v1.2.10", false);
    let stubs = Scratch::new("stubs");
    gh_releases(&stubs.0, &serve.0, "v1.3.0");
    let r = binary(&stubs.0, "v1.2");
    ok(&r);
    assert!(r.output("bin").unwrap().contains(&name), "{}", r.log);
    assert!(r.log.contains("from the release v1.2.10 of"), "{}", r.log);
    let seen = calls(&stubs.0, "gh");
    assert_eq!(
        seen[0],
        "api --paginate repos/example-org/spl-asdlc/releases?per_page=100"
    );
    assert!(
        seen[1].starts_with(&format!(
            "release download v1.2.10 --repo example-org/spl-asdlc --pattern {name}.tar.gz "
        )),
        "{seen:?}"
    );
    assert_eq!(
        seen.len(),
        7,
        "one list, one download, its publisher, its attestation, its source commit's branch (default, release/, compare): {seen:?}"
    );
    // A line with no published release: only a draft and a prerelease.
    std::fs::write(
        serve.0.join("releases.json"),
        format!(
            "[{},{},{}]",
            release("v1.4.0", true, false),
            release("v1.4.0-rc.1", false, true),
            release("v1.3.0", false, false)
        ),
    )
    .unwrap();
    let stubs = Scratch::new("stubs");
    gh_releases(&stubs.0, &serve.0, "v1.3.0");
    let r = binary(&stubs.0, "v1.4");
    refused(&r, "has no published release of the line v1.4");
    assert!(r.output("bin").is_none());
    assert_eq!(calls(&stubs.0, "gh").len(), 1, "nothing is downloaded");
    // Releases that cannot be listed.
    let stubs = Scratch::new("stubs");
    gh_releases(&stubs.0, &Scratch::new("empty").0, "v1.3.0");
    refused(&binary(&stubs.0, "v1.2"), "Could not list the releases");
}

#[test]
fn a_line_or_latest_skips_a_release_whose_binaries_are_not_attached_yet() {
    // ASDLC-789V: a release is published before its build attaches the
    // archives; a caller dispatched in that window takes the newest release
    // of its line that carries this runner's archive and SHA256SUMS.
    let Some(t) = target() else {
        return;
    };
    let serve = Scratch::new("serve");
    let name = published(&serve.0, "v1.20.0", false);
    let archive = |tag: &str| format!("spl-asdlc-{tag}-{t}.tar.gz");
    listed(
        &serve.0,
        &[
            // Just published, nothing attached yet.
            with_assets("v1.21.0", false, false, &[]),
            // The archive still uploading, SHA256SUMS there.
            with_assets(
                "v1.20.3",
                false,
                false,
                &[(&archive("v1.20.3"), "open"), ("SHA256SUMS", "uploaded")],
            ),
            // The archive, but no SHA256SUMS yet: nothing unverified runs.
            with_assets(
                "v1.20.2",
                false,
                false,
                &[(&archive("v1.20.2"), "uploaded")],
            ),
            // Another target's archive only.
            with_assets(
                "v1.20.1",
                false,
                false,
                &[
                    ("spl-asdlc-v1.20.1-other-target.tar.gz", "uploaded"),
                    ("SHA256SUMS", "uploaded"),
                ],
            ),
            release("v1.20.0", false, false),
            release("v1.19.9", false, false),
        ],
    );
    let notice = |tag: &str| {
        format!(
            "::notice title=spl-asdlc release::Skipped {tag}: its release does not carry {} and SHA256SUMS yet",
            archive(tag)
        )
    };
    // A minor line: the newest of its releases with the binary, each newer
    // one named in a notice.
    let stubs = Scratch::new("stubs");
    gh_releases(&stubs.0, &serve.0, "v1.21.0");
    let r = binary(&stubs.0, "v1.20");
    ok(&r);
    assert!(r.output("bin").unwrap().contains(&name), "{}", r.log);
    assert!(r.log.contains("from the release v1.20.0 of"), "{}", r.log);
    for tag in ["v1.20.3", "v1.20.2", "v1.20.1"] {
        assert!(r.log.contains(&notice(tag)), "{tag}: {}", r.log);
    }
    // Another line is never named.
    assert!(!r.log.contains("v1.21.0"), "{}", r.log);
    assert!(!r.log.contains("Skipped v1.19.9"), "{}", r.log);
    let seen = calls(&stubs.0, "gh");
    assert_eq!(
        seen.len(),
        7,
        "one list, one download, its publisher, its attestation, its source commit's branch (default, release/, compare): {seen:?}"
    );
    assert!(seen[1].starts_with("release download v1.20.0 "), "{seen:?}");
    // `latest`: the same, over every line.
    let stubs = Scratch::new("stubs");
    gh_releases(&stubs.0, &serve.0, "v1.21.0");
    let r = binary(&stubs.0, "latest");
    ok(&r);
    assert!(r.log.contains("from the release v1.20.0 of"), "{}", r.log);
    for tag in ["v1.21.0", "v1.20.3", "v1.20.2", "v1.20.1"] {
        assert!(r.log.contains(&notice(tag)), "{tag}: {}", r.log);
    }
    // A line none of whose releases carries the binary yet is refused,
    // naming each release skipped; nothing is downloaded.
    listed(
        &serve.0,
        &[
            with_assets("v1.22.1", false, false, &[]),
            with_assets("v1.22.0", false, false, &[("SHA256SUMS", "uploaded")]),
            release("v1.21.0", false, false),
        ],
    );
    let stubs = Scratch::new("stubs");
    gh_releases(&stubs.0, &serve.0, "v1.22.1");
    let r = binary(&stubs.0, "v1.22");
    refused(
        &r,
        &format!(
            "No published release of the line v1.22 of example-org/spl-asdlc carries its spl-asdlc-<version>-{t}.tar.gz and SHA256SUMS yet: v1.22.1 v1.22.0."
        ),
    );
    assert!(r.log.contains(&notice("v1.22.1")), "{}", r.log);
    assert_eq!(calls(&stubs.0, "gh").len(), 1, "nothing is downloaded");
}

/// ASDLC-9CS7, on the cut's copy of the fetch step (run by
/// `binary.rs`): a release another login published is passed over by a
/// line or `latest` and refused by its tag, and an archive with no build
/// provenance attestation of the binaries workflow at its tag, or a `gh`
/// that cannot check one, never runs. The staging channel is neither,
/// with a warning that says so.
pub(crate) fn a_release_not_the_apps_or_unattested_never_runs() {
    const OTHER_APP: &str = concat!("other-app", "[bot]");
    let Some(t) = target() else {
        return;
    };
    let serve = Scratch::new("serve");
    let name = published(&serve.0, "v1.20.0", false);
    published(&serve.0, "v1.20.1", false);
    published(&serve.0, "v1.20.2", false);
    // A newer release of the line by a person, one by another App, one by
    // nobody known: each passed over, named, never downloaded.
    listed(
        &serve.0,
        &[
            published_by(&release("v1.20.2", false, false), "a-writer"),
            published_by(&release("v1.20.1", false, false), OTHER_APP),
            release("v1.20.0", false, false).replace(
                &format!(r#""author":{{"login":"{PUBLISHER}"}}"#),
                &format!(r#""author":{{"login":"{}"}}"#, PUBLISHER.to_uppercase()),
            ),
        ],
    );
    let stubs = Scratch::new("stubs");
    gh_releases(&stubs.0, &serve.0, "v1.20.2");
    let r = binary(&stubs.0, "v1.20");
    ok(&r);
    assert!(r.output("bin").unwrap().contains(&name), "{}", r.log);
    for (tag, by) in [("v1.20.2", "a-writer"), ("v1.20.1", OTHER_APP)] {
        assert!(
            r.log.contains(&format!(
                "::notice title=spl-asdlc release::Passed over {tag}: published by {by}, not {PUBLISHER}"
            )),
            "{tag}: {}",
            r.log
        );
    }
    assert!(
        !calls(&stubs.0, "gh")
            .iter()
            .any(|c| c.contains("v1.20.2") || c.contains("v1.20.1")),
        "{:?}",
        calls(&stubs.0, "gh")
    );
    // A line only others published: refused, nothing downloaded.
    listed(
        &serve.0,
        &[published_by(&release("v1.20.2", false, false), "a-writer")],
    );
    let stubs = Scratch::new("stubs");
    gh_releases(&stubs.0, &serve.0, "v1.20.2");
    refused(
        &binary(&stubs.0, "v1.20"),
        &format!("has no published release of the line v1.20 by {PUBLISHER}"),
    );
    assert_eq!(calls(&stubs.0, "gh").len(), 1, "nothing is downloaded");
    // A release tag another login published is refused before it runs.
    std::fs::write(serve.0.join("v1.20.2/author"), "a-writer\n").unwrap();
    let stubs = Scratch::new("stubs");
    gh_releases(&stubs.0, &serve.0, "v1.20.2");
    let r = binary(&stubs.0, "v1.20.2");
    refused(
        &r,
        &format!(
            "The release v1.20.2 of example-org/spl-asdlc was published by a-writer, not {PUBLISHER}"
        ),
    );
    assert!(r.output("bin").is_none());
    assert!(
        !calls(&stubs.0, "gh")
            .iter()
            .any(|c| c.starts_with("attestation")),
        "{:?}",
        calls(&stubs.0, "gh")
    );
    // The App's release whose archive has no attestation of binaries.yml
    // at its tag: refused, naming the workflow and the tag.
    std::fs::write(serve.0.join("v1.20.1/unattested"), "").unwrap();
    let stubs = Scratch::new("stubs");
    gh_releases(&stubs.0, &serve.0, "v1.20.1");
    let r = binary(&stubs.0, "v1.20.1");
    refused(
        &r,
        &format!(
            "spl-asdlc-v1.20.1-{t}.tar.gz of v1.20.1 has no build provenance attestation of example-org/spl-asdlc/.github/workflows/binaries.yml run at refs/tags/v1.20.1"
        ),
    );
    assert!(r.log.contains("no attestations found"), "{}", r.log);
    assert!(r.output("bin").is_none());
    // A runner whose gh cannot check one: refused, never skipped.
    std::fs::write(serve.0.join("old-gh"), "").unwrap();
    let stubs = Scratch::new("stubs");
    gh_releases(&stubs.0, &serve.0, "v1.20.0");
    let r = binary(&stubs.0, "v1.20.0");
    refused(
        &r,
        "This runner's gh cannot check a build provenance attestation",
    );
    assert!(r.output("bin").is_none());
    std::fs::remove_file(serve.0.join("old-gh")).unwrap();
    // The staging channel: its sums only, said in a warning.
    if t == "x86_64-unknown-linux-gnu" {
        published(&serve.0, "staging", false);
        let stubs = Scratch::new("stubs");
        gh_releases(&stubs.0, &serve.0, "v1.20.0");
        let r = binary(&stubs.0, "staging");
        ok(&r);
        assert!(
            r.log.contains(
                "::warning title=spl-asdlc release::staging is the method's sandbox channel"
            ),
            "{}",
            r.log
        );
        assert_eq!(calls(&stubs.0, "gh").len(), 1, "one download");
    }
}

/// ASDLC-GDGT: the cut's copy of `provenance`, which every reusable workflow
/// carries word for word (tests/workflows/binary.rs). An archive attested by
/// binaries.yml at its release tag runs only when the source commit the
/// attestation names is on the default branch or a release/ branch, as
/// `spl-asdlc update` requires (ASDLC-J8BB): a tag on a commit no guarded
/// branch holds is refused before anything is unpacked.
pub(crate) fn an_archive_built_from_a_commit_no_guarded_branch_holds_never_runs() {
    const STRAY: &str = "2222222222222222222222222222222222222222";
    let Some(t) = target() else {
        return;
    };
    let serve = Scratch::new("serve");
    let name = published(&serve.0, "v1.20.3", false);
    // A commit on a release branch, not on main: it runs.
    std::fs::write(serve.0.join("v1.20.3/commit"), STRAY).unwrap();
    std::fs::write(serve.0.join(format!("on-{STRAY}")), RELEASE_BRANCH).unwrap();
    let stubs = Scratch::new("stubs");
    gh_releases(&stubs.0, &serve.0, "v1.20.3");
    let r = binary(&stubs.0, "v1.20.3");
    ok(&r);
    assert!(r.output("bin").unwrap().contains(&name), "{}", r.log);
    assert!(
        calls(&stubs.0, "gh")
            .iter()
            .any(|c| c.contains(&format!("compare/{STRAY}...{RELEASE_BRANCH}"))),
        "{:?}",
        calls(&stubs.0, "gh")
    );
    // The same commit on a branch no one guards: refused, naming it.
    std::fs::write(serve.0.join(format!("on-{STRAY}")), "feature/crafted").unwrap();
    let stubs = Scratch::new("stubs");
    gh_releases(&stubs.0, &serve.0, "v1.20.3");
    let r = binary(&stubs.0, "v1.20.3");
    refused(
        &r,
        &format!(
            "spl-asdlc-v1.20.3-{t}.tar.gz of v1.20.3 was built from {STRAY} which is on neither the default branch of example-org/spl-asdlc nor a release/<YYYY-MM-DD-HH-MM>-utc branch"
        ),
    );
    assert!(r.output("bin").is_none());
    // An attestation that names no source commit of the release tag.
    std::fs::write(serve.0.join("v1.20.3/source"), "refs/heads/main").unwrap();
    let stubs = Scratch::new("stubs");
    gh_releases(&stubs.0, &serve.0, "v1.20.3");
    let r = binary(&stubs.0, "v1.20.3");
    refused(
        &r,
        &format!(
            "The build provenance attestation of spl-asdlc-v1.20.3-{t}.tar.gz of v1.20.3 names no source commit of git+https://github.com/example-org/spl-asdlc@refs/tags/v1.20.3"
        ),
    );
    assert!(r.output("bin").is_none());
    assert!(
        !calls(&stubs.0, "gh")
            .iter()
            .any(|c| c.contains("/compare/")),
        "{:?}",
        calls(&stubs.0, "gh")
    );
    // ASDLC-N8W3. The same commit on branches under release/ that the cut
    // did not name: refused, and none of them is even compared.
    std::fs::remove_file(serve.0.join("v1.20.3/source")).unwrap();
    let others = [
        "release/crafted",
        "release/2026-01-01-00-00-utc-x",
        "release/x/2026-01-01-00-00-utc",
    ];
    std::fs::write(serve.0.join("release-branches"), others.join("\n")).unwrap();
    for other in others {
        std::fs::write(serve.0.join(format!("on-{STRAY}")), other).unwrap();
        let stubs = Scratch::new("stubs");
        gh_releases(&stubs.0, &serve.0, "v1.20.3");
        let r = binary(&stubs.0, "v1.20.3");
        refused(&r, "nor a release/<YYYY-MM-DD-HH-MM>-utc branch");
        assert!(r.output("bin").is_none(), "{other}");
        assert!(
            !calls(&stubs.0, "gh")
                .iter()
                .any(|c| c.contains(&format!("...{other}"))),
            "{other}"
        );
    }
}

#[test]
fn a_binary_its_sums_do_not_vouch_for_never_runs() {
    if target().is_none() {
        return;
    }
    let serve = Scratch::new("serve");
    let stubs = Scratch::new("stubs");
    published(&serve.0, "v9.9.9", true);
    listed(&serve.0, &[release("v9.9.9", false, false)]);
    gh_releases(&stubs.0, &serve.0, "v9.9.9");
    let r = binary(&stubs.0, "latest");
    refused(&r, "does not match its SHA256SUMS line");
    assert!(r.output("bin").is_none());
    // A release whose sums list another archive only.
    let serve = Scratch::new("serve");
    let name = published(&serve.0, "v9.9.9", false);
    let sums = serve.0.join("v9.9.9/SHA256SUMS");
    let text = std::fs::read_to_string(&sums).unwrap();
    std::fs::write(
        &sums,
        text.lines()
            .filter(|l| !l.contains(&name))
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    listed(&serve.0, &[release("v9.9.9", false, false)]);
    let stubs = Scratch::new("stubs");
    gh_releases(&stubs.0, &serve.0, "v9.9.9");
    refused(&binary(&stubs.0, "latest"), "lists no");
    // A release tag whose archive cannot be downloaded (not attached yet)
    // is refused, never replaced by another release: the error names the
    // archive (ASDLC-789V).
    let stubs = Scratch::new("stubs");
    gh_releases(&stubs.0, &Scratch::new("empty").0, "v9.9.9");
    let r = binary(&stubs.0, "v9.9.9");
    refused(
        &r,
        &format!(
            "Could not download spl-asdlc-v9.9.9-{}.tar.gz and SHA256SUMS from the release v9.9.9",
            target().unwrap()
        ),
    );
    assert!(!r.log.contains("::notice"), "{}", r.log);
    assert!(
        calls(&stubs.0, "gh")[0].starts_with("release download v9.9.9 "),
        "nothing is listed: {:?}",
        calls(&stubs.0, "gh")
    );
}

/// A product with a release cycle and one feature to release: its
/// configuration, a version file, the feature, all on `main` and its origin.
fn product() -> (Repo, Scratch) {
    let (repo, origin) = Repo::with_origin();
    repo.write(
        ".spl-asdlc/config.toml",
        "schema = 1\n[product]\nname = \"acme\"\n\n[release]\nangles = []\n\n[[release.version_files]]\npath = \"VERSION\"\npattern = \"acme {version}\"\n",
    );
    repo.write("VERSION", "acme 0.0.0\n");
    repo.commit("chore: the release cycle");
    repo.write("src/feature.rs", "pub fn g() {}\n");
    repo.commit("feat: the first feature (#1)");
    repo.git(&["push", "-q", "origin", "main"]);
    (repo, origin)
}

fn open_step(repo: &Repo, extra: &[(&'static str, &str)]) -> Ran {
    let stubs = Scratch::new("stubs");
    let mut e: Vec<(&'static str, &str)> = vec![
        ("ACTION", "open"),
        ("BRANCH", BRANCH),
        ("BIN", env!("CARGO_BIN_EXE_spl-asdlc")),
        ("CONFIG_FILE", ".spl-asdlc/config.toml"),
        ("APP_SLUG", "example-app"),
    ];
    for (k, v) in extra {
        e.retain(|(key, _)| key != k);
        e.push((k, v));
    }
    exec("cut", "open", repo, &stubs.0, &e)
}

fn git_in(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn open_prepares_the_release_and_pushes_the_branch_with_its_first_candidate() {
    let (repo, origin) = product();
    let main = repo.git(&["rev-parse", "main"]);
    let r = open_step(&repo, &[]);
    ok(&r);
    assert_eq!(r.output("version").as_deref(), Some("0.1.0"), "{}", r.log);
    assert_eq!(r.output("branch").as_deref(), Some(BRANCH));
    assert!(r.log.contains("Release notes:"), "{}", r.log);
    // One commit on the new branch: the version and the notes.
    assert_eq!(repo.git(&["rev-parse", "--abbrev-ref", "HEAD"]), BRANCH);
    assert_eq!(repo.git(&["rev-parse", "HEAD~1"]), main);
    assert_eq!(
        repo.git(&["log", "-1", "--format=%s|%an"]),
        format!("chore(release): v0.1.0|{}[bot]", "example-app")
    );
    let files = repo.git(&["show", "--name-only", "--format=", "HEAD"]);
    assert_eq!(files, "CHANGELOG.md\nVERSION");
    assert_eq!(repo.git(&["show", "HEAD:VERSION"]), "acme 0.1.0");
    let changelog = repo.git(&["show", "HEAD:CHANGELOG.md"]);
    assert!(
        changelog.starts_with("# Changelog\n\n## 0.1.0 ("),
        "a first release, measured from the root: {changelog}"
    );
    assert!(
        changelog
            .contains("* the first feature ([#1](https://github.com/example-org/acme/issues/1))"),
        "{changelog}"
    );
    // Nothing on origin yet: the branch goes with its first candidate.
    assert!(git_in(&origin.0, &["branch", "--list", BRANCH]).is_empty());

    let computed = compute(&repo, &[("ACTION", "open"), ("VERSION", "0.1.0")]);
    ok(&computed);
    assert_eq!(computed.output("tag").as_deref(), Some("acme-v0.1.0-rc.1"));
    assert_eq!(computed.output("base").as_deref(), Some("root"));
    let r = tag_step(&repo, &computed, "open");
    ok(&r);
    assert_eq!(r.output("tag").as_deref(), Some("acme-v0.1.0-rc.1"));
    assert_eq!(r.output("version").as_deref(), Some("0.1.0"));
    let head = repo.git(&["rev-parse", "HEAD"]);
    assert_eq!(git_in(&origin.0, &["rev-parse", BRANCH]), head);
    assert_eq!(
        git_in(&origin.0, &["rev-parse", "acme-v0.1.0-rc.1^{commit}"]),
        head
    );
    assert!(
        r.log
            .contains(&format!("--ref {BRANCH} -f action=candidate"))
    );
}

#[test]
fn open_forces_the_version_it_is_given() {
    let (repo, _origin) = product();
    let r = open_step(&repo, &[("FORCE_VERSION", "2.0.0")]);
    ok(&r);
    assert_eq!(r.output("version").as_deref(), Some("2.0.0"), "{}", r.log);
    assert_eq!(
        repo.git(&["log", "-1", "--format=%s"]),
        "chore(release): v2.0.0"
    );
    assert_eq!(repo.git(&["show", "HEAD:VERSION"]), "acme 2.0.0");
}

#[test]
fn open_with_nothing_to_release_creates_nothing() {
    let (repo, origin) = product();
    repo.git(&["tag", "acme-v0.1.0"]);
    let r = open_step(&repo, &[]);
    refused(&r, "release prepare refused");
    assert!(
        r.log
            .contains("nothing to release: no commit since acme-v0.1.0"),
        "{}",
        r.log
    );
    assert!(r.output("version").is_none());
    assert!(git_in(&origin.0, &["branch", "--list", BRANCH]).is_empty());
}

#[test]
fn open_reads_the_configuration_of_the_default_branch() {
    let (repo, _origin) = cycle(false);
    refused(
        &open_step(&repo, &[]),
        "main carries no .spl-asdlc/config.toml",
    );
}

#[test]
fn a_dry_run_of_open_prints_the_version_and_commits_nothing() {
    let (repo, _origin) = product();
    let head = repo.git(&["rev-parse", "HEAD"]);
    let r = open_step(&repo, &[("DRY_RUN", "true")]);
    ok(&r);
    assert_eq!(r.output("version").as_deref(), Some("0.1.0"));
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), head);
    assert_eq!(repo.git(&["rev-parse", "--abbrev-ref", "HEAD"]), "main");
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
}

// ------------------------------------------------ candidate: the cycle's version

fn version(repo: &Repo) -> Ran {
    let stubs = Scratch::new("stubs");
    exec("cut", "version", repo, &stubs.0, &[("BRANCH", BRANCH)])
}

#[test]
fn a_candidate_takes_the_version_of_its_cycles_newest_candidate() {
    let (repo, _origin) = cycle(true);
    repo.git(&["tag", "acme-v1.0.0"]);
    repo.git(&["tag", "acme-v1.0.0-rc.3"]);
    repo.write("src/fix.rs", "pub fn f() {}\n");
    repo.commit("fix");
    repo.git(&["tag", "acme-v1.1.0-rc.1"]);
    repo.git(&["tag", "acme-v1.1.0-rc.2"]);
    repo.git(&["tag", "acme-v1.10.0-rc.1", "HEAD~1"]);
    // Not reachable from the branch: another line's candidate.
    repo.git(&[
        "tag",
        "acme-v9.0.0-rc.1",
        &repo.git(&["commit-tree", "-m", "x", "HEAD^{tree}"]),
    ]);
    // A fix after the newest candidate: the head carries none.
    repo.write("src/fix.rs", "pub fn f() { () }\n");
    repo.commit("another fix");
    let r = version(&repo);
    ok(&r);
    // 1.10.0 > 1.1.0: numeric, not textual.
    assert_eq!(r.output("version").as_deref(), Some("1.10.0"), "{}", r.log);
    // Once that version is published, nothing is left to cut.
    repo.git(&["tag", "acme-v1.10.0"]);
    refused(&version(&repo), "is already published (acme-v1.10.0)");
}

/// ASDLC-32FE, ASDLC-4Q8D: a commit is cut once, whoever asks. A second
/// cut on a head that already carries a candidate succeeds, cuts nothing
/// and says so; a fix merged after it cuts.
#[test]
fn a_second_cut_on_the_same_head_creates_no_tag() {
    let (repo, _origin) = cycle(true);
    repo.write("src/fix.rs", "pub fn f() {}\n");
    repo.commit("fix");
    repo.git(&["tag", "-a", "acme-v1.1.0-rc.4", "-m", "Release candidate"]);
    let r = version(&repo);
    ok(&r);
    assert!(
        r.log.contains("::notice title=Release cut skipped::Nothing cut: the head of release/2026-10-07-12-00-utc already carries the candidate acme-v1.1.0-rc.4"),
        "{}",
        r.log
    );
    assert_eq!(r.output("proceed").as_deref(), Some("false"), "{}", r.log);
    assert_eq!(r.output("skipped").as_deref(), Some("acme-v1.1.0-rc.4"));
    assert_eq!(r.output("version"), None, "no candidate is computed");
    repo.write("src/fix.rs", "pub fn f() { () }\n");
    repo.commit("another fix");
    let r = version(&repo);
    ok(&r);
    assert_eq!(r.output("version").as_deref(), Some("1.1.0"), "{}", r.log);
    assert_eq!(r.output("proceed").as_deref(), Some("true"));
}

#[test]
fn a_candidate_on_a_branch_with_no_first_candidate_is_refused() {
    let (repo, _origin) = cycle(true);
    refused(
        &version(&repo),
        "No candidate of this cycle is on release/2026-10-07-12-00-utc",
    );
}

// ------------------------------------------------------ class, round, delta

/// The configuration's path, as the cut's `config-file` input defaults it.
const CONFIG: &str = ".spl-asdlc/config.toml";

/// A configuration whose review angles carry the reviewed paths: one angle
/// on every PR (no paths), two on paths, one glob shared by both.
const TABLE: &str = r#"schema = 1

[review]
coordinators = ["coordinator-login"]

[[review.angles]]
key = "maintainability"

[[review.angles]]
key = "security"
paths = ["src/auth/**", ".github/workflows/**"]

[[review.angles]]
key = "design"
paths = ["src/auth/**"]
"#;

/// A release branch whose published base is `acme-v1.0.0`, carrying the
/// configuration, with one more commit touching `path`.
fn delta(path: &str) -> (Repo, Scratch) {
    let (repo, origin) = Repo::with_origin();
    repo.write(CONFIG, TABLE);
    repo.commit("table");
    repo.git(&["tag", "acme-v1.0.0"]);
    repo.git(&["push", "-q", "origin", "main", "--tags"]);
    repo.git(&["checkout", "-q", "-b", BRANCH]);
    repo.write(path, "changed\n");
    repo.commit("change");
    repo.git(&["push", "-q", "origin", BRANCH, "--tags"]);
    (repo, origin)
}

fn compute(repo: &Repo, extra: &[(&'static str, &str)]) -> Ran {
    let stubs = Scratch::new("stubs");
    let mut e: Vec<(&'static str, &str)> = vec![
        ("ACTION", "candidate"),
        ("BRANCH", BRANCH),
        ("VERSION", "1.1.0"),
        ("CLASS", ""),
        ("ROUTINE_BECAUSE", ""),
        ("MAIN_MERGE_BECAUSE", ""),
        ("CONFIG_FILE", CONFIG),
    ];
    for (k, v) in extra {
        e.retain(|(key, _)| key != k);
        e.push((k, v));
    }
    exec("cut", "candidate", repo, &stubs.0, &e)
}

fn trailers(r: &Ran) -> String {
    r.block("trailers").unwrap_or_default()
}

#[test]
fn the_class_is_computed_from_the_reviewed_paths_the_candidate_carries() {
    let (repo, _o) = delta("docs/guide.md");
    let r = compute(&repo, &[]);
    ok(&r);
    assert_eq!(r.output("class").as_deref(), Some("routine"));
    assert_eq!(
        r.output("class-reason").as_deref(),
        Some("no reviewed path touched")
    );
    assert_eq!(r.output("tag").as_deref(), Some("acme-v1.1.0-rc.1"));
    assert_eq!(r.output("round").as_deref(), Some("1"));
    assert_eq!(r.output("previous-tag").as_deref(), Some("acme-v1.0.0"));
    let t = trailers(&r);
    assert!(t.contains("Release-Class: routine\n"), "{t}");
    assert!(t.contains("Release-Class-Base: acme-v1.0.0\n"), "{t}");
    assert!(t.ends_with("Release-Class-Surfaces: none"), "{t}");

    // `*` crosses `/`, and a directory glob matches what lies under it.
    for path in ["src/auth/deep/token.rs", ".github/workflows/ci.yml"] {
        let (repo, _o) = delta(path);
        let r = compute(&repo, &[]);
        ok(&r);
        assert_eq!(r.output("class").as_deref(), Some("sensible"), "{path}");
        assert_eq!(
            r.output("class-reason"),
            Some(format!("touches the reviewed path {path}"))
        );
    }
}

#[test]
fn review_angles_without_paths_review_no_path_apart_so_the_class_is_routine() {
    let (repo, _o) = delta("src/auth/token.rs");
    repo.write(
        CONFIG,
        "schema = 1\n[review]\nangles = []\n\n[release]\nangles = []\n",
    );
    repo.commit("no review angle");
    let r = compute(&repo, &[]);
    ok(&r);
    assert!(
        r.log
            .contains("No review angle of .spl-asdlc/config.toml carries paths"),
        "{}",
        r.log
    );
    assert_eq!(r.output("class").as_deref(), Some("routine"), "{}", r.log);
    assert!(trailers(&r).contains("Release-Class-Surfaces: none"));
}

#[test]
fn every_way_of_not_knowing_the_class_is_sensible() {
    // A published release exists, but none the candidate's history reaches.
    let (repo, _o) = delta("docs/a.md");
    repo.git(&["tag", "-d", "acme-v1.0.0"]);
    repo.git(&["push", "-q", "origin", ":refs/tags/acme-v1.0.0"]);
    let elsewhere = repo.git(&["commit-tree", "HEAD^{tree}", "-m", "elsewhere"]);
    repo.git(&["tag", "acme-v0.5.0", &elsewhere]);
    repo.git(&["push", "-q", "origin", "acme-v0.5.0"]);
    let r = compute(&repo, &[]);
    ok(&r);
    assert_eq!(r.output("class").as_deref(), Some("sensible"));
    assert!(
        r.output("class-reason")
            .unwrap()
            .starts_with("the candidate class could not be computed: no published release"),
        "{}",
        r.log
    );
    assert!(trailers(&r).contains("Release-Class-Base: none"));
    assert!(trailers(&r).contains("Release-Class-Surfaces: unknown"));
    // An RC tag is never the published base.
    repo.git(&["tag", "acme-v0.9.0-rc.1", "HEAD~1"]);
    let r = compute(&repo, &[]);
    assert_eq!(r.output("class").as_deref(), Some("sensible"));
    // The candidate carries no configuration, or one whose angles' paths
    // cannot be read.
    for table in [
        None,
        Some("not toml ="),
        Some("[[review.angles]]\nkey = \"security\"\npaths = [\"\"]\n"),
        Some("[[review.angles]]\nkey = \"security\"\npaths = \"src/**\"\n"),
        Some("[review]\nangles = \"security\"\n"),
    ] {
        let (repo, _o) = delta("docs/a.md");
        match table {
            None => {
                repo.git(&["rm", "-q", CONFIG]);
            }
            Some(t) => repo.write(CONFIG, t),
        }
        repo.commit("table");
        let r = compute(&repo, &[]);
        ok(&r);
        assert_eq!(r.output("class").as_deref(), Some("sensible"), "{table:?}");
        assert!(
            r.output("class-reason")
                .unwrap()
                .contains("could not be computed"),
            "{table:?}"
        );
    }
    // An empty delta is nobody telling.
    let (repo, _o) = delta("docs/a.md");
    repo.git(&["tag", "-f", "acme-v1.0.0"]);
    repo.git(&["push", "-q", "-f", "origin", "acme-v1.0.0"]);
    let r = compute(&repo, &[]);
    assert_eq!(r.output("class").as_deref(), Some("sensible"), "{}", r.log);
    assert!(
        r.output("class-reason")
            .unwrap()
            .contains("no path changed")
    );
}

#[test]
fn a_first_release_is_classed_on_its_whole_history_with_no_tag_set_by_hand() {
    // A brand-new product: no release was ever published, only candidates.
    let (repo, _o) = delta("docs/a.md");
    repo.git(&["tag", "-d", "acme-v1.0.0"]);
    repo.git(&["push", "-q", "origin", ":refs/tags/acme-v1.0.0"]);
    repo.git(&["tag", "acme-v0.9.0-rc.1", "HEAD~1"]);
    repo.git(&["push", "-q", "origin", "acme-v0.9.0-rc.1"]);
    let r = compute(&repo, &[]);
    ok(&r);
    assert!(
        r.log.contains("No published release (acme-v*) exists: this is the product's first release, measured from the repository's root (its whole history)."),
        "{}",
        r.log
    );
    // No reviewed path anywhere in the history: routine, and said why.
    assert_eq!(r.output("class").as_deref(), Some("routine"), "{}", r.log);
    assert_eq!(
        r.output("class-reason").as_deref(),
        Some("no reviewed path touched (first release: measured from the repository's root)")
    );
    assert_eq!(r.output("base").as_deref(), Some("root"));
    assert_eq!(r.output("previous-tag").as_deref(), Some(""));
    let t = trailers(&r);
    assert!(t.contains("Release-Class-Base: root\n"), "{t}");
    assert!(t.contains("Release-Class-Surfaces: none"), "{t}");
    assert!(r.log.contains("(since the repository's root)"), "{}", r.log);

    // A reviewed path anywhere in the history, here on `main` before the
    // cycle, makes the first release sensible.
    let (repo, _o) = Repo::with_origin();
    repo.write(CONFIG, TABLE);
    repo.write("src/auth/token.rs", "first\n");
    repo.commit("table and auth");
    repo.git(&["checkout", "-q", "-b", BRANCH]);
    repo.write("docs/a.md", "changed\n");
    repo.commit("change");
    repo.git(&["push", "-q", "origin", "main", BRANCH]);
    let r = compute(&repo, &[]);
    ok(&r);
    assert_eq!(r.output("class").as_deref(), Some("sensible"), "{}", r.log);
    assert_eq!(
        r.output("class-reason").as_deref(),
        Some(
            "touches the reviewed path src/auth/token.rs (first release: measured from the repository's root)"
        )
    );
    assert!(trailers(&r).contains("Release-Class-Surfaces: src/auth/**"));
}

#[test]
fn routine_on_a_reviewed_path_needs_a_reason_and_the_tag_records_it() {
    let (repo, _o) = delta("src/auth/session.rs");
    let r = compute(&repo, &[("CLASS", "routine")]);
    refused(&r, "Refusing the class 'routine'");
    assert!(
        r.log.contains("src/auth/session.rs  (src/auth/**)"),
        "{}",
        r.log
    );
    assert!(r.log.contains("class 'sensible'"), "{}", r.log);
    let r = compute(
        &repo,
        &[
            ("CLASS", "routine"),
            ("ROUTINE_BECAUSE", "a comment\n\tin the session module"),
        ],
    );
    ok(&r);
    assert_eq!(
        r.output("class-reason").as_deref(),
        Some("forced with the class input")
    );
    let t = trailers(&r);
    assert!(t.contains("Release-Class: routine\n"), "{t}");
    assert!(t.contains("Release-Class-Surfaces: src/auth/**\n"), "{t}");
    assert!(
        t.contains("Release-Class-Justification: a comment in the session module"),
        "{t}"
    );
    // Sensible never needs a reason.
    let r = compute(&repo, &[("CLASS", "sensible")]);
    ok(&r);
    assert!(!trailers(&r).contains("Justification"));
    // A clean delta records no justification: it would read as a waiver.
    let (repo, _o) = delta("docs/a.md");
    let r = compute(&repo, &[("CLASS", "routine"), ("ROUTINE_BECAUSE", "why")]);
    ok(&r);
    assert!(!trailers(&r).contains("Justification"), "{}", trailers(&r));
    // Unknown reviewed paths are treated like a hit.
    repo.write(CONFIG, "garbage");
    repo.commit("break the table");
    refused(
        &compute(&repo, &[("CLASS", "routine")]),
        "reviewed paths are 'unknown'",
    );
}

#[test]
fn the_next_round_is_the_lowest_unused_and_reopens_from_the_previous_candidate() {
    let (repo, _o) = delta("docs/a.md");
    repo.git(&["tag", "acme-v1.1.0-rc.1", "HEAD~1"]);
    repo.git(&["push", "-q", "origin", "--tags"]);
    let r = compute(&repo, &[]);
    ok(&r);
    assert_eq!(r.output("tag").as_deref(), Some("acme-v1.1.0-rc.2"));
    assert_eq!(
        r.output("previous-tag").as_deref(),
        Some("acme-v1.1.0-rc.1")
    );
    assert!(
        r.log
            .contains("Changed since acme-v1.1.0-rc.1 (1 file(s)):"),
        "{}",
        r.log
    );
    // The class is still measured from the published release.
    assert!(trailers(&r).contains("Release-Class-Base: acme-v1.0.0"));
    assert!(!r.log.contains("::warning"), "{}", r.log);
    // A third round is a warning, not a refusal.
    repo.git(&["tag", "acme-v1.1.0-rc.2"]);
    let r = compute(&repo, &[]);
    ok(&r);
    assert_eq!(r.output("round").as_deref(), Some("3"));
    assert!(r.log.contains("Two rounds is the cap"), "{}", r.log);
}

#[test]
fn renames_and_non_ascii_paths_are_listed_whole() {
    let (repo, _o) = delta("docs/a.md");
    repo.git(&["tag", "acme-v1.1.0-rc.1"]);
    repo.git(&["mv", "docs/a.md", "docs/été.md"]);
    repo.commit("rename");
    let r = compute(&repo, &[]);
    ok(&r);
    assert!(r.log.contains("  docs/a.md\n"), "{}", r.log);
    assert!(r.log.contains("  docs/été.md\n"), "{}", r.log);
}

#[test]
fn an_unreadable_delta_since_the_previous_candidate_refuses() {
    let (repo, _o) = delta("docs/a.md");
    let blob = repo.git(&["hash-object", "-w", "README.md"]);
    repo.git(&["tag", "acme-v1.1.0-rc.1", &blob]);
    refused(
        &compute(&repo, &[]),
        "Could not list the files changed since acme-v1.1.0-rc.1",
    );
}

#[test]
fn main_merged_into_the_cycle_is_refused_unless_justified() {
    let (repo, _o) = delta("docs/a.md");
    repo.git(&["tag", "acme-v1.1.0-rc.1"]);
    repo.git(&["push", "-q", "origin", "--tags"]);
    // A fix on the release branch itself is not a merge of main.
    repo.write("src/fix.rs", "pub fn f() {}\n");
    repo.commit("fix(x): on the branch");
    let r = compute(&repo, &[]);
    ok(&r);
    assert!(!trailers(&r).contains("Main-Merge"));
    // Main moves on, and is merged into the branch.
    repo.git(&["checkout", "-q", "main"]);
    repo.write("src/feature.rs", "pub fn g() {}\n");
    repo.commit("feat: on main");
    repo.git(&["push", "-q", "origin", "main"]);
    repo.git(&["checkout", "-q", BRANCH]);
    repo.git(&["merge", "-q", "--no-edit", "main"]);
    let r = compute(&repo, &[]);
    refused(&r, "main was merged into");
    assert!(r.log.contains("feat: on main"), "{}", r.log);
    assert!(r.log.contains("never main merged into it"), "{}", r.log);
    let r = compute(
        &repo,
        &[("MAIN_MERGE_BECAUSE", "the merge-back\nconflicted")],
    );
    ok(&r);
    let t = trailers(&r);
    assert!(t.contains("Release-Main-Merge-Commits: 1\n"), "{t}");
    assert!(
        t.ends_with("Release-Main-Merge-Justification: the merge-back conflicted"),
        "{t}"
    );
    // Once a candidate covers it, it is not asked about again.
    repo.git(&["tag", "acme-v1.1.0-rc.2"]);
    repo.write("src/fix2.rs", "pub fn h() {}\n");
    repo.commit("fix: again");
    let r = compute(&repo, &[]);
    ok(&r);
    assert!(!trailers(&r).contains("Main-Merge"));
}

#[test]
fn the_first_candidate_of_a_cycle_is_never_asked_about_main() {
    let (repo, _o) = delta("docs/a.md");
    repo.git(&["checkout", "-q", "main"]);
    repo.write("src/feature.rs", "pub fn g() {}\n");
    repo.commit("feat: on main");
    repo.git(&["push", "-q", "origin", "main"]);
    repo.git(&["checkout", "-q", BRANCH]);
    repo.git(&["merge", "-q", "--no-edit", "main"]);
    ok(&compute(&repo, &[]));
}

#[test]
fn an_unreadable_default_branch_refuses_a_later_round() {
    let (repo, origin) = delta("docs/a.md");
    repo.git(&["tag", "acme-v1.1.0-rc.1"]);
    repo.git(&["push", "-q", "origin", "--tags"]);
    // Tags still fetch from the copy; main cannot. The copy is a mirror clone,
    // not a file copy: the push may leave git's auto-maintenance running on
    // the origin, whose lock files a `cp -R` can catch half-gone.
    let copy = Scratch::new("copy");
    let out = std::process::Command::new("git")
        .args(["clone", "-q", "--mirror"])
        .arg(&origin.0)
        .arg(&copy.0)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git clone --mirror: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = std::process::Command::new("git")
        .args(["update-ref", "-d", "refs/heads/main"])
        .current_dir(&copy.0)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git update-ref: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    repo.git(&["remote", "set-url", "origin", &copy.0.display().to_string()]);
    refused(&compute(&repo, &[]), "Could not read origin/main");
}

// ------------------------------------------------------------- tag and push

fn tag_step(repo: &Repo, computed: &Ran, action: &str) -> Ran {
    let stubs = Scratch::new("stubs");
    let get = |k: &str| computed.output(k).unwrap_or_default();
    let version = get("tag")
        .trim_start_matches("acme-v")
        .split("-rc.")
        .next()
        .unwrap_or_default()
        .to_string();
    run_owned(
        &body("cut", "tag"),
        &[
            ("PATH", path_with(&stubs.0)),
            ("ACTION", action.to_string()),
            ("DEFAULT_BRANCH", "main".to_string()),
            ("BRANCH", BRANCH.to_string()),
            ("VERSION", version),
            ("TAG", get("tag")),
            ("ROUND", get("round")),
            ("CLASS_OUT", get("class")),
            ("CLASS_REASON", get("class-reason")),
            ("PREVIOUS", get("previous-tag")),
            ("COMMIT", get("commit")),
            ("TRAILERS", trailers(computed)),
            ("APP_SLUG", "example-app".to_string()),
        ],
        &repo.dir.0,
    )
}

#[test]
fn the_candidate_is_an_annotated_tag_pushed_without_force_that_the_gate_reads() {
    let (repo, origin) = delta("src/auth/x.rs");
    let computed = compute(
        &repo,
        &[("CLASS", "routine"), ("ROUTINE_BECAUSE", "renames only")],
    );
    ok(&computed);
    let r = tag_step(&repo, &computed, "candidate");
    ok(&r);
    assert_eq!(r.output("tag").as_deref(), Some("acme-v1.1.0-rc.1"));
    assert_eq!(r.output("class").as_deref(), Some("routine"));
    let git_origin = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(&origin.0)
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    assert_eq!(git_origin(&["cat-file", "-t", "acme-v1.1.0-rc.1"]), "tag");
    assert_eq!(
        git_origin(&["rev-parse", "acme-v1.1.0-rc.1^{commit}"]),
        repo.git(&["rev-parse", "HEAD"])
    );
    let message = git_origin(&[
        "for-each-ref",
        "--format=%(contents)",
        "refs/tags/acme-v1.1.0-rc.1",
    ]);
    assert!(
        message.starts_with("Release candidate acme-v1.1.0-rc.1\n\nRelease-Class: routine\n"),
        "{message}"
    );
    assert!(message.contains("Release-Class-Justification: renames only"));
    let tagger = git_origin(&[
        "for-each-ref",
        "--format=%(taggername)",
        "refs/tags/acme-v1.1.0-rc.1",
    ]);
    assert_eq!(tagger, format!("{}[bot]", "example-app"));

    // The gate's resolver reads back the class the cut wrote.
    let gate = workflow(".github/workflows/asdlc-release-gate.yml");
    let resolved = crate::harness::run(
        &run_body(&step(&gate, "candidate", "class")),
        &[
            ("EVENT_NAME", "push"),
            ("DISPATCH_CLASS", ""),
            ("REF_TYPE", "tag"),
            ("REF_NAME", "acme-v1.1.0-rc.1"),
        ],
        &repo.dir.0,
    );
    assert_eq!(resolved.output("class").as_deref(), Some("routine"));

    // A tag that exists is never moved: a second push fails, leaving nothing.
    repo.git(&["tag", "-d", "acme-v1.1.0-rc.1"]);
    repo.write("docs/b.md", "b\n");
    repo.commit("b");
    let again = compute(&repo, &[("CLASS", "sensible")]);
    ok(&again);
    let stale = Ran {
        code: 0,
        log: String::new(),
        outputs: again
            .outputs
            .replace("acme-v1.1.0-rc.2", "acme-v1.1.0-rc.1"),
    };
    // Only origin has it now (a local one would already refuse the creation).
    repo.git(&["tag", "-d", "acme-v1.1.0-rc.1"]);
    let r = tag_step(&repo, &stale, "candidate");
    refused(&r, "Could not push acme-v1.1.0-rc.1");
    assert!(
        repo.git(&["tag", "--list", "acme-v1.1.0-rc.1"]).is_empty(),
        "the local tag is removed"
    );
}

#[test]
fn a_moved_head_is_never_tagged() {
    let (repo, _o) = delta("docs/a.md");
    let computed = compute(&repo, &[]);
    repo.write("docs/c.md", "c\n");
    repo.commit("c");
    refused(&tag_step(&repo, &computed, "candidate"), "HEAD moved");
}

// -------------------------------------------------------------------- shape

#[test]
fn the_cut_is_two_called_jobs_with_the_bridges_one_input() {
    let doc = workflow(CUT);
    let jobs: Vec<&str> = doc["jobs"]
        .as_hash()
        .unwrap()
        .keys()
        .filter_map(|k| k.as_str())
        .collect();
    assert_eq!(jobs, ["preflight", "cut"]);
    assert_eq!(
        doc["jobs"]["preflight"]["runs-on"].as_str(),
        Some("ubuntu-latest")
    );
    assert_eq!(doc["jobs"]["cut"]["needs"].as_str(), Some("preflight"));
    assert_eq!(
        doc["jobs"]["cut"]["if"].as_str(),
        Some("needs.preflight.result == 'success'")
    );
    let inputs = doc["on"]["workflow_call"]["inputs"].as_hash().unwrap();
    // `action` is the one input the bridge passes; the others the caller
    // fixes or its dispatch defaults.
    for (k, v) in inputs {
        let k = k.as_str().unwrap();
        let required = v["required"].as_bool().unwrap_or(false);
        let fixed = [
            "action",
            "candidate-tag",
            "release-tag",
            "spl-asdlc-repository",
        ]
        .contains(&k);
        assert_eq!(required, fixed, "{k}");
        if !required {
            assert!(!v["default"].is_badvalue(), "{k} has no default");
        }
    }
    assert_eq!(
        doc["on"]["workflow_call"]["inputs"]["spl-asdlc-version"]["default"].as_str(),
        Some("latest")
    );
    let outputs: Vec<&str> = doc["on"]["workflow_call"]["outputs"]
        .as_hash()
        .unwrap()
        .keys()
        .filter_map(|k| k.as_str())
        .collect();
    assert_eq!(
        outputs,
        [
            "branch",
            "tag",
            "version",
            "round",
            "class",
            "class-reason",
            "previous-tag",
            "dry-run"
        ]
    );
}

#[test]
fn every_push_is_made_with_the_app_token_and_nothing_dispatches_a_workflow() {
    let doc = workflow(CUT);
    let steps =
        crate::harness::after_scratch(doc["jobs"]["cut"]["steps"].as_vec().unwrap().clone());
    assert_eq!(steps[0]["id"].as_str(), Some("app-token"));
    assert!(
        steps[0]["uses"]
            .as_str()
            .unwrap()
            .starts_with("actions/create-github-app-token@")
    );
    assert_eq!(
        steps[0]["with"]["app-id"].as_str(),
        Some("${{ secrets.SPL_ASDLC_APP_ID }}")
    );
    assert!(
        steps[1]["uses"]
            .as_str()
            .unwrap()
            .starts_with("actions/checkout@")
    );
    assert_eq!(
        steps[1]["with"]["token"].as_str(),
        Some("${{ steps.app-token.outputs.token }}")
    );
    assert_eq!(
        steps[1]["with"]["ref"].as_str(),
        Some("${{ inputs.default-branch }}")
    );
    // The binary is downloaded with the App's token too: one scoped to the
    // method's repository, which may be private, else this repository's.
    assert_eq!(
        step(&doc, "cut", "binary")["env"]["GH_TOKEN"].as_str(),
        Some("${{ steps.method-token.outputs.token || steps.app-token.outputs.token }}")
    );
    let method = step(&doc, "cut", "method-token");
    assert_eq!(
        method["with"]["repositories"].as_str(),
        Some("${{ steps.method-repo.outputs.name }}")
    );
    assert_eq!(method["continue-on-error"].as_bool(), Some(true));
    let text = std::fs::read_to_string(crate::harness::root().join(CUT)).unwrap();
    let code = || text.lines().filter(|l| !l.trim_start().starts_with('#'));
    for forbidden in ["dispatches", "GITHUB_TOKEN }}", "github.token"] {
        let hits: Vec<&str> = code().filter(|l| l.contains(forbidden)).collect();
        assert!(hits.is_empty(), "{forbidden}: {hits:?}");
    }
    // `gh workflow run` only inside a message (a quoted string) that says
    // how to dispatch the cut, never called.
    let called: Vec<&str> = code()
        .filter(|l| {
            l.match_indices("workflow run")
                .any(|(i, _)| l[..i].matches('"').count() % 2 == 0)
        })
        .collect();
    assert!(called.is_empty(), "{called:?}");
}

#[test]
fn the_cut_waits_for_no_other_workflow() {
    let doc = workflow(CUT);
    let ids: Vec<String> = doc["jobs"]["cut"]["steps"]
        .as_vec()
        .unwrap()
        .iter()
        .filter_map(|s| s["id"].as_str().map(str::to_string))
        .collect();
    assert_eq!(
        ids,
        [
            "app-token",
            "cycle",
            "pick",
            "method-repo",
            "method-token",
            "binary",
            "open",
            "version",
            "candidate",
            "tag"
        ]
    );
    // No step reads another workflow's runs, and none waits: `gh run` only
    // in a message that says how to follow the gate.
    for (_, s) in crate::harness::steps(&doc) {
        if let Some(body) = s["run"].as_str() {
            for line in body.lines().map(str::trim) {
                assert!(
                    !line.contains("gh run ") || line.starts_with("echo "),
                    "{line}"
                );
            }
            assert!(!body.contains("sleep"), "{body}");
        }
    }
    assert!(doc["jobs"]["cut"]["env"]["AUTOMATIC"].is_badvalue());
    assert_eq!(
        step(&doc, "cut", "cycle")["env"]["DISPATCHED_REF"].as_str(),
        Some("${{ github.ref_name }}")
    );
    // Each step goes on only on its predecessor's word: `open` prepares
    // with the binary it fetched, `candidate` reads the committed version.
    assert_eq!(
        step(&doc, "cut", "binary")["if"].as_str(),
        Some(
            "(inputs.action == 'open' && steps.cycle.outputs.proceed == 'true') || steps.pick.outputs.proceed == 'true'"
        )
    );
    assert_eq!(
        step(&doc, "cut", "open")["if"].as_str(),
        Some("steps.binary.outputs.bin != ''")
    );
    assert_eq!(
        step(&doc, "cut", "version")["if"].as_str(),
        Some("inputs.action == 'candidate' && steps.cycle.outputs.proceed == 'true'")
    );
    assert_eq!(
        step(&doc, "cut", "pick")["if"].as_str(),
        Some("inputs.action == 'patch' && steps.cycle.outputs.proceed == 'true'")
    );
    assert_eq!(
        step(&doc, "cut", "candidate")["if"].as_str(),
        Some("steps.open.outputs.proceed == 'true' || steps.version.outputs.proceed == 'true'")
    );
}

#[test]
fn a_dry_run_creates_and_pushes_nothing() {
    let doc = workflow(CUT);
    assert_eq!(
        step(&doc, "cut", "tag")["if"].as_str(),
        Some("!inputs.dry-run && steps.candidate.outputs.proceed == 'true'")
    );
    let outputs = &doc["jobs"]["cut"]["outputs"];
    for key in ["branch", "tag"] {
        assert_eq!(
            outputs[key].as_str(),
            Some(format!("${{{{ steps.tag.outputs.{key} }}}}").as_str())
        );
    }
    for (key, source) in [
        (
            "version",
            "steps.open.outputs.version || steps.version.outputs.version",
        ),
        ("round", "steps.candidate.outputs.round"),
        ("class", "steps.candidate.outputs.class"),
        ("class-reason", "steps.candidate.outputs.class-reason"),
        ("previous-tag", "steps.candidate.outputs.previous-tag"),
    ] {
        assert_eq!(
            outputs[key].as_str(),
            Some(
                format!("${{{{ inputs.dry-run && ({source}) || steps.tag.outputs.{key} }}}}")
                    .as_str()
            )
        );
    }
    let (repo, _o) = delta("docs/a.md");
    let r = compute(&repo, &[("DRY_RUN", "true")]);
    ok(&r);
    for line in [
        "Candidate: acme-v1.1.0-rc.1",
        "Branch:    ",
        "Commit:    ",
        "Class:     routine",
        "Surfaces:  none",
    ] {
        assert!(r.log.contains(line), "{line}: {}", r.log);
    }
    assert!(r.log.contains("(dry run: nothing tagged, nothing pushed)"));
    assert!(repo.git(&["tag", "--list", "acme-v1.1.0-rc.1"]).is_empty());
}

#[test]
fn the_summary_names_the_configured_gate_unless_the_caller_names_one() {
    let doc = workflow(CUT);
    let inputs = &doc["on"]["workflow_call"]["inputs"];
    assert_eq!(inputs["gate-workflow"]["default"].as_str(), Some(""));
    assert_eq!(
        step(&doc, "cut", "Summary")["env"]["CONFIG_FILE"].as_str(),
        Some("${{ inputs.config-file }}")
    );
    let repo = Repo::new();
    repo.write(
        ".spl-asdlc/config.toml",
        "[release]\ngate_workflow = \"pre-release-qa.yml\"\n",
    );
    repo.commit("chore: configure the gate");
    let stubs = Scratch::new("cut-summary");
    let out = stubs.0.join("summary");
    let out = out.to_str().unwrap().to_string();
    let line = |gate: &str, config: &str| {
        let r = exec(
            "cut",
            "Summary",
            &repo,
            &stubs.0,
            &[
                ("GITHUB_STEP_SUMMARY", &out),
                ("PUSHED", "acme-v1.2.0-rc.1"),
                ("TAG", "acme-v1.2.0-rc.1"),
                ("BRANCH", "release/2026-10-01-10-00-utc"),
                ("VERSION", "1.2.0"),
                ("ROUND", "1"),
                ("CLASS_OUT", "routine"),
                ("CLASS_REASON", "no reviewed path"),
                ("SURFACES", "none"),
                ("BASE", "acme-v1.1.0"),
                ("PREVIOUS", ""),
                ("GATE_WORKFLOW", gate),
                ("CONFIG_FILE", config),
            ],
        );
        assert_eq!(r.code, 0, "{}", r.log);
        let text = std::fs::read_to_string(&out).unwrap();
        std::fs::remove_file(&out).unwrap();
        text.lines()
            .find(|l| l.starts_with("The gate: "))
            .unwrap_or_default()
            .to_string()
    };
    // Configured, explicit, default.
    let configured = line("", ".spl-asdlc/config.toml");
    assert!(
        configured.contains("--workflow=pre-release-qa.yml "),
        "{configured}"
    );
    let explicit = line("gate.yml", ".spl-asdlc/config.toml");
    assert!(explicit.contains("--workflow=gate.yml "), "{explicit}");
    let default = line("", "ci/absent.toml");
    assert!(
        default.contains("--workflow=release-gate.yml "),
        "{default}"
    );
}

// -------------------------------------------------------------------- patch

#[test]
fn preflight_accepts_a_patch_that_names_its_version_and_its_prs() {
    ok(&preflight(&[
        ("ACTION", "patch"),
        ("FORCE_VERSION", "1.17.1"),
        ("PULLS", "12"),
    ]));
    ok(&preflight(&[
        ("ACTION", "patch"),
        ("FORCE_VERSION", "1.17.10"),
        ("PULLS", "12,7,301"),
    ]));
    ok(&preflight(&[
        ("ACTION", "patch"),
        ("FORCE_VERSION", "1.17.1"),
        ("PULLS", "12"),
        (
            "CARRY",
            "0123456789abcdef0123456789abcdef01234567,89abcdef0123456789abcdef0123456789abcdef",
        ),
    ]));
    let cases: &[(&[(&'static str, &str)], &str)] = &[
        (&[("ACTION", "patch"), ("PULLS", "12")], "names its version"),
        (
            &[
                ("ACTION", "patch"),
                ("FORCE_VERSION", "1.18.0"),
                ("PULLS", "12"),
            ],
            "Z of at least 1",
        ),
        (
            &[("ACTION", "patch"), ("FORCE_VERSION", "1.17.1")],
            "names the PRs it carries",
        ),
        (
            &[
                ("ACTION", "patch"),
                ("FORCE_VERSION", "1.17.1"),
                ("PULLS", "12, 13"),
            ],
            "names the PRs it carries",
        ),
        (
            &[
                ("ACTION", "patch"),
                ("FORCE_VERSION", "1.17.1"),
                ("PULLS", "#12"),
            ],
            "names the PRs it carries",
        ),
        (&[("PULLS", "12")], "pulls only applies to 'patch'"),
        (
            &[
                ("ACTION", "patch"),
                ("FORCE_VERSION", "1.17.1"),
                ("PULLS", "12"),
                ("CARRY", "abc123"),
            ],
            "carry names full commit SHAs",
        ),
        (
            &[("CARRY", "0123456789abcdef0123456789abcdef01234567")],
            "carry only applies to 'patch'",
        ),
        (
            &[
                ("ACTION", "candidate"),
                ("CARRY", "0123456789abcdef0123456789abcdef01234567"),
            ],
            "carry only applies to 'patch'",
        ),
        (
            &[("ACTION", "candidate"), ("FORCE_VERSION", "1.17.1")],
            "only applies to 'open' and 'patch'",
        ),
    ];
    for (extra, words) in cases {
        refused(&preflight(extra), words);
    }
}

/// A product in production at `acme-v1.0.0`, then on `main`: #11 (a squash
/// commit), #12 (a merge commit), #13 (a feature that creates `src/big.rs`)
/// and #14 (a change to `src/big.rs`, which the release in production has
/// not got). Returns the merge commits by PR number.
fn production() -> (Repo, Scratch, std::collections::BTreeMap<u64, String>) {
    let (repo, origin) = Repo::with_origin();
    repo.write(
        CONFIG,
        "schema = 1\n[product]\nname = \"acme\"\n\n[release]\nangles = []\n\n[[release.version_files]]\npath = \"VERSION\"\npattern = \"acme {version}\"\n",
    );
    repo.write("VERSION", "acme 1.0.0\n");
    repo.commit("chore(release): v1.0.0");
    repo.git(&["tag", "acme-v1.0.0"]);
    let mut merged = std::collections::BTreeMap::new();
    repo.write("src/fix.rs", "pub fn fixed() {}\n");
    merged.insert(11, repo.commit("fix: the crash on login (#11)"));
    repo.git(&["checkout", "-q", "-b", "fix-two"]);
    repo.write("src/other.rs", "pub fn other() {}\n");
    repo.commit("fix: the other bug");
    repo.git(&["checkout", "-q", "main"]);
    repo.git(&[
        "merge",
        "-q",
        "--no-ff",
        "fix-two",
        "-m",
        "Merge pull request #12 from example-org/fix-two",
    ]);
    merged.insert(12, repo.git(&["rev-parse", "HEAD"]));
    repo.write("src/big.rs", "pub fn big() {}\n");
    merged.insert(13, repo.commit("feat: the big feature (#13)"));
    repo.write("src/big.rs", "pub fn big() { todo!() }\n");
    merged.insert(14, repo.commit("fix: the big feature (#14)"));
    repo.git(&["push", "-q", "origin", "main", "--tags"]);
    let after_production = repo.git(&["rev-list", "acme-v1.0.0..main"]);
    for (number, commit) in &merged {
        assert!(
            after_production.lines().any(|line| line == commit),
            "PR #{number} commit {commit} must follow the production tag; got {after_production}"
        );
    }
    (repo, origin, merged)
}

/// A `gh` stub answering `gh api repos/example-org/acme/pulls/<n>` from the
/// PRs given (number, merged, base, merge commit).
fn gh_pulls(stubs: &Path, pulls: &[(u64, bool, &str, &str)]) {
    gh_pulls_and_commits(stubs, pulls, &[]);
}

/// `gh_pulls`, and `gh api repos/example-org/acme/commits/<sha>` answered
/// for the commits given (sha, whether GitHub verified it).
fn gh_pulls_and_commits(stubs: &Path, pulls: &[(u64, bool, &str, &str)], commits: &[(&str, bool)]) {
    let mut cases = String::new();
    for (n, merged, base, sha) in pulls {
        let file = stubs.join(format!("pull-{n}.json"));
        std::fs::write(
            &file,
            format!(r#"{{"number":{n},"merged":{merged},"base":{{"ref":"{base}"}},"merge_commit_sha":"{sha}"}}"#),
        )
        .unwrap();
        cases.push_str(&format!(
            "  \"api repos/example-org/acme/pulls/{n}\") cat \"{}\" ;;\n",
            file.display()
        ));
    }
    for (sha, verified) in commits {
        let file = stubs.join(format!("commit-{sha}.json"));
        let reason = if *verified { "valid" } else { "unsigned" };
        std::fs::write(
            &file,
            format!(r#"{{"sha":"{sha}","commit":{{"verification":{{"verified":{verified},"reason":"{reason}"}}}}}}"#),
        )
        .unwrap();
        cases.push_str(&format!(
            "  \"api repos/example-org/acme/commits/{sha}\") cat \"{}\" ;;\n",
            file.display()
        ));
    }
    stub(
        stubs,
        "gh",
        &format!("case \"$1 $2\" in\n{cases}  *) echo \"unexpected gh $*\" >&2; exit 1 ;;\nesac"),
    );
}

fn find_patch(repo: &Repo, version: &str) -> Ran {
    let stubs = Scratch::new("stubs");
    exec(
        "cut",
        "cycle",
        repo,
        &stubs.0,
        &[
            ("ACTION", "patch"),
            ("DISPATCHED_REF", "main"),
            ("FORCE_VERSION", version),
        ],
    )
}

fn pick(repo: &Repo, stubs: &Path, pulls: &str) -> Ran {
    pick_carrying(repo, stubs, pulls, "")
}

fn pick_carrying(repo: &Repo, stubs: &Path, pulls: &str, carry: &str) -> Ran {
    exec(
        "cut",
        "pick",
        repo,
        stubs,
        &[
            ("ACTION", "patch"),
            ("PULLS", pulls),
            ("CARRY", carry),
            ("PRODUCTION", "acme-v1.0.0"),
            ("APP_SLUG", "example-app"),
            ("GH_TOKEN", "a-token"),
        ],
    )
}

#[test]
fn a_patch_starts_from_the_tag_in_production_beside_a_cycle_in_flight() {
    let (repo, _origin, _merged) = production();
    // A normal cycle is in flight: the patch leaves it alone.
    repo.git(&[
        "push",
        "-q",
        "origin",
        "main:refs/heads/release/2026-10-01-08-30-utc",
    ]);
    let r = find_patch(&repo, "1.0.1");
    ok(&r);
    assert_eq!(r.output("production").as_deref(), Some("acme-v1.0.0"));
    let branch = r.output("branch").unwrap();
    assert_ne!(branch, "release/2026-10-01-08-30-utc");
    assert_eq!(repo.git(&["rev-parse", "--abbrev-ref", "HEAD"]), branch);
    assert_eq!(
        repo.git(&["rev-parse", "HEAD"]),
        repo.git(&["rev-parse", "acme-v1.0.0^{commit}"])
    );
    // Never from main, never without the release it patches.
    let (repo, _origin, _merged) = production();
    refused(&find_patch(&repo, "1.0.2"), "No tag acme-v1.0.1");
    // One cycle per version.
    let (repo, _origin, _merged) = production();
    repo.git(&["tag", "acme-v1.0.1-rc.1", "main"]);
    refused(
        &find_patch(&repo, "1.0.1"),
        "already has a cycle (acme-v1.0.1-rc.1)",
    );
    let (repo, _origin, _merged) = production();
    repo.git(&["tag", "acme-v1.0.1", "main"]);
    refused(
        &find_patch(&repo, "1.0.1"),
        "already published (acme-v1.0.1)",
    );
}

#[test]
fn a_candidate_is_cut_on_the_cycle_it_is_dispatched_on_when_several_are_in_flight() {
    let (repo, _origin) = cycle(true);
    repo.git(&[
        "push",
        "-q",
        "origin",
        "main:refs/heads/release/2026-10-08-09-00-utc",
    ]);
    let r = find(&repo, "candidate", "release/2026-10-08-09-00-utc");
    ok(&r);
    assert_eq!(
        r.output("branch").as_deref(),
        Some("release/2026-10-08-09-00-utc")
    );
    let r = find(&repo, "candidate", BRANCH);
    ok(&r);
    assert_eq!(r.output("branch").as_deref(), Some(BRANCH));
    refused(
        &find(&repo, "candidate", "main"),
        "dispatch the cut on the one to cut, not on 'main'",
    );
}

#[test]
fn a_patch_cherry_picks_its_merged_prs_in_the_order_main_took_them() {
    let (repo, _origin, merged) = production();
    assert!(find_patch(&repo, "1.0.1").code == 0);
    let stubs = Scratch::new("stubs");
    gh_pulls(
        &stubs.0,
        &[
            (11, true, "main", &merged[&11]),
            (12, true, "main", &merged[&12]),
        ],
    );
    let r = pick(&repo, &stubs.0, "12,11");
    ok(&r);
    assert_eq!(r.output("pulls").as_deref(), Some("11,12"));
    let log = repo.git(&["log", "--format=%s", "acme-v1.0.0..HEAD"]);
    assert_eq!(
        log,
        "Merge pull request #12 from example-org/fix-two\nfix: the crash on login (#11)"
    );
    // `-x` names the commit each copy came from: the bridge maps it to its PR.
    for n in [11, 12] {
        let body = repo.git(&["log", "--format=%B", "acme-v1.0.0..HEAD"]);
        assert!(
            body.contains(&format!("(cherry picked from commit {})", merged[&n])),
            "{body}"
        );
    }
    // The merge commit is taken as the change it brought to main.
    assert_eq!(
        repo.git(&["show", "HEAD:src/other.rs"]),
        "pub fn other() {}"
    );
    assert!(repo.git(&["ls-files", "src/big.rs"]).is_empty());
    assert_eq!(
        repo.git(&["log", "-1", "--format=%cn"]),
        format!("{}[bot]", "example-app")
    );
}

#[test]
fn a_patch_refuses_a_pr_it_cannot_carry_and_pushes_nothing() {
    let other = "0123456789abcdef0123456789abcdef01234567";
    let cases: &[(u64, bool, &str, Option<&str>, &str)] = &[
        (21, false, "main", Some(other), "#21 is not merged"),
        (
            22,
            true,
            "release/x",
            Some(other),
            "#22 was merged into release/x, not main",
        ),
        (23, true, "main", Some(other), "is not on origin/main"),
        (14, true, "main", None, "#14 ("),
    ];
    for (n, merged_flag, base, sha, words) in cases {
        let (repo, origin, merged) = production();
        assert!(find_patch(&repo, "1.0.1").code == 0);
        let stubs = Scratch::new("stubs");
        let sha = sha.map(str::to_string).unwrap_or_else(|| merged[n].clone());
        gh_pulls(&stubs.0, &[(*n, *merged_flag, base, &sha)]);
        let r = pick(&repo, &stubs.0, &n.to_string());
        refused(&r, words);
        assert!(git_in(&origin.0, &["branch", "--list", "release/*"]).is_empty());
        assert_eq!(
            repo.git(&["rev-parse", "HEAD"]),
            repo.git(&["rev-parse", "acme-v1.0.0^{commit}"]),
            "a refused patch leaves the tag's commit checked out"
        );
    }
    // Already in production: the tag holds it.
    let (repo, _origin, _merged) = production();
    assert!(find_patch(&repo, "1.0.1").code == 0);
    let stubs = Scratch::new("stubs");
    let prod = repo.git(&["rev-parse", "acme-v1.0.0^{commit}"]);
    gh_pulls(&stubs.0, &[(9, true, "main", &prod)]);
    refused(
        &pick(&repo, &stubs.0, "9"),
        "#9 is already in production (acme-v1.0.0)",
    );
}

#[test]
fn a_patch_is_prepared_classed_since_production_and_pushed_with_its_first_candidate() {
    let (repo, origin, merged) = production();
    let found = find_patch(&repo, "1.0.1");
    ok(&found);
    let branch = found.output("branch").unwrap();
    let stubs = Scratch::new("stubs");
    gh_pulls(&stubs.0, &[(11, true, "main", &merged[&11])]);
    ok(&pick(&repo, &stubs.0, "11"));
    let r = open_step(
        &repo,
        &[
            ("ACTION", "patch"),
            ("BRANCH", &branch),
            ("FORCE_VERSION", "1.0.1"),
        ],
    );
    ok(&r);
    assert_eq!(r.output("version").as_deref(), Some("1.0.1"), "{}", r.log);
    assert_eq!(repo.git(&["show", "HEAD:VERSION"]), "acme 1.0.1");
    let changelog = repo.git(&["show", "HEAD:CHANGELOG.md"]);
    assert!(changelog.contains("the crash on login"), "{changelog}");
    assert!(!changelog.contains("big feature"), "{changelog}");
    let computed = compute(
        &repo,
        &[
            ("ACTION", "patch"),
            ("BRANCH", &branch),
            ("VERSION", "1.0.1"),
            ("PRODUCTION", "acme-v1.0.0"),
            ("PICKED", "11"),
        ],
    );
    ok(&computed);
    assert_eq!(computed.output("tag").as_deref(), Some("acme-v1.0.1-rc.1"));
    // The delta since the release in production, never since main.
    assert_eq!(computed.output("base").as_deref(), Some("acme-v1.0.0"));
    assert_eq!(
        computed.output("previous-tag").as_deref(),
        Some("acme-v1.0.0")
    );
    let t = trailers(&computed);
    assert!(t.contains("Release-Patch-From: acme-v1.0.0"), "{t}");
    assert!(t.contains("Release-Patch-Pulls: 11"), "{t}");
    let stubs = Scratch::new("stubs");
    let get = |k: &str| computed.output(k).unwrap_or_default();
    let r = run_owned(
        &body("cut", "tag"),
        &[
            ("PATH", path_with(&stubs.0)),
            ("ACTION", "patch".to_string()),
            ("DEFAULT_BRANCH", "main".to_string()),
            ("BRANCH", branch.clone()),
            ("VERSION", "1.0.1".to_string()),
            ("TAG", get("tag")),
            ("ROUND", get("round")),
            ("CLASS_OUT", get("class")),
            ("CLASS_REASON", get("class-reason")),
            ("PREVIOUS", get("previous-tag")),
            ("COMMIT", get("commit")),
            ("TRAILERS", trailers(&computed)),
            ("APP_SLUG", "example-app".to_string()),
        ],
        &repo.dir.0,
    );
    ok(&r);
    let head = repo.git(&["rev-parse", "HEAD"]);
    assert_eq!(git_in(&origin.0, &["rev-parse", &branch]), head);
    assert_eq!(
        git_in(&origin.0, &["rev-parse", "acme-v1.0.1-rc.1^{commit}"]),
        head
    );
    // main is untouched.
    assert_eq!(git_in(&origin.0, &["rev-parse", "main"]), merged[&14]);
}

// ------------------------------------------------------------ patch carry

/// A commit on the current branch of `repo`, authored and committed as
/// `name <email>`.
fn commit_as(repo: &Repo, name: &str, email: &str, message: &str) -> String {
    commit_by(repo, (name, email), (name, email), message)
}

/// A commit on the current branch of `repo` by `author`, committed by
/// `committer` (each a name and an address), whatever the environment says.
fn commit_by(repo: &Repo, author: (&str, &str), committer: (&str, &str), message: &str) -> String {
    repo.git(&["add", "-A"]);
    let out = std::process::Command::new("git")
        .args(["commit", "-q", "-m", message])
        .current_dir(&repo.dir.0)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", author.0)
        .env("GIT_AUTHOR_EMAIL", author.1)
        .env("GIT_COMMITTER_NAME", committer.0)
        .env("GIT_COMMITTER_EMAIL", committer.1)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    repo.git(&["rev-parse", "HEAD"])
}

/// The App's slug, its bot login and its commit address: built at run time,
/// so that no bot login nor address is written out (BR-ASDLC-001).
const APP_SLUG: &str = "example-app";

fn app() -> String {
    format!("{APP_SLUG}[bot]")
}

fn app_email() -> String {
    format!("41898282+{APP_SLUG}[bot]@{}", "users.noreply.github.com")
}

/// `production()`, then on `main` the caller's notes commit of `1.0.1`, by
/// the App, pushed: returns its sha beside the PRs' merge commits.
fn production_with_notes() -> (
    Repo,
    Scratch,
    std::collections::BTreeMap<u64, String>,
    String,
) {
    let (repo, origin, merged) = production();
    repo.write("changelog/1.0.1.json", "[{\"en\":\"It works again.\"}]\n");
    let notes = commit_as(
        &repo,
        &app(),
        &app_email(),
        "chore(changelog): the release notes of v1.0.1",
    );
    repo.git(&["push", "-q", "origin", "main"]);
    (repo, origin, merged, notes)
}

#[test]
fn a_patch_carries_the_apps_commit_after_its_prs() {
    let (repo, _origin, merged, notes) = production_with_notes();
    ok(&find_patch(&repo, "1.0.1"));
    let stubs = Scratch::new("stubs");
    gh_pulls_and_commits(
        &stubs.0,
        &[(11, true, "main", &merged[&11])],
        &[(&notes, true)],
    );
    let r = pick_carrying(&repo, &stubs.0, "11", &notes);
    ok(&r);
    assert_eq!(r.output("pulls").as_deref(), Some("11"));
    assert_eq!(r.output("carry").as_deref(), Some(notes.as_str()));
    // After the PRs, with `-x`: the bridge maps it to a commit no PR merged.
    assert_eq!(
        repo.git(&["log", "--format=%s", "acme-v1.0.0..HEAD"]),
        "chore(changelog): the release notes of v1.0.1\nfix: the crash on login (#11)"
    );
    assert!(
        repo.git(&["log", "-1", "--format=%B"])
            .contains(&format!("(cherry picked from commit {notes})")),
    );
    assert_eq!(
        repo.git(&["show", "HEAD:changelog/1.0.1.json"]),
        "[{\"en\":\"It works again.\"}]"
    );
    assert!(repo.git(&["ls-files", "src/big.rs"]).is_empty());
    // The short form of the App's address is its own too.
    let (repo, _origin, merged) = production();
    repo.write("changelog/1.0.1.json", "[]\n");
    let short = commit_as(
        &repo,
        &app(),
        &format!("{APP_SLUG}[bot]@{}", "users.noreply.github.com"),
        "chore(changelog): the release notes of v1.0.1",
    );
    repo.git(&["push", "-q", "origin", "main"]);
    ok(&find_patch(&repo, "1.0.1"));
    let stubs = Scratch::new("stubs");
    gh_pulls_and_commits(
        &stubs.0,
        &[(11, true, "main", &merged[&11])],
        &[(&short, true)],
    );
    ok(&pick_carrying(&repo, &stubs.0, "11", &short));
}

#[test]
fn an_empty_carry_carries_nothing() {
    let (repo, _origin, merged, _notes) = production_with_notes();
    ok(&find_patch(&repo, "1.0.1"));
    let stubs = Scratch::new("stubs");
    gh_pulls(&stubs.0, &[(11, true, "main", &merged[&11])]);
    let r = pick(&repo, &stubs.0, "11");
    ok(&r);
    assert_eq!(r.output("carry").as_deref(), Some(""));
    assert_eq!(
        repo.git(&["log", "--format=%s", "acme-v1.0.0..HEAD"]),
        "fix: the crash on login (#11)"
    );
}

/// Picks `carry` on a patch of `1.0.1` carrying #11, expects the refusal
/// `words`, and that nothing was pushed nor left picked.
fn carry_refused(
    repo: &Repo,
    origin: &Scratch,
    merged: &std::collections::BTreeMap<u64, String>,
    carry: &str,
    words: &str,
) {
    ok(&find_patch(repo, "1.0.1"));
    let stubs = Scratch::new("stubs");
    // GitHub verified it: each case refuses it for its own reason.
    gh_pulls_and_commits(
        &stubs.0,
        &[(11, true, "main", &merged[&11])],
        &[(carry, true)],
    );
    refused(&pick_carrying(repo, &stubs.0, "11", carry), words);
    assert!(git_in(&origin.0, &["branch", "--list", "release/*"]).is_empty());
    assert!(repo.git(&["status", "--porcelain"]).is_empty());
}

#[test]
fn a_patch_refuses_a_commit_not_by_the_app() {
    let (app, app_email) = (app(), app_email());
    let someone = format!("someone@{}", "example.org");
    let github = format!("noreply@{}", "github.com");
    let cases = [
        (("someone", someone.as_str()), ("someone", someone.as_str())),
        (
            (app.as_str(), someone.as_str()),
            (app.as_str(), someone.as_str()),
        ),
        // Authored by the App, committed by another hand (a PR's squash).
        (
            (app.as_str(), app_email.as_str()),
            ("GitHub", github.as_str()),
        ),
    ];
    for (author, committer) in cases {
        let (repo, origin, merged) = production();
        repo.write("changelog/1.0.1.json", "[]\n");
        let sha = commit_by(&repo, author, committer, "chore(changelog): notes");
        repo.git(&["push", "-q", "origin", "main"]);
        carry_refused(&repo, &origin, &merged, &sha, &format!("not {app}"));
    }
}

/// release_cut: a carry commit whose author and committer forge the App
/// identity but whose GitHub verification is unverified is refused, nothing
/// pushed (ASDLC-CZBU). Author and committer are text anyone writes; only
/// GitHub's verification proves the App wrote it. A commit GitHub cannot be
/// asked about is refused too.
#[test]
fn a_patch_refuses_a_carried_commit_that_forges_the_apps_identity_unverified() {
    for verified in [Some(false), None] {
        let (repo, origin, merged, forged) = production_with_notes();
        ok(&find_patch(&repo, "1.0.1"));
        let stubs = Scratch::new("stubs");
        let commits: Vec<(&str, bool)> =
            verified.map(|v| (forged.as_str(), v)).into_iter().collect();
        gh_pulls_and_commits(&stubs.0, &[(11, true, "main", &merged[&11])], &commits);
        let r = pick_carrying(&repo, &stubs.0, "11", &forged);
        match verified {
            Some(_) => refused(&r, "is not verified by GitHub (unsigned)"),
            None => refused(&r, "Could not read the commit"),
        }
        assert!(git_in(&origin.0, &["branch", "--list", "release/*"]).is_empty());
        assert!(repo.git(&["status", "--porcelain"]).is_empty());
        assert!(
            !repo
                .git(&["log", "--format=%B", "acme-v1.0.0..HEAD"])
                .contains(&forged),
            "the forged commit is not carried"
        );
    }
}

#[test]
fn a_patch_refuses_a_commit_not_on_the_default_branch() {
    let (repo, origin, merged) = production();
    repo.git(&["checkout", "-q", "-b", "elsewhere"]);
    repo.write("changelog/1.0.1.json", "[]\n");
    let sha = commit_as(&repo, &app(), &app_email(), "chore(changelog): notes");
    repo.git(&["push", "-q", "origin", "elsewhere"]);
    repo.git(&["checkout", "-q", "main"]);
    carry_refused(&repo, &origin, &merged, &sha, "is not on origin/main");
    // Nor one no one has.
    let (repo, origin, merged) = production();
    carry_refused(
        &repo,
        &origin,
        &merged,
        "0123456789abcdef0123456789abcdef01234567",
        "is not on origin/main",
    );
    // Nor one already in production.
    let (repo, origin, merged) = production();
    let prod = repo.git(&["rev-parse", "acme-v1.0.0^{commit}"]);
    carry_refused(&repo, &origin, &merged, &prod, "already in production");
}

#[test]
fn a_carried_commit_that_does_not_apply_refuses_the_patch() {
    // The App's commit changes `src/big.rs`, which neither the release in
    // production nor #11 has.
    let (repo, origin, merged) = production();
    repo.write("src/big.rs", "pub fn big() { unimplemented!() }\n");
    let sha = commit_as(&repo, &app(), &app_email(), "chore: touch big");
    repo.git(&["push", "-q", "origin", "main"]);
    carry_refused(&repo, &origin, &merged, &sha, "does not apply on the patch");
    assert_eq!(
        repo.git(&["log", "--format=%s", "acme-v1.0.0..HEAD"]),
        "fix: the crash on login (#11)",
        "the refusal leaves the PRs picked, nothing more"
    );
}

#[test]
fn the_patch_tag_records_its_carried_commits() {
    let (repo, _origin, merged, notes) = production_with_notes();
    let found = find_patch(&repo, "1.0.1");
    ok(&found);
    let branch = found.output("branch").unwrap();
    let stubs = Scratch::new("stubs");
    gh_pulls_and_commits(
        &stubs.0,
        &[(11, true, "main", &merged[&11])],
        &[(&notes, true)],
    );
    ok(&pick_carrying(&repo, &stubs.0, "11", &notes));
    let patch = |carried: &str| {
        compute(
            &repo,
            &[
                ("ACTION", "patch"),
                ("BRANCH", &branch),
                ("VERSION", "1.0.1"),
                ("PRODUCTION", "acme-v1.0.0"),
                ("PICKED", "11"),
                ("CARRIED", carried),
            ],
        )
    };
    let r = patch(&notes);
    ok(&r);
    let t = trailers(&r);
    assert!(t.contains(&format!("Release-Patch-Carry: {notes}")), "{t}");
    assert!(t.contains("Release-Patch-Pulls: 11"), "{t}");
    let r = patch("");
    ok(&r);
    assert!(
        !trailers(&r).contains("Release-Patch-Carry"),
        "{}",
        trailers(&r)
    );
}
