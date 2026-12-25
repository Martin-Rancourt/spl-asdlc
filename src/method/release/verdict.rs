//! The coordinator's verdict (`docs/reference/06-qa-report.md`, "The
//! verdict"): the file the coordinator of a release candidate commits once
//! every angle report of the candidate is merged. It judges each finding of
//! those reports once, accepted or rejected (a rejection always with its
//! reason), says what was checked between the angles, and gives `go` or
//! `hold` for the candidate. The bridge files tickets from the accepted
//! findings only, and the GO of a candidate with QA angles needs its merged
//! verdict `go`.
//!
//! Like a report, the verdict names no person and no agent: its `item` key
//! and its commit's author say who (BR-ASDLC-001).

use std::collections::BTreeSet;

use serde_json::Value;

use super::report::{self, Finding, ReleaseContext};

pub const SCHEMA: &str = "spl-asdlc/qa-verdict/2";
pub const PREVIOUS_SCHEMA: &str = "spl-asdlc/qa-verdict/1";

/// The reserved key of the verdict among the files of `release.record`: no
/// release angle may take it (its branch would be the verdict's).
pub const KEY: &str = "consolidation";

/// The path of a candidate's verdict: `release.record` rendered for the
/// candidate, with the reserved key.
pub fn path(record_template: &str, candidate: &str) -> String {
    report::report_path(record_template, candidate, KEY)
}

/// The coordinator's `go` or `hold` for the candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Call {
    Go,
    Hold,
}

impl Call {
    pub fn name(self) -> &'static str {
        match self {
            Call::Go => "go",
            Call::Hold => "hold",
        }
    }
}

/// One finding as the coordinator judged it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judgment {
    pub angle: String,
    pub id: String,
    pub accepted: bool,
    /// For an accepted finding: whether it must be fixed before the release
    /// ships. A rejected one is never blocking.
    pub blocking: bool,
    pub priority: Option<crate::tracker::Priority>,
    /// The consolidation's own `irreversible_risk` for a schema 4 finding,
    /// with a reason when it differs from the report's: the candidate test
    /// then reads this one instead of the angle's.
    pub irreversible_risk: Option<bool>,
    /// Why: required for a rejected finding, optional for an accepted one.
    pub reason: Option<String>,
    pub class: Option<String>,
    pub variants: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    pub candidate: String,
    pub release_policy: bool,
    /// The key of the coordination item the verdict answers.
    pub item: String,
    pub call: Call,
    pub between_angles: String,
    pub judgments: Vec<Judgment>,
}

impl Judgment {
    /// The finding's release context as the consolidation judged it: the
    /// report's, with the judgment's `irreversible_risk` and `priority` when
    /// it gives them.
    pub fn context(&self, context: &ReleaseContext) -> ReleaseContext {
        let mut context = context.clone();
        if let Some(risk) = self.irreversible_risk {
            context.irreversible_risk = risk;
        }
        if let Some(priority) = self.priority {
            context.priority = priority;
        }
        context
    }
}

