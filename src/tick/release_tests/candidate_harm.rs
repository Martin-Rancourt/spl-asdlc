use super::*;
use serde_json::json;

#[test]
fn only_new_irreversible_harm_blocks_and_serious_findings_are_ready() {
    for (id, pre_existing, risk, priority, blocking, has_fixer) in [
        ("security-1", true, true, "urgent", false, true),
        ("security-2", false, false, "high", false, true),
        ("security-3", false, true, "urgent", true, true),
        ("security-4", false, false, "high", false, false),
        ("security-5", false, false, "normal", false, false),
    ] {
        let mut w = World::new();
        w.config.release.fix_assignee = has_fixer.then(|| "fixer-handle".into());
        w.tracker
            .state
            .borrow_mut()
            .users
            .push(crate::tracker::User {
                id: "u-fixer".into(),
                name: "fixer-handle".into(),
            });
        w.tick();
        let mut f: serde_json::Value = serde_json::from_str(&finding(id, true)).unwrap();
        f["pre_existing"] = json!(pre_existing);
        f["production_evidence"] =
            json!("Checked production v1.1.0; compared the affected scenario");
        f["candidate_changed"] = json!(true);
        f["irreversible_risk"] = json!(risk);
        f["priority"] = json!(if id == "security-2" {
            "normal"
        } else {
            priority
        });
        let report = report_json("security", &f.to_string()).replace("qa-report/3", "qa-report/4");
        let judgment = json!({"angle":"security", "id":id, "decision":"accepted", "blocking":true, "priority":priority, "reason":"Candidate provenance and impact checked; priority confirmed or requalified"});
        w.merged_with_verdict(
            &[(30, "security", &report)],
            Some(verdict_json("hold", &judgment.to_string())),
        );
        w.tick();
        let release = w.release_item();
        let ticket = w
            .tracker
            .list_by_label(LABEL)
            .unwrap()
            .into_iter()
            .find(|i| i.title.starts_with(&format!("Finding {id}")))
            .unwrap();
        assert_eq!(
            ticket.state.status,
            Some(if priority == "normal" {
                Status::Triage
            } else {
                Status::Ready
            })
        );
        assert_eq!(
            ticket.assignee.as_ref().map(|u| u.name.as_str()),
            has_fixer.then_some("fixer-handle")
        );
        assert_eq!(
            w.tracker.priority(&ticket.key),
            Some(if priority == "urgent" {
                Priority::Urgent
            } else if priority == "high" {
                Priority::High
            } else {
                Priority::Normal
            })
        );
        assert_eq!(ticket.labels.contains(&"qa-finding".into()), !blocking);
        assert_eq!(
            crate::method::release::findings::parse_blocker_marker(&ticket.description).is_some(),
            blocking
        );
        let relations = w.tracker.relations(&release.key).unwrap();
        assert_eq!(
            relations.blocked_by.iter().any(|b| b.other == ticket.key),
            blocking
        );
        if !blocking {
            assert!(
                w.tracker
                    .relations(&ticket.key)
                    .unwrap()
                    .related
                    .iter()
                    .any(|r| r.other == release.key)
            );
        }
        let (_, decision) = crate::verbs::status(&w.tick_ctx()).unwrap();
        assert_eq!(
            decision
                .reasons
                .iter()
                .any(|r| r.contains("verdict on the candidate is `hold`")),
            blocking,
            "{:?}",
            decision.reasons
        );
    }
}
