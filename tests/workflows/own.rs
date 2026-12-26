//! This repository's own CI: every file of `.github/workflows/` that is not
//! one of the product's `asdlc-*` workflows. This repository runs its own
//! method at a published, pinned version (BR-ASDLC-023): every call to a
//! method unit (an `asdlc-*` workflow, an action of `actions/`) names this
//! product's repository at one minor line `@v<X.Y>`, never this commit; its
//! own units (binaries.yml) are called from this commit (`./`). The callers
//! are checked as the examples are (`examples.rs`): only declared inputs and
//! secrets, every required one, the permissions the called jobs ask for,
//! pins. Then what holds for this repository only: the PRs to `main` and to
//! a release branch, and a publication that builds the binaries.

use std::collections::BTreeSet;
use std::path::Path;

use regex::Regex;
use yaml_rust2::Yaml;

use crate::examples::{
    NOT_A_DRAFT, check_called_actions, check_called_workflows, check_no_job_runs_on_a_draft,
    check_permissions, check_pins, check_the_edit_workflow, check_the_method_checks, jobs, keys,
};
use crate::harness::{own_workflows, relative, root, workflow};

/// The runner of a job of this repository: the repository variable, a JSON
/// string or array.
const RUNS_ON: &str = r#"${{ fromJSON(vars.SPL_ASDLC_RUNS_ON || '"ubuntu-latest"') }}"#;

/// The same variable passed to a reusable workflow, which takes a label or a
/// JSON array: a JSON string is decoded to its label.
const RUNS_ON_INPUT: &str = r#"${{ startsWith(vars.SPL_ASDLC_RUNS_ON, '"') && fromJSON(vars.SPL_ASDLC_RUNS_ON) || vars.SPL_ASDLC_RUNS_ON || 'ubuntu-latest' }}"#;

/// A job of `pr.yml`: the repository variable, except on a PR from a fork,
/// which always runs on GitHub's hosted runner (ASDLC-3RQQ).
const RUNS_ON_PR: &str = r#"${{ fromJSON(github.event.pull_request.head.repo.full_name == github.repository && vars.SPL_ASDLC_RUNS_ON || '"ubuntu-latest"') }}"#;

/// The same, passed to a reusable workflow.
const RUNS_ON_PR_INPUT: &str = r#"${{ github.event.pull_request.head.repo.full_name != github.repository && 'ubuntu-latest' || startsWith(vars.SPL_ASDLC_RUNS_ON, '"') && fromJSON(vars.SPL_ASDLC_RUNS_ON) || vars.SPL_ASDLC_RUNS_ON || 'ubuntu-latest' }}"#;

fn own(name: &str) -> Yaml {
    workflow(&format!(".github/workflows/{name}"))
}

/// A method unit at an exact release, `<owner>/spl-asdlc/<path>@v<X.Y.Z>`, or
/// one of this repository's own units of this commit, `./<path>` ->
/// `<path>`, refusing any other reference (BR-ASDLC-023). A pinned unit is
/// checked against this commit's copy, which carries the same inputs or
/// more.
fn local(uses: &str, what: &str) -> String {
    let pinned = Regex::new(
        r"^[A-Za-z0-9-]+/spl-asdlc/(\.github/workflows/asdlc-[a-z-]+\.yml|actions/[a-z-]+)@v[0-9]+\.[0-9]+\.[0-9]+$",
    )
    .unwrap();
    let own = Regex::new(r"^\./(\.github/workflows/[a-z-]+\.yml)$").unwrap();
    let path = match (pinned.captures(uses), own.captures(uses)) {
        (Some(caps), _) => caps[1].to_string(),
        (None, Some(caps)) if !caps[1].contains("/asdlc-") => caps[1].to_string(),
        _ => panic!(
            "{what}: `{uses}` is neither a method unit at an exact release (<owner>/spl-asdlc/<path>@v<X.Y.Z>) nor one of this repository's own workflows (./<path>)"
        ),
    };
    assert!(root().join(&path).exists(), "{what}: {path} does not exist");
    path
}

fn ours(uses: &str) -> bool {
    uses.starts_with("./")
        || Regex::new(r"^[A-Za-z0-9-]+/spl-asdlc/")
            .unwrap()
            .is_match(uses)
}

/// Every `uses:` of this repository's workflows that names a method unit.
fn method_calls() -> Vec<(String, String)> {
    let re =
        Regex::new(r"uses:\s*(\S*spl-asdlc/\S+|\./\.github/workflows/asdlc-\S+|\./actions/\S+)")
            .unwrap();
    let mut out = Vec::new();
    for f in own_workflows() {
        let text = std::fs::read_to_string(&f).unwrap();
        for c in re.captures_iter(&text) {
            out.push((relative(&f), c[1].to_string()));
        }
    }
    out
}

fn strings(y: &Yaml) -> Vec<&str> {
    y.as_vec()
        .unwrap_or_else(|| panic!("not a list: {y:?}"))
        .iter()
        .filter_map(Yaml::as_str)
        .collect()
}

fn needs(job: &Yaml) -> BTreeSet<String> {
    match job["needs"].as_str() {
        Some(one) => BTreeSet::from([one.to_string()]),
        None => job["needs"]
            .as_vec()
            .into_iter()
            .flatten()
            .filter_map(Yaml::as_str)
            .map(str::to_string)
            .collect(),
    }
}