impl Verdict {
    /// The accepted findings, in the verdict's order.
    pub fn accepted(&self) -> impl Iterator<Item = &Judgment> {
        self.judgments.iter().filter(|j| j.accepted)
    }
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Parse and validate a verdict for `candidate` against the findings of the
/// candidate's merged reports, `(angle, finding)`: every one of them judged
/// exactly once, none unknown. Every violation is listed.
pub fn validate(
    text_of_file: &str,
    candidate: &str,
    findings: &[(String, Finding)],
) -> Result<Verdict, Vec<String>> {
    let (mut v, judged, mut errors) = read(text_of_file, candidate)?;
    if let Some(v) = &mut v {
        apply_release_policy(v, findings, &mut errors);
    }
    let known: BTreeSet<(&str, &str)> = findings
        .iter()
        .map(|(a, f)| (a.as_str(), f.id.as_str()))
        .collect();
    let judged: BTreeSet<(&str, &str)> = judged
        .iter()
        .map(|(a, id)| (a.as_str(), id.as_str()))
        .collect();
    for (a, id) in judged.difference(&known) {
        errors.push(format!(
            "the finding `{id}` of the angle `{a}` is in no merged report of {candidate}"
        ));
    }
    for (a, id) in known.difference(&judged) {
        errors.push(format!(
            "the finding `{id}` of the angle `{a}` is not judged: accept or reject it"
        ));
    }
    match (v, errors.is_empty()) {
        (Some(v), true) => Ok(v),
        _ => Err(errors),
    }
}

/// Apply the candidate test even when a coordinator asks for a broader hold.
pub fn apply_release_policy(
    v: &mut Verdict,
    findings: &[(String, Finding)],
    errors: &mut Vec<String>,
) {
    let mut current = v.release_policy;
    for j in &mut v.judgments {
        if let Some((_, f)) = findings.iter().find(|(a, f)| a == &j.angle && f.id == j.id) {
            if let Some(context) = &f.release_context {
                current = true;
                if j.accepted
                    && (j.blocking != f.blocking
                        || j.priority.is_some_and(|p| p != context.priority)
                        || j.irreversible_risk
                            .is_some_and(|r| r != context.irreversible_risk))
                    && j.reason.is_none()
                {
                    errors.push(format!(
                        "{}: changing blocking, priority or irreversible_risk requires a reason",
                        j.id
                    ));
                }
                j.blocking &= j.context(context).may_block();
            }
        }
    }
    if current && !v.judgments.iter().any(|j| j.blocking) {
        v.call = Call::Go;
    }
}

/// Parse a verdict on its own: the schema and every rule that needs no
/// report. A merged verdict is read with it.
pub fn parse(text_of_file: &str, candidate: &str) -> Result<Verdict, Vec<String>> {
    match read(text_of_file, candidate)? {
        (Some(v), _, errors) if errors.is_empty() => Ok(v),
        (_, _, errors) => Err(errors),
    }
}

/// The verdict when it is whole, the `(angle, id)` of every finding it
/// judges, and every violation found without the reports.
#[allow(clippy::type_complexity)]
fn read(
    text_of_file: &str,
    candidate: &str,
) -> Result<(Option<Verdict>, Vec<(String, String)>, Vec<String>), Vec<String>> {
    let v: Value = serde_json::from_str(text_of_file)
        .map_err(|e| vec![format!("the verdict is not JSON: {e}")])?;
    if !v.is_object() {
        return Err(vec!["the verdict is not a JSON object".into()]);
    }
    let mut errors = Vec::new();
    if !matches!(
        v.get("schema").and_then(Value::as_str),
        Some(SCHEMA | PREVIOUS_SCHEMA)
    ) {
        errors.push(format!(
            "`schema` must be \"{SCHEMA}\", got {:?}",
            v.get("schema").and_then(Value::as_str)
        ));
    }
    match text(&v, "candidate") {
        Some(c) if c == candidate => {}
        other => errors.push(format!(
            "`candidate` must be \"{candidate}\", got {other:?}"
        )),
    }
    let item = text(&v, "item");
    if item.is_none() {
        errors.push("`item` is missing: name the key of the coordination item".into());
    }
    let call = match v.get("verdict").and_then(Value::as_str) {
        Some("go") => Some(Call::Go),
        Some("hold") => Some(Call::Hold),
        _ => {
            errors.push("`verdict` must be \"go\" or \"hold\"".into());
            None
        }
    };
    let between_angles = text(&v, "between_angles");
    if between_angles.is_none() {
        errors.push(
            "`between_angles` is empty: say what was checked across the angles' reports".into(),
        );
    }
    let mut judgments = Vec::new();
    let mut seen = BTreeSet::new();
    match v.get("findings").and_then(Value::as_array) {
        None => {
            errors.push("`findings` must be a list (empty when no angle found anything)".into())
        }
        Some(list) => {
            for (i, f) in list.iter().enumerate() {
                let at = format!("findings[{i}]");
                let angle = text(f, "angle");
                let id = text(f, "id");
                if angle.is_none() {
                    errors.push(format!("{at}.angle is missing"));
                }
                if id.is_none() {
                    errors.push(format!("{at}.id is missing"));
                }
                let accepted = match f.get("decision").and_then(Value::as_str) {
                    Some("accepted") => Some(true),
                    Some("rejected") => Some(false),
                    _ => {
                        errors.push(format!(
                            "{at}.decision must be \"accepted\" or \"rejected\""
                        ));
                        None
                    }
                };
                let class = report::optional_class(f, &at, false, &mut errors);
                let variants = report::optional_variants(f, &at, false, &mut errors);
                let priority = f.get("priority").and_then(report::priority);
                if f.get("priority").is_some() && priority.is_none() {
                    errors.push(format!("{at}.priority must be urgent, high or normal"));
                }
                let irreversible_risk = f.get("irreversible_risk").and_then(Value::as_bool);
                if f.get("irreversible_risk").is_some() && irreversible_risk.is_none() {
                    errors.push(format!("{at}.irreversible_risk must be true or false"));
                }
                let reason = text(f, "reason");
                let blocking = f.get("blocking").and_then(Value::as_bool);
                match accepted {
                    Some(true) if blocking.is_none() => {
                        errors.push(format!(
                            "{at}.blocking must be true or false for an accepted finding"
                        ));
                    }
                    Some(false) if reason.is_none() => {
                        errors.push(format!("{at}: a rejected finding says its `reason`"));
                    }
                    Some(false) if blocking == Some(true) => {
                        errors.push(format!("{at}: a rejected finding is not blocking"));
                    }
                    _ => {}
                }
                if let (Some(angle), Some(id), Some(accepted)) = (angle, id, accepted) {
                    if !seen.insert((angle.clone(), id.clone())) {
                        errors.push(format!("{at}: `{id}` of `{angle}` is judged twice"));
                        continue;
                    }
                    judgments.push(Judgment {
                        angle,
                        id,
                        accepted,
                        priority,
                        irreversible_risk,
                        blocking: accepted && blocking == Some(true),
                        reason,
                        class,
                        variants,
                    });
                }
            }
        }
    }
    if call == Some(Call::Go) {
        let blocking: Vec<&str> = judgments
            .iter()
            .filter(|j| j.blocking)
            .map(|j| j.id.as_str())
            .collect();
        if !blocking.is_empty() {
            errors.push(format!(
                "a `go` verdict carries no accepted blocking finding: {} (the verdict is `hold`)",
                blocking.join(", ")
            ));
        }
    }
    let judged = judgments
        .iter()
        .map(|j| (j.angle.clone(), j.id.clone()))
        .collect();
    let verdict = match (item, call, between_angles) {
        (Some(item), Some(call), Some(between_angles)) => Some(Verdict {
            candidate: candidate.to_string(),
            release_policy: v.get("schema").and_then(Value::as_str) == Some(SCHEMA),
            item,
            call,
            between_angles,
            judgments,
        }),
        _ => None,
    };
    Ok((verdict, judged, errors))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn finding(id: &str, blocking: bool) -> Finding {
        Finding {
            id: id.into(),
            blocking,
            release_context: None,
            summary: "s".into(),
            anchor: "a".into(),
            evidence: "e".into(),
            testable: false,
            class: None,
            variants: Vec::new(),
            proposed_test: None,
        }
    }

    fn reports() -> Vec<(String, Finding)> {
        vec![
            ("security".into(), finding("security-1", true)),
            ("product".into(), finding("product-1", false)),
        ]
    }

    fn good() -> Value {
        json!({
            "schema": SCHEMA,
            "candidate": "acme-v1.2.0-rc.1",
            "item": "ABC-9",
            "verdict": "hold",
            "between_angles": "The login change against both reports.",
            "findings": [
                {"angle": "security", "id": "security-1", "decision": "accepted", "blocking": true},
                {"angle": "product", "id": "product-1", "decision": "rejected", "reason": "Works as designed."}
            ]
        })
    }

    fn check(v: &Value) -> Result<Verdict, Vec<String>> {
        validate(&v.to_string(), "acme-v1.2.0-rc.1", &reports())
    }

    #[test]
    fn coordinator_metadata_is_optional_and_validated_when_present() {
        let mut v = good();
        assert!(check(&v).is_ok());
        v["findings"][0]["class"] = json!("Authorization binds the target");
        v["findings"][0]["variants"] = json!(["other field at src/b.rs:2"]);
        let verdict = check(&v).unwrap();
        assert_eq!(
            verdict.judgments[0].class.as_deref(),
            Some("Authorization binds the target")
        );
        assert_eq!(verdict.judgments[0].variants, ["other field at src/b.rs:2"]);
        v["findings"][0]["class"] = json!(false);
        assert!(check(&v).unwrap_err().iter().any(|e| e.contains(".class")));
        v["findings"][0].as_object_mut().unwrap().remove("class");
        v["findings"][0]["variants"] = json!(["valid", 42]);
        assert!(
            check(&v)
                .unwrap_err()
                .iter()
                .any(|e| e.contains(".variants"))
        );
    }

    #[test]
    fn a_complete_verdict_is_valid_and_files_only_the_accepted_findings() {
        let v = check(&good()).unwrap();
        assert_eq!(v.call, Call::Hold);
        assert_eq!(v.item, "ABC-9");
        let accepted: Vec<&str> = v.accepted().map(|j| j.id.as_str()).collect();
        assert_eq!(accepted, vec!["security-1"]);
        assert!(v.judgments[0].blocking);
        assert!(!v.judgments[1].blocking);
    }

    #[test]
    fn a_rejection_needs_its_reason() {
        let mut v = good();
        v["findings"][1]["reason"] = json!("  ");
        let e = check(&v).unwrap_err();
        assert!(e.iter().any(|e| e.contains("says its `reason`")), "{e:?}");
    }

    #[test]
    fn every_finding_is_judged_once_and_none_is_unknown() {
        let mut v = good();
        v["findings"] = json!([
            {"angle": "security", "id": "security-1", "decision": "accepted", "blocking": true},
            {"angle": "security", "id": "security-1", "decision": "accepted", "blocking": true},
            {"angle": "ux", "id": "ux-1", "decision": "rejected", "reason": "r"}
        ]);
        let e = check(&v).unwrap_err();
        assert!(e.iter().any(|e| e.contains("judged twice")), "{e:?}");
        assert!(
            e.iter()
                .any(|e| e.contains("`ux-1`") && e.contains("no merged report")),
            "{e:?}"
        );
        assert!(
            e.iter()
                .any(|e| e.contains("`product-1`") && e.contains("not judged")),
            "{e:?}"
        );
    }

    #[test]
    fn a_go_carries_no_accepted_blocking_finding() {
        let mut v = good();
        v["verdict"] = json!("go");
        let e = check(&v).unwrap_err();
        assert!(
            e.iter()
                .any(|e| e.contains("security-1") && e.contains("`go`")),
            "{e:?}"
        );
        v["findings"][0]["blocking"] = json!(false);
        assert_eq!(check(&v).unwrap().call, Call::Go);
    }

    #[test]
    fn an_accepted_finding_says_whether_it_blocks() {
        let mut v = good();
        v["findings"][0].as_object_mut().unwrap().remove("blocking");
        let e = check(&v).unwrap_err();
        assert!(
            e.iter()
                .any(|e| e.contains("blocking must be true or false")),
            "{e:?}"
        );
    }

    #[test]
    fn the_schema_candidate_item_and_between_angles_are_required() {
        let v = json!({"schema": "x", "candidate": "other", "verdict": "maybe", "findings": []});
        let e = check(&v).unwrap_err();
        for want in [
            "`schema`",
            "`candidate`",
            "`item`",
            "`verdict`",
            "`between_angles`",
        ] {
            assert!(e.iter().any(|e| e.contains(want)), "{want}: {e:?}");
        }
    }

    #[test]
    fn a_candidate_with_no_finding_takes_an_empty_list() {
        let v = json!({
            "schema": SCHEMA, "candidate": "acme-v1.2.0-rc.1", "item": "ABC-9",
            "verdict": "go", "between_angles": "Nothing to cross.", "findings": []
        });
        let ok = validate(&v.to_string(), "acme-v1.2.0-rc.1", &[]).unwrap();
        assert_eq!(ok.call, Call::Go);
    }

    #[test]
    fn the_verdict_lives_beside_the_reports() {
        assert_eq!(
            path(".spl-asdlc/qa/{candidate}", "acme-v1.2.0-rc.1"),
            ".spl-asdlc/qa/acme-v1.2.0-rc.1/consolidation.json"
        );
    }
}

#[cfg(test)]
mod candidate_harm_tests {
    use super::*;
    use crate::method::release::report::ReleaseContext;
    use crate::tracker::Priority;
    use serde_json::json;

