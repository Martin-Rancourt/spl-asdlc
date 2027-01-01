//! The setup files a project copies (`docs/setup/templates/`) and this
//! repository's own (its method configuration): each is
//! read by the parser that reads it in production, never by a copy of its
//! rules.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

use spl_asdlc::config::Config;
use spl_asdlc::method::{business_rules, contract};
use yaml_rust2::YamlLoader;

#[path = "support/template.rs"]
mod template;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn cli(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_spl-asdlc"))
        .args(args)
        .current_dir(root())
        .output()
        .unwrap()
}

/// The first fenced block of `lang` in a document.
fn fenced(text: &str, lang: &str) -> String {
    let open = format!("```{lang}\n");
    let start = text.find(&open).expect("a fenced block") + open.len();
    let end = start + text[start..].find("```").expect("the block is closed");
    text[start..end].to_string()
}

const TOML: &str = template::PATH;
const RULE: &str = "docs/setup/templates/business-rule.md";
const TICKET: &str = "docs/setup/templates/ticket.md";

// ---- the templates ----

/// The template as written is the configuration with no optional step: no PR review, the
/// release cycle with no QA angle, no channel.
#[test]
fn the_configuration_template_is_valid_as_written_and_light() {
    let c = Config::parse(&read(TOML)).unwrap_or_else(|e| panic!("{TOML}: {e}"));
    assert_eq!(c.product.name, "acme");
    assert_eq!(c.product.repository, "example-org/acme");
    assert!(!c.review.angle_possible(), "no PR review (spec 04 §11)");
    assert!(c.review.coordinators.is_empty());
    assert!(
        c.release.angles.is_empty(),
        "the GO rests on the release CI"
    );
    assert!(c.release.coordinators.is_empty());
    assert!(c.notify.is_empty(), "no channel is configured by default");
    // No PR review is said, never assumed: without `angles = []` the file is
    // refused.
    let absent = read(TOML).replacen("\nangles = []", "\n# angles = []", 1);
    let errs = Config::parse(&absent).expect_err("absent angles are refused");
    assert!(errs.to_string().contains("review.angles"), "{errs}");
    // Every project has the release cycle: without its section the file is
    // refused.
    let start = read(TOML).find("\n[release]").unwrap();
    let end = start + read(TOML)[start..].find("\n# [bridge]").unwrap();
    let without = format!("{}{}", &read(TOML)[..start], &read(TOML)[end..]);
    let errs = Config::parse(&without).expect_err("no [release] is refused");
    assert!(
        errs.to_string()
            .contains("the [release] section is required"),
        "{errs}"
    );
}

fn parse(text: &str) -> Config {
    Config::parse(text).unwrap_or_else(|e| panic!("{e}\n{text}"))
}

/// Each layer the template's comments describe, added as they say, gives a
/// valid file with that layer on: alone, then on top of the others.
#[test]
fn each_layer_of_the_configuration_template_is_valid() {
    let light = template::light();

    let c = parse(&template::pr_review(&light));
    assert!(c.review.angle_possible());
    assert_eq!(c.review.coordinators, ["coordinator-login"]);
    let angles: Vec<(&str, usize)> = c
        .review
        .angles
        .iter()
        .map(|a| (a.key.as_str(), a.paths.len()))
        .collect();
    assert_eq!(
        angles,
        [("maintainability", 1), ("security", 2), ("design", 0)],
        "one angle on every PR (`*`), one on its paths, one by its ticket label only"
    );
    assert!(c.release.angles.is_empty(), "the layers are independent");

    let c = parse(&template::release_angles(&light));
    assert!(!c.review.angle_possible(), "the layers are independent");
    let keys: Vec<&str> = c.release.angles.iter().map(|a| a.key.as_str()).collect();
    assert_eq!(keys, ["security", "product"]);
    assert_eq!(c.release.coordinators, ["coordinator-login"]);

    let c = parse(&template::full());
    assert!(c.review.angle_possible());
    assert_eq!(c.review.coordinators, ["coordinator-login"]);
    assert_eq!(c.release.angles.len(), 2);
    assert_eq!(c.release.coordinators, ["coordinator-login"]);
}