#[test]
fn this_repositorys_workflows_are_its_callers_and_binaries() {
    let names: BTreeSet<String> = own_workflows()
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
        .collect();
    let want: BTreeSet<String> = [
        "binaries.yml",
        "pr-edit.yml",
        "pr.yml",
        "release-cut.yml",
        "release-gate-auto-rerun.yml",
        "release-gate.yml",
        "release-publish.yml",
        "staging.yml",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    assert_eq!(names, want);
    for f in own_workflows() {
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(
            !text.contains("secrets: inherit"),
            "{}: secrets: inherit (REQ-CI-002)",
            relative(&f)
        );
    }
}

/// BR-ASDLC-023: this repository runs its own method, at a published,
/// pinned version: a configuration the bridge reads, the process page copied
/// as in any project, and every method unit called at one minor line, never
/// this commit, so that a change to the method never checks itself.
#[test]
fn this_repository_runs_the_method_at_one_pinned_line() {
    assert!(root().join(".spl-asdlc/config.toml").is_file());
    assert!(root().join(".spl-asdlc/process.md").is_file());
    let calls = method_calls();
    assert!(!calls.is_empty());
    let line = Regex::new(r"@(v[0-9]+\.[0-9]+\.[0-9]+)$").unwrap();
    let lines: BTreeSet<String> = calls
        .iter()
        .map(|(f, uses)| {
            line.captures(uses).unwrap_or_else(|| {
                panic!("{f}: `{uses}` is not pinned at a minor line (BR-ASDLC-023)")
            })[1]
                .to_string()
        })
        .collect();
    assert_eq!(lines.len(), 1, "one pinned line for every call: {lines:?}");
    // The cut runs the published binary of the same line.
    let cut = own("release-cut.yml");
    let with = &cut["jobs"]["release"]["with"];
    assert_eq!(
        with["spl-asdlc-version"].as_str(),
        lines.iter().next().map(String::as_str)
    );
    // The tags this repository has always had.
    assert_eq!(with["release-tag"].as_str(), Some("v{version}"));
    assert_eq!(with["candidate-tag"].as_str(), Some("v{version}-rc.{rc}"));
}

#[test]
fn every_call_is_to_this_commit_with_declared_inputs_and_secrets() {
    let files = own_workflows();
    check_called_workflows(&files, local);
    check_called_actions(&files, ours, local);
}

#[test]
fn every_caller_grants_what_its_called_jobs_ask_for() {
    check_permissions(&own_workflows(), local);
}

#[test]
fn every_other_action_is_pinned_as_the_product_pins_it() {
    check_pins(&own_workflows(), ours);
}

#[test]
fn every_job_runs_on_the_repositorys_runner() {
    for f in own_workflows() {
        if relative(&f).ends_with("/binaries.yml") {
            // One runner per target, by design.
            continue;
        }
        // A PR, from a fork too, is the one trigger code from outside can fire.
        let (runs_on, runs_on_input) =
            if relative(&f).ends_with("/pr.yml") || relative(&f).ends_with("/pr-edit.yml") {
                (RUNS_ON_PR, RUNS_ON_PR_INPUT)
            } else {
                (RUNS_ON, RUNS_ON_INPUT)
            };
        for (id, job) in jobs(&crate::harness::load(&f)) {
            let what = format!("{} job {id}", relative(&f));
            if relative(&f).ends_with("/pr.yml") && id == "portable-test" {
                assert_eq!(job["runs-on"].as_str(), Some("${{ matrix.os }}"), "{what}");
                continue;
            }
            if job["uses"].is_badvalue() {
                assert_eq!(job["runs-on"].as_str(), Some(runs_on), "{what}");
            } else if let Some(given) = job["with"]["runs-on"].as_str() {
                assert_eq!(given, runs_on_input, "{what}");
            }
        }
    }
    // The call whose job runs on the project's runner takes it.
    assert_eq!(
        own("pr.yml")["jobs"]["guards"]["with"]["runs-on"].as_str(),
        Some(RUNS_ON_PR_INPUT),
        "pr.yml job guards"
    );
    assert_eq!(
        own("pr-edit.yml")["jobs"]["title"]["with"]["runs-on"].as_str(),
        Some(RUNS_ON_PR_INPUT),
        "pr-edit.yml job title"
    );
}

// ---- pr.yml ----

#[test]
fn the_pr_workflow_is_unfiltered_runs_on_prs_only_and_aggregates_every_job() {
    let pr = own("pr.yml");
    assert_eq!(
        keys(&pr["on"]),
        BTreeSet::from(["pull_request".to_string()]),
        "no push run on main: the PR ran on its merge commit"
    );
    let trigger = &pr["on"]["pull_request"];
    assert!(trigger["paths"].is_badvalue() && trigger["paths-ignore"].is_badvalue());
    assert_eq!(
        strings(&trigger["branches"]),
        ["main", "release/**"],
        "GitHub Flow: every PR targets main (REQ-CI-022)"
    );
    assert!(
        strings(&trigger["types"]).contains(&"ready_for_review"),
        "a PR marked ready runs the jobs a draft does not run, required-check included"
    );
    assert!(
        pr["concurrency"]["group"]
            .as_str()
            .unwrap()
            .contains("github.event.pull_request.draft"),
        "REQ-CI-023"
    );

    check_no_job_runs_on_a_draft(&pr, "pr.yml");
    // The method's checks at the pinned line (BR-ASDLC-023).
    let checks = pr["jobs"]["guards"]["uses"].as_str().unwrap();
    assert_eq!(
        local(checks, "pr.yml"),
        ".github/workflows/asdlc-pr-checks.yml"
    );
    assert!(
        !checks.starts_with("./"),
        "pr.yml: the checks are the pinned version's"
    );
    check_the_method_checks(&pr, checks, "pr.yml");
    // An edit is checked by pr-edit.yml, at the same line.
    let edit = own("pr-edit.yml");
    let edit_uses = edit["jobs"]["title"]["uses"].as_str().unwrap();
    assert_eq!(
        local(edit_uses, "pr-edit.yml"),
        ".github/workflows/asdlc-pr-edit.yml"
    );
    check_the_edit_workflow(&edit, &pr, edit_uses, "pr-edit.yml");

    let aggregator = &pr["jobs"]["required-check"];
    assert_eq!(aggregator["name"].as_str(), Some("required-check"));
    let others: BTreeSet<String> = jobs(&pr)
        .into_iter()
        .map(|(id, _)| id)
        .filter(|id| id != "required-check")
        .collect();
    assert_eq!(
        needs(aggregator),
        others,
        "every job is a need of required-check (REQ-CI-025)"
    );
    let steps = aggregator["steps"].as_vec().unwrap();
    // The scratch step, then the action of the pinned line: nothing to
    // check out (BR-ASDLC-023).
    assert_eq!(steps.len(), 2);
    let step = steps.last().unwrap();
    assert_eq!(
        local(step["uses"].as_str().unwrap(), "pr.yml required-check"),
        "actions/required-check"
    );
    assert_eq!(step["with"]["needs"].as_str(), Some("${{ toJSON(needs) }}"));
    // Exactly the jobs an `if:` may skip on a PR that is not a draft.
    let may_skip: BTreeSet<String> = step["with"]["may-skip"]
        .as_str()
        .unwrap()
        .split(',')
        .map(|s| s.trim().to_string())
        .collect();
    let gated: BTreeSet<String> = jobs(&pr)
        .into_iter()
        .filter(|(id, job)| id != "required-check" && job["if"].as_str() != Some(NOT_A_DRAFT))
        .map(|(id, _)| id)
        .collect();
    assert_eq!(may_skip, gated);
    assert_eq!(
        may_skip,
        BTreeSet::from([
            "fmt".into(),
            "clippy".into(),
            "test".into(),
            "advisories".into(),
            "portable-test".into(),
        ])
    );
    for id in ["fmt", "clippy", "test", "advisories", "portable-test"] {
        assert_eq!(
            needs(&pr["jobs"][id]),
            BTreeSet::from(["guards".into()]),
            "{id}"
        );
    }
    // Rule zero runs on every PR but a draft, whatever guards says.
    let rule_zero = &pr["jobs"]["rule-zero"];
    assert_eq!(rule_zero["if"].as_str(), Some(NOT_A_DRAFT));
    assert!(rule_zero["needs"].is_badvalue());
}

#[test]
fn a_pr_check_runs_cargo_deny_check_advisories_on_cargo_lock_and_fails_on_an_advisory_without_an_explicit_reasoned_ignore()
 {
    // ASDLC-47B8: the job runs the audit on the locked dependency tree.
    let pr = own("pr.yml");
    let job = &pr["jobs"]["advisories"];
    let runs: Vec<&str> = job["steps"]
        .as_vec()
        .expect("pr.yml has a job `advisories`")
        .iter()
        .filter_map(|s| s["run"].as_str())
        .collect();
    assert!(
        runs.contains(&"cargo deny --locked check advisories"),
        "pr.yml job advisories: {runs:?}"
    );
    assert!(
        job["continue-on-error"].is_badvalue(),
        "an advisory fails the job"
    );
    assert!(
        needs(&pr["jobs"]["required-check"]).contains("advisories"),
        "the audit is part of the required check"
    );

    // The only way past an advisory is an ignore that gives its reason; a
    // bare id, or an advisory level lowered to a warning, is refused.
    let text = std::fs::read_to_string(root().join("deny.toml")).unwrap();
    let deny: toml::Table = toml::from_str(&text).unwrap();
    let advisories = deny["advisories"]
        .as_table()
        .expect("deny.toml [advisories]");
    for key in ["vulnerability", "unsound", "notice", "severity-threshold"] {
        assert!(
            !advisories.contains_key(key),
            "deny.toml: `{key}` would let an advisory through without an ignore"
        );
    }
    let advisory = Regex::new(r"^RUSTSEC-[0-9]{4}-[0-9]{4}$").unwrap();
    for entry in advisories
        .get("ignore")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
    {
        let entry = entry
            .as_table()
            .unwrap_or_else(|| panic!("deny.toml: ignore `{entry}` gives no reason"));
        let id = entry.get("id").and_then(|v| v.as_str()).unwrap_or("");
        assert!(
            advisory.is_match(id),
            "deny.toml: ignore {entry:?} names no advisory"
        );
        let reason = entry.get("reason").and_then(|v| v.as_str()).unwrap_or("");
        assert!(
            !reason.trim().is_empty(),
            "deny.toml: ignore {id} gives no reason"
        );
    }
}

/// Every file of the working tree but the build output and the VCS.
fn tree(base: &Path, dir: &Path, out: &mut Vec<String>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if matches!(name.as_str(), "target" | ".git" | ".claude") {
                continue;
            }
            tree(base, &p, out);
        } else {
            out.push(spl_asdlc::method::glob::repo_path(
                p.strip_prefix(base).unwrap(),
            ));
        }
    }
}