    #[test]
    fn consolidation_can_change_priority_with_reason_but_cannot_expand_candidate_holds() {
        let f = Finding {
            id: "security-1".into(),
            blocking: false,
            release_context: Some(ReleaseContext {
                pre_existing: Some(true),
                production_evidence: "v1 checked".into(),
                candidate_changed: true,
                irreversible_risk: true,
                priority: Priority::Urgent,
            }),
            class: None,
            variants: vec![],
            summary: "s".into(),
            anchor: "a".into(),
            evidence: "e".into(),
            testable: false,
            proposed_test: None,
        };
        let mut v = json!({"schema":SCHEMA,"candidate":"v2-rc.1","item":"ABC-2","verdict":"hold","between_angles":"Checked production and impact","findings":[{"angle":"security","id":"security-1","decision":"accepted","blocking":true,"priority":"high","reason":"Compared production: pre-existing; reprioritized"}]});
        let findings = vec![("security".into(), f)];
        let parsed = validate(&v.to_string(), "v2-rc.1", &findings).unwrap();
        assert_eq!(parsed.call, Call::Go);
        assert!(!parsed.judgments[0].blocking);
        assert_eq!(parsed.judgments[0].priority, Some(Priority::High));
        v["findings"][0].as_object_mut().unwrap().remove("reason");
        assert!(validate(&v.to_string(), "v2-rc.1", &findings).is_err());
    }

