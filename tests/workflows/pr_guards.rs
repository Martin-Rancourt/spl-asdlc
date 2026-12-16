//! `pr-guards` (REQ-CI-026..028, 031), its steps run as shipped against a
//! real git repository.

use crate::harness::{Ran, Repo, run, run_body, step, workflow};

fn step_body(id: &str) -> String {
    run_body(&step(
        &workflow(".github/workflows/asdlc-pr-guards.yml"),
        "guards",
        id,
    ))
}

fn prose_default() -> String {
    workflow(".github/workflows/asdlc-pr-guards.yml")["on"]["workflow_call"]["inputs"]["prose-regex"]["default"]
        .as_str()
        .unwrap()
        .to_string()
}

fn detect(repo: &Repo, base: &str, head: &str) -> Ran {
    run(
        &step_body("code"),
        &[
            ("BASE_SHA", base),
            ("HEAD_SHA", head),
            ("PROSE_RE", &prose_default()),
        ],
        &repo.dir.0,
    )
}

#[test]
fn actionlint_is_checksum_pinned_and_proves_missing_needs_are_refused() {
    let s = step(
        &workflow(".github/workflows/asdlc-pr-guards.yml"),
        "guards",
        "Refuse invalid GitHub Actions workflows",
    );
    let body = run_body(&s);
    assert_eq!(s["env"]["ACTIONLINT_VERSION"].as_str(), Some("1.7.12"));
    for key in [
        "ACTIONLINT_LINUX_AMD64_SHA256",
        "ACTIONLINT_LINUX_ARM64_SHA256",
    ] {
        let checksum = s["env"][key].as_str().unwrap_or("");
        assert_eq!(checksum.len(), 64, "{key} is a SHA-256 checksum");
        assert!(checksum.chars().all(|c| c.is_ascii_hexdigit()), "{key}");
    }
    assert!(body.contains("needs: [minor-tag]"), "{body}");
    assert!(
        body.contains("\"${ignores[@]}\" - >/dev/null 2>&1"),
        "the missing-needs proof runs with the repository ignores: {body}"
    );
    assert!(
        body.contains("the missing-needs regression was not refused"),
        "{body}"
    );
    assert!(
        body.contains("${workflows[@]}"),
        "only changed workflow files are linted: {body}"
    );
}

/// actionlint's `-ignore` matches the message alone: a pattern that also
/// names the `[kind]` suffix never matches, and refuses every caller with a
/// self-hosted label or an empty dispatch choice (ASDLC-3N4G). Both method
/// checks (the legacy guards and the shared checks) prove their patterns on
/// such a workflow before linting the repository.
#[test]
fn actionlint_ignores_match_the_message_and_are_proved() {
    for file in [
        ".github/workflows/asdlc-pr-guards.yml",
        ".github/workflows/asdlc-pr-checks.yml",
    ] {
        let job = if file.ends_with("pr-guards.yml") {
            "guards"
        } else {
            "checks"
        };
        let body = run_body(&step(
            &workflow(file),
            job,
            "Refuse invalid GitHub Actions workflows",
        ));
        for kind in ["runner-label", "syntax-check"] {
            assert!(
                !body.contains(kind),
                "{file}: an -ignore pattern names the kind {kind}: {body}"
            );
        }
        assert!(
            body.contains("-ignore 'string should not be empty'"),
            "{file}: {body}"
        );
        assert!(
            body.contains("options: ['', routine]")
                && body.contains("runs-on: [self-hosted, custom-label]"),
            "{file}: the step proves its patterns on an accepted workflow: {body}"
        );
        assert!(
            body.contains("the ignored self-hosted label or empty choice was refused"),
            "{file}: {body}"
        );
        assert!(
            body.contains("\"${ignores[@]}\" \\\n  \"${workflows[@]}\""),
            "{file}: the repository is linted with the proved patterns: {body}"
        );
    }
}

#[test]
fn only_a_prose_only_change_skips_the_tests() {
    let repo = Repo::new();
    let base = repo.git(&["rev-parse", "HEAD"]);
    repo.write("docs/guide.md", "words\n");
    repo.write("README.md", "more\n");
    let prose = repo.commit("prose");
    assert_eq!(
        detect(&repo, &base, &prose).output("run").as_deref(),
        Some("false")
    );
    repo.write("src/lib.rs", "pub fn g() {}\n");
    let code = repo.commit("code");
    assert_eq!(
        detect(&repo, &base, &code).output("run").as_deref(),
        Some("true")
    );
    // A new top-level directory is not prose.
    repo.write("tools/x.sh", "true\n");
    let tools = repo.commit("tools");
    assert_eq!(
        detect(&repo, &prose, &tools).output("run").as_deref(),
        Some("true")
    );
}

#[test]
fn code_moved_into_docs_is_still_code() {
    let repo = Repo::new();
    repo.git(&["config", "diff.renames", "copies"]);
    let base = repo.git(&["rev-parse", "HEAD"]);
    std::fs::create_dir_all(repo.dir.0.join("docs")).unwrap();
    repo.git(&["mv", "src/lib.rs", "docs/lib.md"]);
    let head = repo.commit("move");
    assert_eq!(
        detect(&repo, &base, &head).output("run").as_deref(),
        Some("true")
    );
}