#[test]
fn no_file_a_test_reads_is_prose() {
    // The tests read docs/reference/, .spl-asdlc/business-rules/, docs/setup/templates/
    // and docs/setup/examples/, and rule zero reads every file: a docs-only PR
    // runs the suite. Only the licence text skips it.
    let pr = own("pr.yml");
    let prose = pr["jobs"]["guards"]["with"]["prose-regex"]
        .as_str()
        .unwrap();
    let re = Regex::new(prose).unwrap();
    let mut files = Vec::new();
    tree(&root(), &root(), &mut files);
    let matched: Vec<&String> = files.iter().filter(|f| re.is_match(f)).collect();
    assert_eq!(matched, ["LICENSE"], "{prose}");
    for read in [
        "docs/reference/08-configuration.md",
        ".spl-asdlc/business-rules/BR-ASDLC-001.md",
        "docs/setup/templates/config.toml",
        "docs/setup/examples/pr.yml",
        "README.md",
    ] {
        assert!(!re.is_match(read), "{read} is read by a test");
    }
}

// ---- the title check, a step of pr.yml's guards ----

#[test]
fn the_title_check_allows_the_changelog_types() {
    let pr = own("pr.yml");
    let allowed: BTreeSet<String> = pr["jobs"]["guards"]["with"]["allowed-types"]
        .as_str()
        .unwrap()
        .split(',')
        .map(|t| t.trim().to_string())
        .collect();
    // The types the cut's CHANGELOG sorts (REQ-CI-016): this repository
    // keeps the default sections.
    let sections: BTreeSet<String> = spl_asdlc::config::default_changelog_sections()
        .into_iter()
        .map(|s| s.kind)
        .collect();
    assert_eq!(allowed, sections, "REQ-CI-016");
}