    /// ASDLC-DU3C: a consolidation judgment that sets irreversible_risk true
    /// with a reason on a candidate-introduced finding holds the GO; the
    /// security angle text states how a data-exposure finding is graded.
    #[test]
    fn a_consolidation_judgment_that_sets_irreversible_risk_with_a_reason_holds_the_go() {
        let f = Finding {
            id: "security-3".into(),
            blocking: false,
            release_context: Some(ReleaseContext {
                pre_existing: Some(false),
                production_evidence: "v1 checked: the bypass is new".into(),
                candidate_changed: true,
                irreversible_risk: false,
                priority: Priority::High,
            }),
            class: None,
            variants: vec![],
            summary: "A new route returns another user's records".into(),
            anchor: "src/api.rs:1".into(),
            evidence: "e".into(),
            testable: false,
            proposed_test: None,
        };
        let findings = vec![("security".into(), f)];
        let mut v = json!({"schema":SCHEMA,"candidate":"v2-rc.1","item":"ABC-2","verdict":"hold","between_angles":"Checked production and impact","findings":[{"angle":"security","id":"security-3","decision":"accepted","blocking":true,"irreversible_risk":true,"class":"A user reads only their own records","variants":[],"reason":"Data exposed to another user cannot be taken back: irreversible harm"}]});
        let parsed = validate(&v.to_string(), "v2-rc.1", &findings).unwrap();
        assert_eq!(parsed.call, Call::Hold);
        assert!(parsed.judgments[0].blocking);
        assert_eq!(parsed.judgments[0].irreversible_risk, Some(true));

        // The override needs its reason.
        let mut no_reason = v.clone();
        no_reason["findings"][0]
            .as_object_mut()
            .unwrap()
            .remove("reason");
        let e = validate(&no_reason.to_string(), "v2-rc.1", &findings).unwrap_err();
        assert!(e.iter().any(|e| e.contains("irreversible_risk")), "{e:?}");

        // Without the override, the angle's irreversible_risk false still
        // makes the hold a go, as before.
        v["findings"][0]
            .as_object_mut()
            .unwrap()
            .remove("irreversible_risk");
        let parsed = validate(&v.to_string(), "v2-rc.1", &findings).unwrap();
        assert_eq!(parsed.call, Call::Go);
        assert!(!parsed.judgments[0].blocking);

        // The override never makes a pre-existing finding block.
        let mut old = findings.clone();
        if let Some(c) = old[0].1.release_context.as_mut() {
            c.pre_existing = Some(true);
        }
        v["findings"][0]["irreversible_risk"] = json!(true);
        let parsed = validate(&v.to_string(), "v2-rc.1", &old).unwrap();
        assert_eq!(parsed.call, Call::Go);

        // A value other than a boolean is refused.
        v["findings"][0]["irreversible_risk"] = json!("yes");
        let e = validate(&v.to_string(), "v2-rc.1", &findings).unwrap_err();
        assert!(
            e.iter().any(|e| e.contains(".irreversible_risk must be")),
            "{e:?}"
        );

        let security = include_str!("../../../docs/agents/angles/security.md");
        assert!(
            security.contains("data exposure") && security.contains("`irreversible_risk: true`"),
            "the security angle states how a data exposure is graded"
        );
    }

    #[test]
    fn a_new_verdict_with_no_findings_cannot_hold() {
        let v = json!({"schema":SCHEMA,"candidate":"v2-rc.1","item":"ABC-2","verdict":"hold","between_angles":"No finding","findings":[]});
        assert_eq!(
            validate(&v.to_string(), "v2-rc.1", &[]).unwrap().call,
            Call::Go
        );
    }
}
