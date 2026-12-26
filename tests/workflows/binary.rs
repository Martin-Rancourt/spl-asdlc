//! The published binary, as the product's workflows install it (ASDLC-789V).
//! A reusable workflow cannot share a script with another, so each workflow
//! that downloads `spl-asdlc` carries the same `resolve_release` function:
//! a minor line or `latest` is the newest published release that carries
//! the runner's archive and SHA256SUMS that the method's App published, and
//! `provenance` checks the release's publisher and its archive's build
//! provenance attestation before the binary is unpacked (ASDLC-9CS7). These
//! tests hold every copy to the same text; the copies' behaviour is run in
//! `release_cut.rs`,
//! `pr_guards.rs` (which `pr_checks.rs` holds `asdlc-pr-checks.yml` to) and
//! `release_gate.rs`.

use crate::harness::{files, is_product_workflow, load, relative, steps};

/// The workflows that install the binary, each with the step that does.
const INSTALLERS: [(&str, &str); 4] = [
    (".github/workflows/asdlc-pr-checks.yml", "registry"),
    (".github/workflows/asdlc-pr-guards.yml", "registry"),
    (".github/workflows/asdlc-release-cut.yml", "binary"),
    (".github/workflows/asdlc-release-gate.yml", "spl"),
];

/// `<name>() {` up to its closing `}`, as written in `body`.
fn function_named(body: &str, name: &str) -> Option<String> {
    let opening = format!("{name}() {{");
    let mut lines = body.lines().skip_while(|l| *l != opening);
    let first = lines.next()?;
    let mut out = vec![first];
    for l in lines {
        out.push(l);
        if l == "}" {
            return Some(out.join("\n"));
        }
    }
    None
}

/// Every step of a product workflow that downloads a release of the method.
fn installing_steps() -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for f in files().into_iter().filter(|f| is_product_workflow(f)) {
        for (_, s) in steps(&load(&f)) {
            let Some(body) = s["run"].as_str() else {
                continue;
            };
            if body.contains("gh release download") && body.contains("$SPL_REPOSITORY") {
                let id = s["id"].as_str().unwrap_or("?").to_string();
                out.push((relative(&f), id, body.to_string()));
            }
        }
    }
    out
}

#[test]
fn every_workflow_that_installs_the_binary_resolves_a_line_or_latest_the_same_way() {
    let found = installing_steps();
    let mut named: Vec<(String, String)> = found
        .iter()
        .map(|(f, id, _)| (f.clone(), id.clone()))
        .collect();
    named.sort();
    let expected: Vec<(String, String)> = INSTALLERS
        .iter()
        .map(|(f, id)| (f.to_string(), id.to_string()))
        .collect();
    assert_eq!(named, expected, "the steps that download spl-asdlc");
    let mut reference: Option<(String, String)> = None;
    for (file, id, body) in &found {
        let text = function_named(body, "resolve_release")
            .unwrap_or_else(|| panic!("{file} ({id}): no `resolve_release` function"));
        // GitHub's own "latest" release may be one whose binaries are not
        // attached yet: it is never read.
        assert!(
            !body.contains("gh release view"),
            "{file} ({id}): `latest` must go through resolve_release"
        );
        assert!(
            body.contains("resolve_release \"$SPL_VERSION\"")
                && body.contains("resolve_release ''"),
            "{file} ({id}): a line and `latest` both go through resolve_release"
        );
        match &reference {
            None => reference = Some((file.clone(), text)),
            Some((first, same)) => assert_eq!(
                &text, same,
                "{file} ({id}): resolve_release differs from {first}'s"
            ),
        }
    }
}