#[test]
fn config_check_accepts_the_configuration_template() {
    let out = cli(&["config", "check", "--file", TOML]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
}

#[test]
fn the_configuration_template_names_the_example_callers() {
    let c = parse(&template::full());
    for wf in [
        &c.release.cut_workflow,
        &c.release.gate_workflow,
        &c.release.gate_rerun_workflow,
        &c.release.publish_workflow,
    ] {
        assert!(
            root().join("docs/setup/examples").join(wf).is_file(),
            "no example caller {wf}"
        );
    }
}

#[test]
fn the_configuration_template_names_its_identities_by_placeholder() {
    let text = read(TOML);
    for placeholder in ["owner-handle", "coordinator-login", "example-org/acme"] {
        assert!(text.contains(placeholder), "{placeholder}");
    }
}

#[test]
fn the_rule_template_is_a_valid_rule_file_under_its_ids_name() {
    let text = read(RULE);
    // Copied to `.spl-asdlc/business-rules/K7QF-signed-exports.md`, it is a rule.
    let path = format!("{}/K7QF-signed-exports.md", business_rules::REGISTRY_DIR);
    let rule =
        business_rules::parse_rule_file(&path, &text).unwrap_or_else(|e| panic!("{RULE}: {e}"));
    assert_eq!(rule.id, "K7QF");
    assert_eq!(rule.status, business_rules::RuleStatus::Proposed);
    assert!(business_rules::is_rule_file(&path));
    assert_eq!(
        business_rules::registry_ids(&[path]),
        BTreeSet::from(["K7QF".to_string()])
    );
    // Under its template name it is not one: the name is the id.
    assert!(business_rules::parse_rule_file(RULE, &text).is_err());
    // The spec documents the template.
    let spec = read("docs/reference/02-business-rules.md");
    assert!(
        spec.contains("templates/business-rule.md"),
        "spec 02 names the template"
    );
}

#[test]
fn the_ticket_template_is_the_template_of_spec_01() {
    let spec = read("docs/reference/01-ticket-contract.md");
    assert_eq!(read(TICKET), fenced(&spec, "markdown"));
}

#[test]
fn the_ticket_template_passes_the_refinement_gate_as_written() {
    let text = read(TICKET);
    assert!(
        contract::missing_from_contract(&text).is_empty(),
        "{:?}",
        contract::missing_from_contract(&text)
    );
    let out = cli(&["ticket", "check", "--description", TICKET]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
}

#[test]
fn an_unedited_business_rules_placeholder_is_read_as_a_rule_never_as_none() {
    // The gate reads structure, not prose: the skeleton passes it. Its
    // Business rules placeholder is not a declaration of absence, so a
    // ticket whose author forgot to replace it is held for a rule the
    // registry lacks, never waved through (spec 02 invariant 7).
    let text = read(TICKET);
    assert!(business_rules::new_rule_statement(&text).is_some());
}

// ---- the process page and the agent file (BR-ASDLC-026..028) ----

const PROCESS: &str = "docs/agents/process.md";
const AGENTS: &str = "docs/setup/templates/AGENTS.md";

#[test]
fn implementation_carries_the_complete_contracts_of_duplicates() {
    let page = read(PROCESS);
    for requirement in [
        "every item marked as a duplicate",
        "description, acceptance criteria and business rules",
    ] {
        assert!(page.contains(requirement), "{PROCESS} says {requirement:?}");
    }
}

#[test]
fn a_question_for_the_owner_goes_through_the_trackers_decision_requests() {
    let page = read(PROCESS);
    // One place says how to ask, and refinement and implementation send to it.
    assert!(page.contains("## Ask the owner"), "{PROCESS}");
    for said in [
        "On a tracker with decision requests (Livela)",
        "`request_decision`",
        "Never ask only in a comment that lists the questions",
        "On a tracker without decision requests (Linear)",
        "with the escalation label (`release.escalation_label`",
    ] {
        assert!(page.contains(said), "{PROCESS} says {said:?}");
    }
    let refine = page
        .split("## Refine a ticket")
        .nth(1)
        .and_then(|s| s.split("## Ask the owner").next())
        .expect("a refine section");
    assert!(
        refine.contains("\"Ask the owner\""),
        "refinement asks the owner that way"
    );
    assert!(
        !refine.contains("write a comment that lists the questions"),
        "refinement never asks by a comment alone"
    );
    let implement = page
        .split("## Implement a ticket")
        .nth(1)
        .and_then(|s| s.split("## The design step").next())
        .expect("an implement section");
    assert!(
        implement.contains("\"Ask the owner\""),
        "implementation asks the owner that way"
    );
}

#[test]
fn the_agent_file_template_points_to_the_process_page_and_lets_it_win() {
    let agents = read(AGENTS);
    assert!(agents.contains("`.spl-asdlc/process.md`"), "{agents}");
    assert!(agents.contains("never edited here"), "{agents}");
    assert!(agents.contains("the page wins"), "{agents}");
    assert!(
        agents.contains("## This project"),
        "room for the project's own instructions"
    );
    // The page says where it lives, that it is never edited, and that it
    // wins over the agent file.
    let page = read(PROCESS);
    for said in [
        "`.spl-asdlc/process.md`",
        "Never edit it",
        "`AGENTS.md`",
        "this page wins",
    ] {
        assert!(page.contains(said), "{PROCESS} says {said:?}");
    }
    // The setup says how to install and refresh it, from the pinned ref.
    let setup = read("docs/setup/repository.md");
    assert!(setup.contains("**The process page**"), "repository.md");
    assert!(
        setup.contains("raw.githubusercontent.com/<owner>/spl-asdlc/v1/docs/agents/process.md"),
        "repository.md gives the command"
    );
    assert!(setup.contains("templates/AGENTS.md"), "repository.md");
}

#[test]
fn the_process_page_names_every_optional_step_by_its_configuration_key() {
    let page = read(PROCESS);
    assert!(page.contains("read `.spl-asdlc/config.toml`"), "{PROCESS}");
    assert!(page.contains("skip the steps it leaves out"), "{PROCESS}");
    // Each optional step of the template, by the keys that add it.
    for key in ["[[review.angles]]", "[[release.angles]]", "angles = []"] {
        assert!(page.contains(key), "{PROCESS} names {key}");
    }
    let template = read(TOML);
    for key in ["[[review.angles]]", "[[release.angles]]"] {
        assert!(template.contains(key), "{TOML} names {key}");
    }
    // The page is the method's: the bridge's items carry the other
    // protocols, the page points to them by their section.
    assert!(page.contains("`## Protocol`"), "{PROCESS}");
}

/// Every Markdown and YAML file under `dir`, recursively.
fn texts_under(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            texts_under(&p, out);
        } else if matches!(
            p.extension().and_then(|x| x.to_str()),
            Some("md" | "yml" | "toml")
        ) {
            out.push(p);
        }
    }
}