// ---- the releases of spl-asdlc itself ----

#[test]
fn the_publication_builds_the_binaries_of_the_published_release_without_moving_alias_tags() {
    let publish = own("release-publish.yml");
    assert_eq!(
        keys(&publish["on"]),
        BTreeSet::from(["release".to_string(), "workflow_dispatch".to_string()])
    );
    assert_eq!(strings(&publish["on"]["release"]["types"]), ["published"]);
    let all = jobs(&publish);
    assert_eq!(
        all.iter()
            .map(|(id, _)| id.clone())
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([
            "binaries".to_string(),
            "crates-io".to_string(),
            "verify".to_string(),
            "close".to_string()
        ]),
        "the method's two stages around this repository's publication"
    );
    assert_eq!(
        needs(&publish["jobs"]["binaries"]),
        BTreeSet::from(["verify".to_string()])
    );
    // The crate is published once the binaries are built and tested, from
    // the environment that holds the token, which only its publish step
    // sees; the job writes nothing on GitHub.
    let crate_job = &publish["jobs"]["crates-io"];
    assert_eq!(needs(crate_job), BTreeSet::from(["binaries".to_string()]));
    assert_eq!(
        needs(&publish["jobs"]["close"]),
        BTreeSet::from([
            "binaries".to_string(),
            "crates-io".to_string(),
            "verify".to_string(),
        ]),
        "the close job waits only for jobs that exist in this workflow"
    );
    assert_eq!(crate_job["environment"].as_str(), Some("crates-io"));
    assert_eq!(
        keys(&crate_job["permissions"]),
        BTreeSet::from(["contents".to_string()])
    );
    assert_eq!(crate_job["permissions"]["contents"].as_str(), Some("read"));
    assert_eq!(
        crate_job["env"]["TAG"].as_str(),
        Some("${{ github.event.release.tag_name || inputs.release-tag }}")
    );
    let text = std::fs::read_to_string(
        crate::harness::root().join(".github/workflows/release-publish.yml"),
    )
    .unwrap();
    assert_eq!(text.matches("secrets.CARGO_REGISTRY_TOKEN").count(), 1);
    let publish_step = crate::harness::step(&publish, "crates-io", "Publish");
    assert_eq!(
        publish_step["env"]["CARGO_REGISTRY_TOKEN"].as_str(),
        Some("${{ secrets.CARGO_REGISTRY_TOKEN }}")
    );
    assert_eq!(
        publish_step["if"].as_str(),
        Some("steps.version.outputs.publish == 'true'")
    );
    assert!(crate::harness::run_body(&publish_step).contains("cargo publish --locked"));
    let call = &publish["jobs"]["binaries"];
    assert_eq!(
        call["uses"].as_str(),
        Some("./.github/workflows/binaries.yml")
    );
    assert_eq!(
        call["with"]["tag"].as_str(),
        Some("${{ github.event.release.tag_name || inputs.release-tag }}")
    );
    // What binaries.yml's attach job asks for: attach, and attest
    // (ASDLC-9FEC).
    assert_eq!(keys(&call["permissions"]), attach_grants());
    for grant in attach_grants() {
        assert_eq!(call["permissions"][grant.as_str()].as_str(), Some("write"));
    }
}

/// The grants of binaries.yml's attach job, which attaches the archives and
/// attests them: its callers grant them too.
fn attach_grants() -> BTreeSet<String> {
    ["attestations", "contents", "id-token"]
        .map(str::to_string)
        .into()
}