#[test]
fn an_unreadable_or_empty_diff_runs_the_tests() {
    let repo = Repo::new();
    let head = repo.git(&["rev-parse", "HEAD"]);
    let r = detect(&repo, "0000000000000000000000000000000000000000", &head);
    assert_eq!(r.output("run").as_deref(), Some("true"), "{}", r.log);
    assert!(r.log.contains("::warning::"), "{}", r.log);
    let r = detect(&repo, &head, &head);
    assert_eq!(r.output("run").as_deref(), Some("true"), "{}", r.log);
    let r = detect(&repo, "", &head);
    assert_eq!(r.output("run").as_deref(), Some("true"), "{}", r.log);
}

#[test]
fn a_huge_diff_is_classified_without_a_broken_pipe() {
    let repo = Repo::new();
    let base = repo.git(&["rev-parse", "HEAD"]);
    for i in 0..3000 {
        repo.write(&format!("docs/page-{i:05}.md"), "x\n");
    }
    repo.write("src/z.rs", "pub fn z() {}\n");
    let head = repo.commit("many");
    assert_eq!(
        detect(&repo, &base, &head).output("run").as_deref(),
        Some("true")
    );
}

#[test]
fn the_extra_detectors_fail_in_the_safe_direction() {
    let repo = Repo::new();
    let base = repo.git(&["rev-parse", "HEAD"]);
    repo.write("apps/website/page.tsx", "x\n");
    let head = repo.commit("website");
    let detectors = r#"[
        {"id": "db", "skip-regex": "(\\.md$|^docs/|^apps/website/)"},
        {"id": "specs", "match-regex": "^tests/quality/.+\\.spec\\.ts$", "diff-filter": "AMR"},
        {"id": "web", "match-regex": "^apps/website/"}
    ]"#;
    let r = run(
        &step_body("detectors"),
        &[
            ("BASE_SHA", &base),
            ("HEAD_SHA", &head),
            ("DETECTORS", detectors),
        ],
        &repo.dir.0,
    );
    assert_eq!(r.code, 0, "{}", r.log);
    let d = r.output("detections").unwrap();
    assert!(d.contains(r#""db":"false""#), "{d}");
    assert!(d.contains(r#""specs":"false""#), "{d}");
    assert!(d.contains(r#""web":"true""#), "{d}");
    // An unreadable diff runs every detector.
    let r = run(
        &step_body("detectors"),
        &[
            ("BASE_SHA", "0000000000000000000000000000000000000000"),
            ("HEAD_SHA", &head),
            ("DETECTORS", detectors),
        ],
        &repo.dir.0,
    );
    let d = r.output("detections").unwrap();
    assert!(
        d.contains(r#""db":"true""#) && d.contains(r#""specs":"true""#),
        "{d}"
    );
    // A malformed detector is refused.
    let r = run(
        &step_body("detectors"),
        &[
            ("BASE_SHA", &base),
            ("HEAD_SHA", &head),
            ("DETECTORS", r#"[{"id": "x"}]"#),
        ],
        &repo.dir.0,
    );
    assert_eq!(r.code, 1, "{}", r.log);
}

#[test]
fn every_guard_command_runs_with_the_refs_and_all_must_pass() {
    let repo = Repo::new();
    let base = repo.git(&["rev-parse", "HEAD"]);
    let guards = r#"[
        {"name": "refs are set", "run": "test -n \"$BASE_SHA\" && test -n \"$HEAD_SHA\" && test \"$HEAD_REF\" = feat/x"},
        {"name": "fails", "run": "exit 3"},
        {"name": "still runs", "run": "touch ran"}
    ]"#;
    let r = run(
        &step_body("Guard commands"),
        &[
            ("BASE_SHA", &base),
            ("HEAD_SHA", &base),
            ("HEAD_REF", "feat/x"),
            ("BASE_REF", "main"),
            ("GUARDS", guards),
        ],
        &repo.dir.0,
    );
    assert_eq!(r.code, 1, "{}", r.log);
    assert!(r.log.contains("Failed guard(s): fails"), "{}", r.log);
    assert!(
        repo.dir.0.join("ran").exists(),
        "a failure does not stop the next guard"
    );
    let r = run(
        &step_body("Guard commands"),
        &[
            ("BASE_SHA", &base),
            ("HEAD_SHA", &base),
            ("HEAD_REF", "feat/x"),
            ("BASE_REF", "main"),
            ("GUARDS", "[]"),
        ],
        &repo.dir.0,
    );
    assert_eq!(r.code, 0, "{}", r.log);
}

#[test]
fn release_pleases_heads_skip_everything() {
    let body = step_body("skip");
    let repo = Repo::new();
    let r = run(
        &body,
        &[
            ("HEAD_REF", "release-please--branches--main"),
            ("HEAD_REPO", "o/r"),
            ("REPO", "o/r"),
            ("SKIP_PREFIXES", "release-please--"),
        ],
        &repo.dir.0,
    );
    assert_eq!(r.output("skipped").as_deref(), Some("true"));
    let r = run(
        &body,
        &[
            ("HEAD_REF", "feat/x"),
            ("HEAD_REPO", "o/r"),
            ("REPO", "o/r"),
            ("SKIP_PREFIXES", "release-please--"),
        ],
        &repo.dir.0,
    );
    assert_eq!(r.output("skipped").as_deref(), Some("false"));
    let r = run(
        &body,
        &[
            ("HEAD_REF", "release-please--x"),
            ("HEAD_REPO", "o/r"),
            ("REPO", "o/r"),
            ("SKIP_PREFIXES", ""),
        ],
        &repo.dir.0,
    );
    assert_eq!(r.output("skipped").as_deref(), Some("false"), "{}", r.log);
    // A fork naming its branch like release-please's is never skipped.
    let r = run(
        &body,
        &[
            ("HEAD_REF", "release-please--x"),
            ("HEAD_REPO", "fork/r"),
            ("REPO", "o/r"),
            ("SKIP_PREFIXES", "release-please--"),
        ],
        &repo.dir.0,
    );
    assert_eq!(r.output("skipped").as_deref(), Some("false"), "{}", r.log);
    let r = run(
        &body,
        &[
            ("HEAD_REF", "release-please--x"),
            ("HEAD_REPO", ""),
            ("REPO", "o/r"),
            ("SKIP_PREFIXES", "release-please--"),
        ],
        &repo.dir.0,
    );
    assert_eq!(r.output("skipped").as_deref(), Some("false"), "{}", r.log);
}

// ---- the process page (BR-ASDLC-026, BR-ASDLC-028) ----

const PROCESS: &str = "docs/agents/process.md";

/// The process step's script, and the blob id it carries.
fn process_step() -> (String, String) {
    let s = step(
        &workflow(".github/workflows/asdlc-pr-guards.yml"),
        "guards",
        "process",
    );
    let blob = s["env"]["PINNED_BLOB"]
        .as_str()
        .expect("the step carries the pinned blob id")
        .to_string();
    (run_body(&s), blob)
}

fn check_page(repo: &Repo, head: &str, page: &str) -> Ran {
    let (body, blob) = process_step();
    run(
        &body,
        &[("HEAD_SHA", head), ("PAGE", page), ("PINNED_BLOB", &blob)],
        &repo.dir.0,
    )
}

fn method_page() -> String {
    std::fs::read_to_string(crate::harness::root().join(PROCESS)).unwrap()
}

#[test]
fn the_guards_carry_the_blob_id_of_this_versions_process_page() {
    // The workflow of a version knows that version's page by its git blob
    // id: a PR that changes the page changes the id in the same commit.
    let out = std::process::Command::new("git")
        .args(["hash-object", PROCESS])
        .current_dir(crate::harness::root())
        .output()
        .unwrap();
    assert!(out.status.success(), "git hash-object {PROCESS}");
    let actual = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let (_, pinned) = process_step();
    assert_eq!(
        pinned, actual,
        "write PINNED_BLOB: {actual} in the process step of asdlc-pr-guards.yml"
    );
    // The default place in a project, and this repository's own call.
    let doc = workflow(".github/workflows/asdlc-pr-guards.yml");
    assert_eq!(
        doc["on"]["workflow_call"]["inputs"]["process-page"]["default"].as_str(),
        Some(".spl-asdlc/process.md")
    );
    let own = workflow(".github/workflows/pr.yml");
    assert_eq!(
        own["jobs"]["guards"]["with"]["process-page"].as_str(),
        Some(".spl-asdlc/process.md"),
        "this repository checks its copy at the pinned version, as any project (BR-ASDLC-023)"
    );
}

#[test]
fn the_pinned_process_page_passes_and_a_missing_or_edited_one_is_refused() {
    let repo = Repo::new();
    // Missing: refused, with the generic way to refresh it.
    let head = repo.git(&["rev-parse", "HEAD"]);
    let r = check_page(&repo, &head, ".spl-asdlc/process.md");
    assert_eq!(r.code, 1, "{}", r.log);
    assert!(
        r.log.contains("::error title=No process page::"),
        "{}",
        r.log
    );
    assert!(r.log.contains("of the spl-asdlc version"), "{}", r.log);

    // The pinned page, unchanged: accepted, whatever the working tree holds.
    repo.write(".spl-asdlc/process.md", &method_page());
    let pinned = repo.commit("the process page");
    repo.write(".spl-asdlc/process.md", "not committed\n");
    let r = check_page(&repo, &pinned, ".spl-asdlc/process.md");
    assert_eq!(r.code, 0, "{}", r.log);
    assert!(
        r.log.contains("is the page of the pinned version"),
        "{}",
        r.log
    );

    // Edited by hand, one line added: refused, with the command that
    // refreshes it from the ref the project's callers name.
    repo.write(
        ".github/workflows/pr.yml",
        "jobs:\n  guards:\n    uses: example-org/spl-asdlc/.github/workflows/asdlc-pr-guards.yml@v1\n",
    );
    repo.write(
        ".spl-asdlc/process.md",
        &format!("{}\n- A project's own rule.\n", method_page()),
    );
    let edited = repo.commit("edit the page");
    let r = check_page(&repo, &edited, ".spl-asdlc/process.md");
    assert_eq!(r.code, 1, "{}", r.log);
    assert!(
        r.log.contains("::error title=Process page changed::"),
        "{}",
        r.log
    );
    assert!(
        r.log.contains(
            r#"gh api "repos/example-org/spl-asdlc/contents/docs/agents/process.md?ref=v1" -H "Accept: application/vnd.github.raw" > .spl-asdlc/process.md"#
        ),
        "{}",
        r.log
    );
    assert!(r.log.contains("AGENTS.md"), "{}", r.log);

    // Another place, named by the caller, is read the same way.
    let r = check_page(&repo, &pinned, PROCESS);
    assert_eq!(r.code, 1, "{}", r.log);
    repo.write(PROCESS, &method_page());
    let moved = repo.commit("the page elsewhere");
    let r = check_page(&repo, &moved, PROCESS);
    assert_eq!(r.code, 0, "{}", r.log);

    // A directory in its place, or an empty input, is refused.
    let r = check_page(&repo, &moved, ".spl-asdlc");
    assert_eq!(r.code, 1, "{}", r.log);
    let r = check_page(&repo, &moved, "");
    assert_eq!(r.code, 1, "{}", r.log);
    assert!(r.log.contains("Invalid process-page"), "{}", r.log);
}

#[test]
fn the_process_check_runs_on_every_pr_but_the_skipped_heads() {
    let s = step(
        &workflow(".github/workflows/asdlc-pr-guards.yml"),
        "guards",
        "process",
    );
    // No prose filter and no switch: only the release chain's own heads
    // skip it, as they skip every guard.
    assert_eq!(
        s["if"].as_str(),
        Some("steps.skip.outputs.skipped != 'true'")
    );
    assert!(s["continue-on-error"].is_badvalue());
}

fn check_branch(branch: &str, title: &str, check: &str) -> Ran {
    let repo = Repo::new();
    run(
        &step_body("branch"),
        &[("HEAD_REF", branch), ("TITLE", title), ("CHECK", check)],
        &repo.dir.0,
    )
}

#[test]
fn a_branch_named_after_its_ticket_passes_silently() {
    for (branch, title) in [
        (
            "fix/lvl-7gtc-mcp-asdlc-settings",
            "fix(mcp): ASDLC settings (LVL-7GTC)",
        ),
        ("feat/abc-12", "feat!: new screen (ABC-12)"),
        ("docs/abc-12-guide", "docs: guide"),
        // Not the method's to name.
        ("release/2026-10-25-15-55-utc", "fix: gate"),
        ("qa/security", "docs: security report"),
        ("dependabot/cargo/serde-1.0.200", "chore(deps): bump serde"),
        ("chore/merge-back-2026-10-25", "chore: merge back"),
    ] {
        let r = check_branch(branch, title, "refuse");
        assert_eq!(r.code, 0, "{branch}: {}", r.log);
        assert!(!r.log.contains("::warning"), "{branch}: {}", r.log);
    }
}

#[test]
fn a_misnamed_branch_warns_with_the_expected_name_and_refuses_when_asked() {
    for (branch, title) in [
        (
            "someone/lvl-7gtc-mcp-asdlc",
            "fix(mcp): ASDLC settings (LVL-7GTC)",
        ),
        (
            "fix/LVL-7GTC-mcp-asdlc",
            "fix(mcp): ASDLC settings (LVL-7GTC)",
        ),
        (
            "feat/lvl-7gtc-mcp-asdlc",
            "fix(mcp): ASDLC settings (LVL-7GTC)",
        ),
        (
            "fix/lvl-7gtd-mcp-asdlc",
            "fix(mcp): ASDLC settings (LVL-7GTC)",
        ),
    ] {
        let r = check_branch(branch, title, "warn");
        assert_eq!(r.code, 0, "{branch}: warn only: {}", r.log);
        assert!(
            r.log.contains("::warning title=Branch name::")
                && r.log.contains("expected 'fix/lvl-7gtc-asdlc-settings'"),
            "{branch}: {}",
            r.log
        );
        let r = check_branch(branch, title, "refuse");
        assert_eq!(r.code, 1, "{branch}: {}", r.log);
        assert!(r.log.contains("::error title=Branch name::"), "{}", r.log);
    }
    // A title without its type or id: the format alone, the rest to fill.
    let r = check_branch("patch-1", "Update README", "warn");
    assert!(
        r.log
            .contains("expected '<type>/<ticket-id>-update-readme'"),
        "{}",
        r.log
    );
}

#[test]
fn the_branch_check_warns_by_default_on_this_minor_line_and_rejects_a_bad_value() {
    let w = workflow(".github/workflows/asdlc-pr-guards.yml");
    assert_eq!(
        w["on"]["workflow_call"]["inputs"]["branch-name-check"]["default"].as_str(),
        Some("warn"),
        "1.4 only warns: open PRs of the projects must stay green"
    );
    let r = check_branch("fix/abc-1", "fix: x (ABC-1)", "maybe");
    assert_eq!(r.code, 1, "{}", r.log);
    assert!(r.log.contains("Invalid branch-name-check"), "{}", r.log);
}

// ---- the status of the business rules a PR changes (ASDLC-R8WY) ----

/// The rules step's script and the registry it reads.
fn rules_step() -> (String, String) {
    let s = step(
        &workflow(".github/workflows/asdlc-pr-guards.yml"),
        "guards",
        "rules",
    );
    let dir = s["env"]["RULES_DIR"]
        .as_str()
        .expect("the step names the registry")
        .to_string();
    (run_body(&s), dir)
}

fn check_rules(repo: &Repo, base: &str, head: &str) -> Ran {
    let (body, dir) = rules_step();
    run(
        &body,
        &[("BASE_SHA", base), ("HEAD_SHA", head), ("RULES_DIR", &dir)],
        &repo.dir.0,
    )
}

/// A rule file, valid but for what `status` puts under its title.
fn rule_file(id: &str, status: &str) -> String {
    format!(
        "# {id} — A rule.\n\n{status}\n\n## Rule\n\nThe rule.\n\n## Evidence\n\nA decision.\n\n## Test\n\n`a_test`.\n"
    )
}

/// `(file name, its status block, whether the doctor accepts it)`: the
/// fixtures the step and `parse_rule_file` must judge alike.
const STATUS_FIXTURES: &[(&str, &str, bool)] = &[
    ("K7QF-enforced.md", "Status: Enforced", true),
    ("M3TX-proposed.md", "Status: Proposed", true),
    ("P8WZ-bold-label.md", "**Status:** Enforced", true),
    ("R4HN-bold-word.md", "**Status**: Proposed", true),
    ("T9JD-bold-value.md", "Status:   **Enforced**  ", true),
    ("V2LS-missing.md", "No status here.", false),
    ("W5CE-draft.md", "Status: Draft", false),
    ("X6GB-lowercase.md", "Status: enforced", false),
    ("Y3KM-two-words.md", "Status: Enforced now", false),
    ("Z8PR-indented.md", "  Status: Enforced", false),
    ("A4TW-fenced.md", "```\nStatus: Enforced\n```", false),
    ("B7NX-tilde-fence.md", "~~~md\nStatus: Enforced\n```", false),
    ("C2QH-unclosed-fence.md", "```\nStatus: Enforced", true),
    (
        "D9VF-first-wins.md",
        "Status: Draft\nStatus: Enforced",
        false,
    ),
    (
        "E5JR-after-fence.md",
        "```\nStatus: Draft\n```\nStatus: Proposed",
        true,
    ),
];

const CRLF_RULE: &str = "F3MZ-crlf.md";

fn crlf_rule() -> String {
    rule_file("F3MZ", "Status: Enforced").replace('\n', "\r\n")
}

fn error_names(log: &str, path: &str) -> bool {
    log.contains(&format!("::error file={path},title=Business rule status::"))
}

#[test]
fn the_rules_step_reads_the_doctors_registry_on_every_pr() {
    let (_, dir) = rules_step();
    assert_eq!(dir, spl_asdlc::method::business_rules::REGISTRY_DIR);
    let s = step(
        &workflow(".github/workflows/asdlc-pr-guards.yml"),
        "guards",
        "rules",
    );
    // Prose-only diffs included: only the release chain's own heads skip it.
    assert_eq!(
        s["if"].as_str(),
        Some("steps.skip.outputs.skipped != 'true'")
    );
    assert!(s["continue-on-error"].is_badvalue());
}

#[test]
fn a_changed_rule_file_without_a_valid_status_fails_the_guards() {
    let repo = Repo::new();
    let dir = rules_step().1;
    // Before the PR: an invalid rule nobody touches, and one the PR deletes.
    repo.write(
        &format!("{dir}/G6HT-untouched.md"),
        &rule_file("G6HT", "Status: Draft"),
    );
    repo.write(
        &format!("{dir}/H8LW-deleted.md"),
        &rule_file("H8LW", "Status: Draft"),
    );
    repo.write(
        &format!("{dir}/J2CS-modified.md"),
        &rule_file("J2CS", "Status: Enforced"),
    );
    let base = repo.commit("the registry before the PR");

    // The PR: every fixture, a modified rule that loses its status, the
    // deleted one, and files that are not the registry's rules.
    for (name, status, _) in STATUS_FIXTURES {
        let id = &name[..4];
        repo.write(&format!("{dir}/{name}"), &rule_file(id, status));
    }
    repo.write(&format!("{dir}/{CRLF_RULE}"), &crlf_rule());
    repo.write(
        &format!("{dir}/J2CS-modified.md"),
        &rule_file("J2CS", "Status: Retired"),
    );
    repo.git(&["rm", "-q", &format!("{dir}/H8LW-deleted.md")]);
    repo.write(&format!("{dir}/README.md"), "# The registry\n");
    repo.write(&format!("{dir}/.draft.md"), "# Not a rule\n");
    repo.write(&format!("{dir}/sub/K3PD-nested.md"), "# Not read\n");
    repo.write(&format!("{dir}/notes.txt"), "Status: none\n");
    let head = repo.commit("the PR");

    let r = check_rules(&repo, &base, &head);
    assert_eq!(r.code, 1, "{}", r.log);
    for (name, _, valid) in STATUS_FIXTURES {
        let path = format!("{dir}/{name}");
        assert_eq!(error_names(&r.log, &path), !valid, "{name}: {}", r.log);
    }
    assert!(
        !error_names(&r.log, &format!("{dir}/{CRLF_RULE}")),
        "{}",
        r.log
    );
    let modified = format!("{dir}/J2CS-modified.md");
    assert!(error_names(&r.log, &modified), "{}", r.log);
    assert!(r.log.contains("`Status: Retired`"), "{}", r.log);
    assert!(
        r.log.contains(&format!(
            "{dir}/V2LS-missing.md has no `Status: Proposed` or `Status: Enforced` line"
        )),
        "{}",
        r.log
    );
    for ignored in [
        "G6HT-untouched.md",
        "H8LW-deleted.md",
        "README.md",
        ".draft.md",
        "sub/K3PD-nested.md",
        "notes.txt",
    ] {
        assert!(
            !error_names(&r.log, &format!("{dir}/{ignored}")),
            "{ignored}: {}",
            r.log
        );
    }

    // Valid rules only, the untouched invalid one still there: it passes.
    let repo = Repo::new();
    repo.write(
        &format!("{dir}/G6HT-untouched.md"),
        &rule_file("G6HT", "Status: Draft"),
    );
    let base = repo.commit("the registry before the PR");
    repo.write(
        &format!("{dir}/K7QF-enforced.md"),
        &rule_file("K7QF", "Status: Enforced"),
    );
    repo.write(
        &format!("{dir}/M3TX-proposed.md"),
        &rule_file("M3TX", "**Status:** Proposed"),
    );
    repo.write("docs/guide.md", "Prose only.\n");
    let head = repo.commit("two valid rules");
    let r = check_rules(&repo, &base, &head);
    assert_eq!(r.code, 0, "{}", r.log);
    assert!(
        r.log
            .contains("2 changed business rule(s), each with a status."),
        "{}",
        r.log
    );

    // Outside a pull request, there is no diff to judge.
    let r = check_rules(&repo, "", &head);
    assert_eq!(r.code, 0, "{}", r.log);
    assert!(r.log.contains("are not checked"), "{}", r.log);
}

#[test]
fn the_rules_step_and_the_doctor_read_a_status_alike() {
    // Drift guard: the step's verdict on each fixture is the doctor's
    // (`parse_rule_file`), file by file.
    let repo = Repo::new();
    let dir = rules_step().1;
    let base = repo.git(&["rev-parse", "HEAD"]);
    let mut fixtures: Vec<(String, String)> = STATUS_FIXTURES
        .iter()
        .map(|(name, status, _)| (name.to_string(), rule_file(&name[..4], status)))
        .collect();
    fixtures.push((CRLF_RULE.to_string(), crlf_rule()));
    for (name, text) in &fixtures {
        repo.write(&format!("{dir}/{name}"), text);
    }
    let head = repo.commit("the fixtures");
    let r = check_rules(&repo, &base, &head);
    for (name, text) in &fixtures {
        let doctor = spl_asdlc::method::business_rules::parse_rule_file(name, text);
        let guard_refuses = error_names(&r.log, &format!("{dir}/{name}"));
        assert_eq!(
            guard_refuses,
            doctor.is_err(),
            "{name}: the doctor says {doctor:?}, the guard log:\n{}",
            r.log
        );
    }
    for (name, status, valid) in STATUS_FIXTURES {
        let text = rule_file(&name[..4], status);
        assert_eq!(
            spl_asdlc::method::business_rules::parse_rule_file(name, &text).is_ok(),
            *valid,
            "{name}: the fixture's expectation is the doctor's"
        );
    }
}

// ---- the errors a PR brings to the business-rule registry (ASDLC-YX9K) ----

/// Run the registry step in `repo`, the published binary served by a `gh`
/// stub, as a caller pinning `v9.9` would.
fn check_registry(repo: &Repo, base: &str, head: &str, env: &[(&str, &str)]) -> (Ran, Vec<String>) {
    use crate::harness::{Scratch, calls, path_with};
    use crate::release_cut::{gh_releases, listed, published, release, with_assets};
    let serve = Scratch::new("serve");
    let stubs = Scratch::new("stubs");
    published(&serve.0, "v9.9.1", false);
    // v9.9.3 is published, its binaries not attached yet (ASDLC-789V).
    listed(
        &serve.0,
        &[
            with_assets("v9.9.3", false, false, &[]),
            release("v9.9.1", false, false),
            release("v9.9.0", false, false),
            release("v9.9.2", true, false),
        ],
    );
    gh_releases(&stubs.0, &serve.0, "v9.9.1");
    let path = path_with(&stubs.0);
    let mut all = vec![
        ("BASE_SHA", base),
        ("HEAD_SHA", head),
        ("SPL_REPOSITORY", ""),
        ("SPL_VERSION", ""),
        ("GH_TOKEN", "a-token"),
        ("PATH", path.as_str()),
    ];
    for (k, v) in env {
        all.retain(|(key, _)| key != k);
        all.push((k, v));
    }
    let r = run(&step_body("registry"), &all, &repo.dir.0);
    (r, calls(&stubs.0, "gh"))
}

const DIR: &str = spl_asdlc::method::business_rules::REGISTRY_DIR;

fn enforced(id: &str, test: &str) -> String {
    format!(
        "# {id} — A rule.\n\nStatus: Enforced\n\n## Rule\n\nThe rule.\n\n## Evidence\n\nA decision.\n\n## Test\n\n{test}\n"
    )
}

#[test]
fn a_pr_fails_only_on_the_registry_errors_it_brings() {
    if crate::release_cut::target().is_none() {
        return;
    }
    let repo = Repo::new();
    repo.write(
        ".github/workflows/pr.yml",
        "jobs:\n  guards:\n    uses: example-org/spl-asdlc/.github/workflows/asdlc-pr-checks.yml@v9.9\n",
    );
    // Before the PR: a rule without Evidence, and one whose test is absent.
    repo.write(
        &format!("{DIR}/G6HT-old.md"),
        &enforced("G6HT", "`tests/a.rs`").replace("## Evidence\n\nA decision.\n\n", ""),
    );
    repo.write(
        &format!("{DIR}/H8LW-old.md"),
        &enforced("H8LW", "`tests/gone.rs`"),
    );
    repo.write(
        &format!("{DIR}/K3MP-fine.md"),
        &enforced("K3MP", "`tests/a.rs`: `a_case`"),
    );
    repo.write("tests/a.rs", "fn a_case() {}\n");
    let base = repo.commit("the registry before the PR");

    // A PR that leaves the old errors alone passes.
    repo.write("src/other.rs", "pub fn o() {}\n");
    let quiet = repo.commit("unrelated");
    let (r, seen) = check_registry(&repo, &base, &quiet, &[]);
    assert_eq!(r.code, 0, "{}", r.log);
    assert!(r.log.contains("0 error(s) brought since"), "{}", r.log);
    // The caller's pin, `v9.9`, is its newest published release that
    // carries the binary: v9.9.3, without it yet, is skipped and named.
    assert_eq!(
        seen[0],
        "api --paginate repos/example-org/spl-asdlc/releases?per_page=100"
    );
    assert!(seen[1].starts_with("release download v9.9.1 "), "{seen:?}");
    assert!(
        r.log.contains(
            "::notice title=spl-asdlc release::Skipped v9.9.3: its release does not carry"
        ),
        "{}",
        r.log
    );

    // A PR whose rule cites a test it does not add fails, naming it alone.
    repo.write(
        &format!("{DIR}/J2CS-new.md"),
        &enforced("J2CS", "`tests/a.rs`: `a_new_case`"),
    );
    let bad = repo.commit("a rule without its test");
    let (r, _) = check_registry(&repo, &base, &bad, &[]);
    assert_eq!(r.code, 1, "{}", r.log);
    assert!(
        r.log.contains(
            "::error title=Business-rule registry::J2CS: `a_new_case` is not in `tests/a.rs`"
        ),
        "{}",
        r.log
    );
    assert!(
        !r.log.contains("G6HT"),
        "an old error never blocks: {}",
        r.log
    );
    assert!(
        !r.log.contains("H8LW"),
        "an old error never blocks: {}",
        r.log
    );

    // Breaking a rule that was fine is the PR's error too.
    repo.git(&["rm", "-q", &format!("{DIR}/J2CS-new.md")]);
    repo.write("tests/a.rs", "fn renamed() {}\n");
    let broke = repo.commit("the cited test renamed");
    let (r, _) = check_registry(&repo, &base, &broke, &[]);
    assert_eq!(r.code, 1, "{}", r.log);
    assert!(
        r.log.contains("K3MP: `a_case` is not in `tests/a.rs`"),
        "{}",
        r.log
    );

    // A release tag in the input is that release; outside a PR, nothing runs.
    let (r, seen) = check_registry(&repo, &base, &quiet, &[("SPL_VERSION", "v9.9.1")]);
    assert_eq!(r.code, 0, "{}", r.log);
    assert!(seen[0].starts_with("release download v9.9.1 "), "{seen:?}");
    let (r, seen) = check_registry(&repo, "", &quiet, &[]);
    assert_eq!(r.code, 0, "{}", r.log);
    assert!(seen.is_empty(), "{seen:?}");
}

#[test]
fn the_registry_step_needs_the_methods_repository() {
    let repo = Repo::new();
    let head = repo.git(&["rev-parse", "HEAD"]);
    let (r, _) = check_registry(&repo, &head, &head, &[]);
    assert_eq!(r.code, 1, "{}", r.log);
    assert!(r.log.contains("pass spl-asdlc-repository"), "{}", r.log);
}

// ---- the feature flags against feature-flags.toml (ASDLC-S9JV) ----

/// A repository with `feature-flags.toml` holding `flags` and the files of
/// `files`, all tracked, and the flags step run in it.
fn check_flags(flags: Option<&str>, files: &[(&str, &str)]) -> Ran {
    let repo = Repo::new();
    if let Some(text) = flags {
        repo.write("feature-flags.toml", text);
    }
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.git(&["add", "-A"]);
    run(&step_body("flags"), &[], &repo.dir.0)
}

fn flag_error(r: &Ran, text: &str) -> bool {
    r.log.lines().any(|l| {
        l.starts_with("::error ") && l.contains("title=Feature flags::") && l.contains(text)
    })
}

#[test]
fn the_flags_step_runs_on_every_pr_but_the_skipped_heads() {
    let s = step(
        &workflow(".github/workflows/asdlc-pr-guards.yml"),
        "guards",
        "flags",
    );
    // No prose filter, no switch: the file alone turns it on.
    assert_eq!(
        s["if"].as_str(),
        Some("steps.skip.outputs.skipped != 'true'")
    );
    assert!(s["continue-on-error"].is_badvalue());
    assert!(s["env"].is_badvalue(), "the step reads no input");
}

#[test]
fn without_a_flags_file_nothing_is_checked() {
    let r = check_flags(
        None,
        &[("src/a.ts", "posthog.isFeatureEnabled('anything')\n")],
    );
    assert_eq!(r.code, 0, "{}", r.log);
    assert!(r.log.contains("not checked"), "{}", r.log);
    assert!(!r.log.contains("::error"), "{}", r.log);
}

#[test]
fn an_active_flag_read_and_named_passes() {
    let r = check_flags(
        Some("active = [\"new-board\"]\n"),
        &[
            (
                "src/app.ts",
                "if (posthog.isFeatureEnabled('new-board')) { show() }\n",
            ),
            (
                "src/hook.tsx",
                "const on = useFeatureFlagEnabled(\"new-board\")\n",
            ),
        ],
    );
    assert_eq!(r.code, 0, "{}", r.log);
    assert!(r.log.contains("1 active"), "{}", r.log);
    let r = check_flags(Some("active = []\n"), &[]);
    assert_eq!(
        r.code, 0,
        "an empty list in a repository with no flag: {}",
        r.log
    );
}

#[test]
fn a_flag_read_but_not_active_fails_the_pr() {
    let r = check_flags(
        Some("active = []\n"),
        &[
            (
                "src/app.ts",
                "x\nif (posthog.isFeatureEnabled('new-board')) {}\n",
            ),
            (
                "app/main.py",
                "if posthog.feature_enabled(\"beta-export\", uid): pass\n",
            ),
            (
                "Sources/App.swift",
                "if PostHogSDK.shared.isFeatureEnabled(\"ios-sheet\") {}\n",
            ),
            (
                "src/lib.rs",
                "client.get_feature_flag(\"rust-flag\".to_string(), id);\n",
            ),
            ("src/K.kt", "PostHog.getFeatureFlag(key = \"kt-flag\")\n"),
        ],
    );
    assert_eq!(r.code, 1, "{}", r.log);
    assert!(
        r.log.contains("::error file=src/app.ts,line=2,title=Feature flags::src/app.ts:2: the flag `new-board` is read but not in `active`"),
        "{}",
        r.log
    );
    for key in ["beta-export", "ios-sheet", "rust-flag", "kt-flag"] {
        assert!(
            flag_error(&r, &format!("the flag `{key}` is read")),
            "{key}: {}",
            r.log
        );
    }
}

#[test]
fn a_usage_pattern_finds_the_repositorys_own_reads() {
    let flags = "active = []\nusage = ['flagOn\\(\\s*\"([a-z0-9-]+)\"']\n";
    let r = check_flags(
        Some(flags),
        &[("src/a.ts", "if (flagOn(\"own-wrapper\")) {}\n")],
    );
    assert_eq!(r.code, 1, "{}", r.log);
    assert!(
        flag_error(&r, "the flag `own-wrapper` is read"),
        "{}",
        r.log
    );
}

#[test]
fn an_active_flag_no_file_names_any_more_fails_the_pr() {
    let r = check_flags(
        Some("active = [\"gone\", \"kept\"]\n"),
        &[(
            "src/a.ts",
            "useFeatureFlag('kept'); const gone_v2 = 'gone-v2'\n",
        )],
    );
    assert_eq!(r.code, 1, "{}", r.log);
    assert!(
        r.log.contains("::error file=feature-flags.toml,title=Feature flags::the flag `gone` is in `active` but no tracked file names it"),
        "a whole name only, never inside a longer one: {}",
        r.log
    );
    assert!(!flag_error(&r, "`kept`"), "{}", r.log);
}

#[test]
fn only_tracked_files_outside_the_excluded_paths_count() {
    // A mention in an excluded path, the flags file itself, an untracked
    // file or a binary file does not keep a flag alive.
    let repo = Repo::new();
    repo.write(
        "feature-flags.toml",
        "# old-board is listed here\nactive = [\"old-board\"]\nexclude = [\"CHANGELOG.md\", \"docs/\", \"*.snap\"]\n",
    );
    repo.write("CHANGELOG.md", "- the old-board flag\n");
    repo.write("docs/notes.md", "old-board\n");
    repo.write("ui/a.snap", "old-board\n");
    repo.write("blob.bin", "old-board\0binary");
    repo.git(&["add", "-A"]);
    repo.write("scratch.txt", "old-board\n");
    let r = run(&step_body("flags"), &[], &repo.dir.0);
    assert_eq!(r.code, 1, "{}", r.log);
    assert!(
        flag_error(&r, "`old-board` is in `active` but no tracked file"),
        "{}",
        r.log
    );

    // And an excluded path's reads are not read either.
    repo.write("docs/notes.md", "isFeatureEnabled('undeclared')\n");
    repo.write("src/a.ts", "isFeatureEnabled('old-board')\n");
    repo.git(&["add", "-A"]);
    let r = run(&step_body("flags"), &[], &repo.dir.0);
    assert_eq!(r.code, 0, "{}", r.log);
}

#[test]
fn a_malformed_flags_file_fails_the_pr() {
    for (flags, says) in [
        ("active = []\nretired = []\n", "unknown key(s) retired"),
        ("active = [\"bad name\"]\n", "is not a flag key"),
        ("active = [\"a\", \"a\"]\n", "lists a more than once"),
        ("active = \"a\"\n", "`active` must be a list of strings"),
        ("usage = ['noGroup\\(']\n", "`usage` pattern"),
        ("usage = ['x(a)(b)']\n", "exactly one capture group"),
        ("active = [\n", "not valid TOML"),
    ] {
        let r = check_flags(Some(flags), &[]);
        assert_eq!(r.code, 1, "{flags}: {}", r.log);
        assert!(
            r.log.contains(
                "::error file=feature-flags.toml,title=Feature flags::feature-flags.toml: "
            ) && r.log.contains(says),
            "{flags}: {}",
            r.log
        );
    }
}

#[test]
fn a_runner_without_python_3_11_fails_a_repository_with_flags() {
    let repo = Repo::new();
    repo.write("feature-flags.toml", "active = []\n");
    repo.git(&["add", "-A"]);
    let bin = crate::harness::Scratch::new("nopython");
    crate::harness::stub(&bin.0, "python3", "exit 1");
    let path = crate::harness::path_with(&bin.0);
    let r = run(&step_body("flags"), &[("PATH", &path)], &repo.dir.0);
    assert_eq!(r.code, 1, "{}", r.log);
    assert!(flag_error(&r, "Python 3.11 or later"), "{}", r.log);
}
