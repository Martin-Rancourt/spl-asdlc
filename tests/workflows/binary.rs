//! The published binary, as the product's workflows install it (ASDLC-789V).
//! A reusable workflow cannot share a script with another, so each workflow
//! that downloads `spl-asdlc` carries the same `resolve_release` function:
//! a minor line or `latest` is the newest published release that carries
//! the runner's archive and SHA256SUMS. These tests hold every copy to the
//! same text; the copies' behaviour is run in `release_cut.rs`,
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

/// `resolve_release() {` up to its closing `}`, as written in `body`.
fn function(body: &str) -> Option<String> {
    let mut lines = body.lines().skip_while(|l| *l != "resolve_release() {");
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
        let text = function(body)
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