#[test]
fn the_binaries_are_built_by_the_gate_and_the_publication_only() {
    let binaries = own("binaries.yml");
    // No tag push: the release tag would start a second, duplicate
    // build of every target, macOS included.
    assert!(
        binaries["on"]["push"].is_badvalue(),
        "binaries.yml has a push trigger"
    );
    assert_eq!(
        keys(&binaries["on"]),
        BTreeSet::from(["workflow_call".to_string(), "workflow_dispatch".to_string()])
    );
    for trigger in ["workflow_call", "workflow_dispatch"] {
        assert_eq!(
            binaries["on"][trigger]["inputs"]["tag"]["required"].as_bool(),
            Some(true),
            "{trigger}"
        );
    }
    // The writes are the release job's: attach, and attest (ASDLC-9FEC).
    assert_eq!(binaries["permissions"]["contents"].as_str(), Some("read"));
    for (id, job) in jobs(&binaries) {
        if id == "release" {
            assert_eq!(keys(&job["permissions"]), attach_grants(), "{id}");
            for grant in attach_grants() {
                assert_eq!(
                    job["permissions"][grant.as_str()].as_str(),
                    Some("write"),
                    "{id}"
                );
            }
        } else {
            assert_eq!(
                keys(&job["permissions"]),
                BTreeSet::from(["contents".to_string()]),
                "{id}"
            );
            assert_eq!(
                job["permissions"]["contents"].as_str(),
                Some("read"),
                "{id}"
            );
        }
        assert_eq!(
            job["env"]["TAG"].as_str(),
            Some("${{ inputs.tag }}"),
            "{id}"
        );
    }
}