#[test]
fn no_page_of_the_method_speaks_of_flows_or_levels() {
    // One procedure (BR-ASDLC-027): a configuration enables steps, it never
    // picks a flow, a mode or a level.
    let mut files = vec![root().join("README.md")];
    for dir in ["docs", ".github/workflows"] {
        texts_under(&root().join(dir), &mut files);
    }
    let mut found = Vec::new();
    for f in &files {
        let text = std::fs::read_to_string(f).unwrap().to_lowercase();
        for kind in ["light", "standard", "full", "heavy"] {
            for what in ["flow", "mode", "level"] {
                let phrase = format!("{kind} {what}");
                if text.contains(&phrase) {
                    found.push(format!("{}: {phrase}", f.display()));
                }
            }
            let bold = format!("**{kind}**");
            if text.contains(&bold) {
                found.push(format!("{}: {bold}", f.display()));
            }
        }
        if text.contains("flux") {
            found.push(format!("{}: flux", f.display()));
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}

// ---- this repository's own files ----

#[test]
fn this_repositorys_release_tags_are_the_existing_ones() {
    // Tags are `v<X.Y.Z>` (the existing ones, and the tag binaries.yml
    // builds), and its candidates `v<X.Y.Z>-rc.<N>` (BR-ASDLC-023).
    let config: toml::Value = toml::from_str(&read(".spl-asdlc/config.toml")).unwrap();
    assert_eq!(
        config["release"]["release_tag"].as_str(),
        Some("v{version}")
    );
    assert_eq!(
        config["release"]["candidate_tag"].as_str(),
        Some("v{version}-rc.{rc}")
    );
    assert_eq!(config["tracker"]["kind"].as_str(), Some("livela"));
    let binaries = read(".github/workflows/binaries.yml");
    assert!(
        binaries.contains(r#"release="$TAG""#)
            && binaries.contains(r#"test "v$version" = "$release""#),
        "binaries.yml builds v<X.Y.Z> tags (and their candidates, attaching nothing)"
    );
}

#[test]
fn the_default_changelog_sections_are_the_allowed_title_types() {
    // REQ-CI-016, for a project of the method: `release prepare` lists
    // every type a PR title may carry, so none ships in silence.
    let text = read(".github/workflows/asdlc-pr-title.yml");
    let doc = YamlLoader::load_from_str(&text).unwrap().remove(0);
    let allowed: Vec<String> = doc["on"]["workflow_call"]["inputs"]["allowed-types"]["default"]
        .as_str()
        .unwrap()
        .split(',')
        .map(|t| t.trim().to_string())
        .collect();
    let mut sections: Vec<String> = spl_asdlc::config::default_changelog_sections()
        .into_iter()
        .map(|s| s.kind)
        .collect();
    sections.sort();
    let mut allowed_sorted = allowed.clone();
    allowed_sorted.sort();
    assert_eq!(sections, allowed_sorted);
}

// ---- the examples' action references ----

/// Every `spl-asdlc/actions/<name>@<ref>` in the files under `dir`, with the
/// file it is in.
fn action_refs_under(dir: &str) -> Vec<(String, String, String)> {
    let mut files = Vec::new();
    texts_under(&root().join(dir), &mut files);
    files.sort();
    let mut found = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        let rel = f.strip_prefix(root()).unwrap().display().to_string();
        let needle = "spl-asdlc/actions/";
        let mut rest = text.as_str();
        while let Some(i) = rest.find(needle) {
            rest = &rest[i + needle.len()..];
            let end = rest
                .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`'))
                .unwrap_or(rest.len());
            let (name, git_ref) = rest[..end]
                .split_once('@')
                .unwrap_or_else(|| panic!("{rel}: an action with no ref: {}", &rest[..end]));
            found.push((rel.clone(), name.to_string(), git_ref.to_string()));
        }
    }
    found
}

fn git_has(object: &str) -> bool {
    Command::new("git")
        .args(["cat-file", "-e", object])
        .current_dir(root())
        .output()
        .expect("git runs")
        .status
        .success()
}

/// An example names an action at a ref a project can resolve: a ref of this
/// repository that carries that action (ASDLC-C8M2). It reads the release
/// tags, which a shallow clone lacks, so it runs on purpose: pr.yml's test
/// job fetches the whole history and runs it with `--ignored`, where a
/// missing ref is a failure, never a pass.
#[test]
#[ignore = "needs this repository's release tags: pr.yml's test job runs it"]
fn every_action_ref_in_the_examples_resolves_to_a_ref_that_contains_that_action() {
    let refs = action_refs_under("docs/setup/examples");
    assert!(
        refs.iter().any(|(_, name, _)| name == "host-slot"),
        "the examples name host-slot: {refs:?}"
    );
    let mut wrong = Vec::new();
    for (file, name, git_ref) in &refs {
        if !git_has(&format!("{git_ref}^{{commit}}")) {
            wrong.push(format!(
                "{file}: {name}@{git_ref}: no such ref in this clone (git fetch --tags?)"
            ));
        } else if !git_has(&format!("{git_ref}:actions/{name}/action.yml")) {
            wrong.push(format!(
                "{file}: {name}@{git_ref}: that ref has no actions/{name}/action.yml"
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The test above is ignored by default: pr.yml runs it by its exact name, so
/// a rename that forgot the workflow would run nothing and pass.
#[test]
fn pr_yml_runs_the_examples_action_refs_test_by_its_name() {
    let pr = read(".github/workflows/pr.yml");
    assert!(
        pr.contains(
            "--ignored --exact every_action_ref_in_the_examples_resolves_to_a_ref_that_contains_that_action"
        ),
        "pr.yml's test job runs the ignored test by its name"
    );
    assert!(pr.contains("fetch-depth: 0"), "with the tags it needs");
}