/// ASDLC-9CS7. tests/workflows: the Fetch spl-asdlc step of each reusable
/// workflow refuses a release whose author is not the App, and an archive
/// with no build provenance attestation of binaries.yml at its tag. Every
/// copy of `provenance` is the same text, run on the archive once its sums
/// matched and before it is unpacked; its behaviour on each refusal is run
/// here on the cut's copy, and in `pr_guards.rs` and `release_gate.rs` on
/// theirs.
#[test]
fn the_fetch_step_of_each_reusable_workflow_refuses_a_release_whose_author_is_not_the_app_and_an_archive_with_no_build_provenance_attestation_of_binaries_yml_at_its_tag()
 {
    let found = installing_steps();
    assert_eq!(found.len(), INSTALLERS.len(), "{found:?}");
    let mut reference: Option<(String, String)> = None;
    for (file, id, body) in &found {
        let text = function_named(body, "provenance")
            .unwrap_or_else(|| panic!("{file} ({id}): no `provenance` function"));
        for needle in [
            r#"gh api "repos/$SPL_REPOSITORY/releases/tags/$release""#,
            r#"publisher="$(printf '%s' "${SPL_REPOSITORY##*/}" | tr '[:upper:]' '[:lower:]')"#,
            r#"gh attestation verify "$archive" --repo "$SPL_REPOSITORY""#,
            r#"--signer-workflow "$SPL_REPOSITORY/.github/workflows/binaries.yml""#,
            r#"--source-ref "refs/tags/$release" --deny-self-hosted-runners"#,
        ] {
            assert!(text.contains(needle), "{file} ({id}): no {needle}");
        }
        match &reference {
            None => reference = Some((file.clone(), text)),
            Some((first, same)) => assert_eq!(
                &text, same,
                "{file} ({id}): provenance differs from {first}'s"
            ),
        }
        // Called on the downloaded archive, after its SHA256SUMS line and
        // before anything is unpacked or run.
        let call = body
            .find(r#"provenance "$tag" "$dir/$name.tar.gz""#)
            .unwrap_or_else(|| panic!("{file} ({id}): provenance is never called"));
        let sums = body.find("SHA256SUMS line").expect("the sums check");
        let unpack = body.find("tar -xzf").expect("the unpacking");
        assert!(
            sums < call && call < unpack,
            "{file} ({id}): provenance runs after the sums and before tar"
        );
        // The App's releases only, from the list as well.
        let resolve = function_named(body, "resolve_release").unwrap();
        assert!(
            resolve.contains("Passed over $release: published by $by, not $publisher"),
            "{file} ({id}): resolve_release passes over another publisher's release"
        );
    }
    // The copies' behaviour runs a bash script and a fake `gh`: Unix only,
    // like the module that holds it.
    #[cfg(unix)]
    crate::release_cut::a_release_not_the_apps_or_unattested_never_runs();
}

/// ASDLC-GDGT. tests/workflows: the Fetch spl-asdlc step of each reusable
/// workflow refuses an archive whose attestation names binaries.yml at the
/// release tag but a source commit not reachable from the default branch or
/// a release/ branch. Every copy of `provenance` reads the source commit the
/// verified attestation names for the tag and compares it with the default
/// branch and each release/ branch, as `spl-asdlc update` does
/// (ASDLC-J8BB); the copies are one text (above), whose behaviour is run on
/// the cut's copy.
#[test]
fn the_fetch_step_of_each_reusable_workflow_refuses_an_archive_whose_attestation_names_binaries_yml_at_the_release_tag_but_a_source_commit_not_reachable_from_the_default_branch_or_a_release_branch()
 {
    let found = installing_steps();
    assert_eq!(found.len(), INSTALLERS.len(), "{found:?}");
    for (file, id, body) in &found {
        let text = function_named(body, "provenance")
            .unwrap_or_else(|| panic!("{file} ({id}): no `provenance` function"));
        for needle in [
            r#"--deny-self-hosted-runners --format json"#,
            r#"built_from="git+https://github.com/$SPL_REPOSITORY@refs/tags/$release""#,
            r#"gh api "repos/$SPL_REPOSITORY" --jq '.default_branch // ""'"#,
            r#"gh api "repos/$SPL_REPOSITORY/git/matching-refs/heads/release/""#,
            r"grep -E '^release/[0-9]{4}(-[0-9]{2}){4}-utc$'",
            r#"gh api "repos/$SPL_REPOSITORY/compare/$commit...$branch" --jq '.status'"#,
            r#"[ "$status" = identical ] || [ "$status" = ahead ]"#,
        ] {
            assert!(text.contains(needle), "{file} ({id}): no {needle}");
        }
    }
    #[cfg(unix)]
    crate::release_cut::an_archive_built_from_a_commit_no_guarded_branch_holds_never_runs();
}