/// The targets binaries.yml builds, from its matrix.
fn targets() -> Vec<(String, String)> {
    own("binaries.yml")["jobs"]["build"]["strategy"]["matrix"]["include"]
        .as_vec()
        .unwrap()
        .iter()
        .map(|t| {
            (
                t["os"].as_str().unwrap().to_string(),
                t["target"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

#[test]
fn every_candidates_gate_builds_and_tests_every_target_the_publication_ships() {
    // ASDLC-TP5Y: a build that fails on macOS or Windows only is a red gate
    // on the candidate, never a first red at the publication.
    let gate = own("release-gate.yml");
    let binaries = &gate["jobs"]["binaries"];
    // The publication's own build, not a copy of it.
    assert_eq!(
        binaries["uses"].as_str(),
        Some("./.github/workflows/binaries.yml")
    );
    assert_eq!(
        own("release-publish.yml")["jobs"]["binaries"]["uses"].as_str(),
        binaries["uses"].as_str()
    );
    // On the candidate's own tag, attaching nothing.
    assert_eq!(strings(&gate["on"]["push"]["tags"]), ["v*-rc.*"]);
    assert_eq!(
        binaries["with"]["tag"].as_str(),
        Some("${{ github.ref_name }}")
    );
    assert_eq!(binaries["with"]["attach"].as_bool(), Some(false));
    assert_eq!(binaries["if"].as_str(), Some("github.ref_type == 'tag'"));
    // Its failure is the run's: the bridge reads only the run's conclusion
    // (gate.rs `is_green`), and nothing turns a red build green.
    assert!(binaries["continue-on-error"].is_badvalue());
    for (id, job) in jobs(&gate) {
        assert!(
            job["continue-on-error"].is_badvalue(),
            "release-gate.yml job {id}"
        );
    }
    // The publication attaches what the same matrix built.
    assert!(
        own("release-publish.yml")["jobs"]["binaries"]["with"]["attach"].is_badvalue(),
        "the publication attaches, binaries.yml's default"
    );
    // macOS, on both architectures, and Windows are among the targets.
    let all = targets();
    for want in [
        "aarch64-apple-darwin",
        "x86_64-apple-darwin",
        "x86_64-pc-windows-msvc",
        "x86_64-unknown-linux-gnu",
    ] {
        assert!(all.iter().any(|(_, t)| t == want), "{want}: {all:?}");
    }
    assert!(all.iter().any(|(os, _)| os.starts_with("macos")));
    assert!(all.iter().any(|(os, _)| os.starts_with("windows")));
}

#[test]
fn a_build_that_attaches_nothing_uploads_and_attaches_nothing() {
    let binaries = own("binaries.yml");
    for trigger in ["workflow_call", "workflow_dispatch"] {
        let attach = &binaries["on"][trigger]["inputs"]["attach"];
        assert_eq!(attach["type"].as_str(), Some("boolean"), "{trigger}");
        assert_eq!(attach["default"].as_bool(), Some(true), "{trigger}");
    }
    assert_eq!(
        binaries["jobs"]["release"]["if"].as_str(),
        Some("inputs.attach")
    );
    let upload = crate::harness::steps(&binaries)
        .into_iter()
        .find(|(job, s)| {
            job == "build"
                && s["uses"]
                    .as_str()
                    .is_some_and(|u| u.starts_with("actions/upload-artifact@"))
        })
        .map(|(_, s)| s)
        .expect("the build uploads its archive");
    assert_eq!(upload["if"].as_str(), Some("inputs.attach"));
    // The build itself runs whatever `attach` says: tests, release build,
    // package.
    for (job, s) in crate::harness::steps(&binaries) {
        if job == "build" && !s["uses"].as_str().is_some_and(|u| u.contains("upload")) {
            assert!(s["if"].is_badvalue(), "{s:?}");
        }
    }
    assert_eq!(
        binaries["jobs"]["build"]["env"]["ATTACH"].as_str(),
        Some("${{ inputs.attach }}")
    );
}

/// ASDLC-9FEC: the updaters install only an archive whose build provenance
/// binaries.yml attested (src/update.rs). The attach job attests every
/// archive before it attaches any, and both callers grant what it asks.
#[test]
fn the_archives_are_attested_before_they_are_attached() {
    let binaries = own("binaries.yml");
    let steps: Vec<_> = crate::harness::steps(&binaries)
        .into_iter()
        .filter(|(job, _)| job == "release")
        .map(|(_, s)| s)
        .collect();
    let attest = steps
        .iter()
        .position(|s| {
            s["uses"]
                .as_str()
                .is_some_and(|u| u.starts_with("actions/attest-build-provenance@"))
        })
        .expect("the attach job attests the archives");
    assert_eq!(
        steps[attest]["with"]["subject-path"].as_str(),
        Some("dist/spl-asdlc-*"),
        "every archive, named as the updater asks for it"
    );
    assert!(steps[attest]["if"].is_badvalue());
    let attach = steps
        .iter()
        .position(|s| s["name"].as_str() == Some("Create or update the release"))
        .expect("the attach step");
    assert!(attest < attach, "attested before attached");
    for caller in ["release-gate.yml", "release-publish.yml"] {
        let call = &own(caller)["jobs"]["binaries"];
        assert_eq!(keys(&call["permissions"]), attach_grants(), "{caller}");
    }
}

/// The version step of binaries.yml, run as shipped.
#[cfg(unix)]
#[test]
fn a_candidate_is_built_as_its_version_only_when_nothing_is_attached() {
    use crate::harness::{Scratch, run_body, run_owned, step};
    let script = run_body(&step(
        &own("binaries.yml"),
        "build",
        "The tag is the crate's version",
    ));
    let run = |tag: &str, attach: bool| {
        let dir = Scratch::new("binaries-version");
        std::fs::write(
            dir.0.join("Cargo.toml"),
            "[package]\nname = \"spl-asdlc\"\nversion = \"1.18.0\"\n",
        )
        .unwrap();
        run_owned(
            &script,
            &[("TAG", tag.to_string()), ("ATTACH", attach.to_string())],
            &dir.0,
        )
    };
    for (tag, attach, ok) in [
        ("v1.18.0", true, true),
        ("v1.18.0", false, true),
        ("v1.18.0-rc.1", false, true),
        ("v1.18.0-rc.12", false, true),
        // A candidate is never attached to, nor another version built.
        ("v1.18.0-rc.1", true, false),
        ("v1.18.1-rc.1", false, false),
        ("v1.18.0-rc.0", false, false),
        ("v1.18.0-rc.", false, false),
        ("v1.18.0-beta.1", false, false),
        ("v1.17.0", true, false),
    ] {
        let r = run(tag, attach);
        assert_eq!(r.code == 0, ok, "{tag} attach={attach}: {}", r.log);
        if !ok {
            assert!(
                r.log
                    .contains(&format!("Cargo.toml says 1.18.0, the tag is {tag}")),
                "{tag}: {}",
                r.log
            );
        }
    }
}

/// The jobs GitHub lists for a run of release-publish.yml, named as it
/// names them, from this commit's workflows: each called job
/// `<caller job> / <its name>`, one per target for the build's matrix, a
/// job of the file under its own name. `concluded` gives each its
/// conclusion.
fn publication_jobs(concluded: impl Fn(&str) -> &'static str) -> Vec<spl_asdlc::github::Job> {
    let publish = own("release-publish.yml");
    let stages = workflow(".github/workflows/asdlc-release-publish.yml");
    let mut names = Vec::new();
    for (id, job) in jobs(&publish) {
        let called = match job["uses"].as_str() {
            None => {
                names.push(job["name"].as_str().unwrap_or(&id).to_string());
                continue;
            }
            Some(uses) if uses.contains("asdlc-release-publish.yml") => stages.clone(),
            Some(uses) => workflow(uses.trim_start_matches("./")),
        };
        for (inner, j) in jobs(&called) {
            let name = j["name"].as_str().unwrap_or(&inner).to_string();
            if name.contains("${{ matrix.target }}") {
                for (_, target) in targets() {
                    names.push(format!(
                        "{id} / {}",
                        name.replace("${{ matrix.target }}", &target)
                    ));
                }
            } else {
                names.push(format!("{id} / {name}"));
            }
        }
    }
    names
        .into_iter()
        .map(|name| spl_asdlc::github::Job {
            conclusion: Some(concluded(&name).to_string()),
            name,
        })
        .collect()
}

/// ASDLC-U4BT: a repository that builds its binaries in `binaries.yml` names
/// it in its own configuration, or its publication alert clears on binaries
/// attested from the default branch.
#[test]
fn this_repository_names_its_binaries_workflow() {
    assert!(root().join(".github/workflows/binaries.yml").is_file());
    let text = std::fs::read_to_string(root().join(".spl-asdlc/config.toml")).unwrap();
    let config: toml::Value = toml::from_str(&text).unwrap();
    assert_eq!(
        config["release"]
            .get("binaries_workflow")
            .and_then(|v| v.as_str()),
        Some("binaries.yml")
    );
}

/// The `build_jobs` this repository's configuration names, from its line
/// (a comment until the bridge that serves it knows the key).
fn configured_build_jobs() -> Vec<String> {
    let text = std::fs::read_to_string(root().join(".spl-asdlc/config.toml")).unwrap();
    let line = text
        .lines()
        .find_map(|l| {
            l.trim_start_matches('#')
                .trim()
                .strip_prefix("build_jobs = ")
        })
        .expect("a build_jobs line in .spl-asdlc/config.toml");
    let value: toml::Value = toml::from_str(&format!("v = {line}")).unwrap();
    value["v"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_publication_whose_build_failed_on_one_target_is_retracted_by_the_bridge() {
    use spl_asdlc::github::WorkflowRun;
    use spl_asdlc::method::release::publication::{Publication, judge};
    // ASDLC-TP5Y: 1.18.0's publication, the build red on Windows and
    // macOS, every publishing job skipped, was retracted by hand.
    let red = |name: &str| -> &'static str {
        if name.starts_with("binaries / build (") && !name.contains("linux") {
            "failure"
        } else if name == "verify / verify"
            || name.starts_with("binaries / build (")
            || name.ends_with("closing-guard")
        {
            if name == "close / closing-guard" {
                "failure"
            } else {
                "success"
            }
        } else {
            "skipped"
        }
    };
    let jobs = publication_jobs(red);
    let names: Vec<&str> = jobs.iter().map(|j| j.name.as_str()).collect();
    for want in [
        "verify / verify",
        "verify / merge back into main branch",
        "binaries / build (x86_64-pc-windows-msvc)",
        "binaries / build (aarch64-apple-darwin)",
        "binaries / attach to the release",
        "crates-io",
        "close / merge back into main branch",
        "close / closing-guard",
    ] {
        assert!(names.contains(&want), "{want}: {names:?}");
    }
    let run = WorkflowRun {
        id: 1,
        head_sha: "c1".into(),
        head_branch: "v1.18.0".into(),
        event: "release".into(),
        display_title: String::new(),
        status: "completed".into(),
        conclusion: Some("failure".into()),
        attempt: 3,
        url: "https://github.com/example-org/spl-asdlc/actions/runs/1".into(),
        created_at: None,
        updated_at: None,
    };
    let build_jobs = configured_build_jobs();
    assert_eq!(build_jobs, ["binaries / build"]);
    let p = judge(&run, &jobs, &build_jobs);
    assert!(
        matches!(&p, Publication::Undeployed { why } if why.contains("its build job `binaries / build (")),
        "{p:?}"
    );
    // Without the configuration, the build is a job that may have deployed.
    assert!(matches!(judge(&run, &jobs, &[]), Publication::Kept { .. }));
    // A job past the build that ran keeps the release.
    for past in ["binaries / attach to the release", "crates-io"] {
        let ran = publication_jobs(|n| if n == past { "failure" } else { red(n) });
        assert!(
            matches!(judge(&run, &ran, &build_jobs), Publication::Kept { .. }),
            "{past}"
        );
    }
    // Every publishing job of this repository waits for the build.
    let publish = own("release-publish.yml");
    assert!(needs(&publish["jobs"]["crates-io"]).contains("binaries"));
    assert_eq!(
        own("binaries.yml")["jobs"]["release"]["needs"].as_str(),
        Some("build")
    );
}

#[test]
fn every_job_of_the_release_workflows_has_a_bound() {
    // A hung runner runs to the job's timeout, six hours by default; a macOS
    // minute counts ten. A job that calls a workflow takes its jobs' bounds.
    for name in [
        "binaries.yml",
        "release-gate.yml",
        "release-publish.yml",
        "staging.yml",
    ] {
        for (id, job) in jobs(&own(name)) {
            if job["uses"].is_badvalue() {
                assert!(
                    job["timeout-minutes"].as_i64().is_some(),
                    "{name}: job {id} has no timeout-minutes"
                );
            }
        }
    }
    assert_eq!(
        own("binaries.yml")["jobs"]["build"]["timeout-minutes"].as_i64(),
        Some(30),
        "a cold Intel macOS release build can take more than fifteen minutes"
    );
}

#[test]
fn release_gate_suite_ids_are_valid() {
    let gate = own("release-gate.yml");
    let suites = gate["jobs"]["gate"]["with"]["suites"].as_str().unwrap();
    let suites: serde_json::Value = serde_json::from_str(suites).unwrap();
    let valid = Regex::new(r"^[a-z][a-z0-9_]*$").unwrap();
    for suite in suites.as_array().unwrap() {
        let id = suite["id"].as_str().unwrap();
        assert!(valid.is_match(id), "invalid release gate suite id: {id}");
    }
}

#[test]
fn release_gate_runs_the_cargo_test_suite_that_contains_release_scenarios() {
    let gate = own("release-gate.yml");
    let suites = gate["jobs"]["gate"]["with"]["suites"].as_str().unwrap();
    let suites: serde_json::Value = serde_json::from_str(suites).unwrap();
    let tests = suites
        .as_array()
        .unwrap()
        .iter()
        .find(|suite| suite["id"] == "tests")
        .expect("the release gate has a tests suite");
    assert_eq!(
        tests["run"].as_str(),
        Some("cargo test --locked 2>&1 | tee \"$EVIDENCE_DIR/tests.log\"")
    );
}

#[test]
fn staging_rebuilds_the_rolling_prerelease_on_every_push_to_main() {
    let staging = own("staging.yml");
    assert_eq!(keys(&staging["on"]), BTreeSet::from(["push".to_string()]));
    assert_eq!(
        staging["on"]["push"]["branches"][0].as_str(),
        Some("main"),
        "staging follows main only"
    );
    let job = &staging["jobs"]["staging"];
    assert_eq!(
        keys(&job["permissions"]),
        BTreeSet::from(["contents".to_string()])
    );
    let text = std::fs::read_to_string(root().join(".github/workflows/staging.yml")).unwrap();
    // A prerelease, never the latest, on its own tag: the release tags stay
    // the published releases'.
    assert!(text.contains("--prerelease"));
    assert!(text.contains("--latest=false"));
    assert!(text.contains("refs/tags/staging"));
    assert!(!text.contains("refs/tags/v"));
    // The archive says which commit it was built from, and the sums cover it.
    assert!(text.contains("COMMIT"));
    assert!(text.contains("sha256sum"));
}

/// The crate's version step, run as shipped with `curl` stubbed.
#[cfg(unix)]
mod crates_io {
    use std::path::Path;

    use crate::harness::{Ran, Scratch, calls, path_with, run_body, run_owned, step, stub};

    /// A `curl` that answers `status` for any URL, or fails.
    fn curl(stubs: &Path, status: Option<&str>) {
        let body = match status {
            Some(s) => format!("printf '%s' {s}"),
            None => "exit 7".to_string(),
        };
        stub(stubs, "curl", &body);
    }

    fn version(stubs: &Path, tag: &str, prerelease: bool, cargo_version: &str) -> Ran {
        let script = run_body(&step(
            &crate::harness::workflow(".github/workflows/release-publish.yml"),
            "crates-io",
            "The version to publish",
        ));
        let dir = Scratch::new("crates-io");
        std::fs::write(
            dir.0.join("Cargo.toml"),
            format!("[package]\nname = \"spl-asdlc\"\nversion = \"{cargo_version}\"\n"),
        )
        .unwrap();
        run_owned(
            &script,
            &[
                ("PATH", path_with(stubs)),
                ("TAG", tag.to_string()),
                ("PRERELEASE", prerelease.to_string()),
                ("GITHUB_REPOSITORY", "example-org/spl-asdlc".into()),
            ],
            &dir.0,
        )
    }

    #[test]
    fn a_release_crates_io_lacks_is_published() {
        let stubs = Scratch::new("stubs");
        curl(&stubs.0, Some("404"));
        let r = version(&stubs.0, "v1.4.1", false, "1.4.1");
        assert_eq!(r.code, 0, "{}", r.log);
        assert!(r.outputs.contains("publish=true"), "{}", r.outputs);
        let seen = calls(&stubs.0, "curl");
        assert_eq!(seen.len(), 1);
        assert!(
            seen[0].ends_with("https://crates.io/api/v1/crates/spl-asdlc/1.4.1"),
            "{seen:?}"
        );
    }

    #[test]
    fn a_version_crates_io_holds_is_not_published_again() {
        let stubs = Scratch::new("stubs");
        curl(&stubs.0, Some("200"));
        let r = version(&stubs.0, "v1.4.1", false, "1.4.1");
        assert_eq!(r.code, 0, "{}", r.log);
        assert!(r.outputs.contains("publish=false"), "{}", r.outputs);
        assert!(r.log.contains("already on crates.io"), "{}", r.log);
    }

    #[test]
    fn a_tag_that_is_not_a_release_publishes_nothing_and_reads_nothing() {
        for (tag, prerelease) in [
            ("v1.4", false),
            ("staging", false),
            ("v1.4.0-rc.1", false),
            ("v1.4.1", true),
        ] {
            let stubs = Scratch::new("stubs");
            curl(&stubs.0, Some("404"));
            let r = version(&stubs.0, tag, prerelease, "1.4.1");
            assert_eq!(r.code, 0, "{tag}: {}", r.log);
            assert!(r.outputs.contains("publish=false"), "{tag}: {}", r.outputs);
            assert!(calls(&stubs.0, "curl").is_empty(), "{tag}");
        }
    }

    #[test]
    fn a_tag_that_is_not_the_crates_version_or_an_unreadable_registry_fails() {
        let stubs = Scratch::new("stubs");
        curl(&stubs.0, Some("404"));
        let r = version(&stubs.0, "v1.4.2", false, "1.4.1");
        assert_ne!(r.code, 0);
        assert!(r.log.contains("Cargo.toml says 1.4.1"), "{}", r.log);
        assert!(!r.outputs.contains("publish=true"));
        for status in [None, Some("500")] {
            let stubs = Scratch::new("stubs");
            curl(&stubs.0, status);
            let r = version(&stubs.0, "v1.4.1", false, "1.4.1");
            assert_ne!(r.code, 0, "{status:?}: {}", r.log);
            assert!(!r.outputs.contains("publish=true"), "{status:?}");
        }
    }
}

/// Dependabot proposes a third-party action's release only after a cooldown
/// (ASDLC-952U): its PR merges on CI alone, and the bumped action may run
/// with the App's private key. The method's own releases are excluded from
/// the cooldown, so that the pin follows them at once.
#[test]
fn dependabot_delays_third_party_action_releases() {
    let config = crate::harness::load(&root().join(".github/dependabot.yml"));
    let actions = config["updates"]
        .as_vec()
        .expect(".github/dependabot.yml: updates is a list")
        .iter()
        .find(|u| u["package-ecosystem"].as_str() == Some("github-actions"))
        .expect(".github/dependabot.yml: a github-actions entry");
    let cooldown = &actions["cooldown"];
    let days = cooldown["default-days"]
        .as_i64()
        .expect(".github/dependabot.yml: github-actions carries cooldown.default-days");
    assert!(
        days >= 3,
        ".github/dependabot.yml: cooldown.default-days is {days}, at least 3 days are expected"
    );
    let excluded: Vec<&str> = cooldown["exclude"]
        .as_vec()
        .map(|v| v.iter().filter_map(Yaml::as_str).collect())
        .unwrap_or_default();
    assert!(
        excluded.iter().all(|p| p.contains("/spl-asdlc")),
        ".github/dependabot.yml: the cooldown excludes only the method's own releases, not {excluded:?}"
    );
    assert!(
        excluded.iter().any(|p| p.ends_with("/spl-asdlc*")),
        ".github/dependabot.yml: the cooldown excludes the method's own releases (<owner>/spl-asdlc*)"
    );
}
