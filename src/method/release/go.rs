//! The GO (`docs/reference/05-release-cycle.md` §8, REQ-REL-066/067): a pure
//! reading of facts others established. Nobody gives it; under the `human`
//! policy the owner's approval is one more condition, never a substitute. A
//! candidate with no QA angle (`release.angles = []`) is judged without the
//! angle condition: its GO rests on the gate and the conditions that involve
//! no angle.

use serde_json::{Value, json};

/// Where one configured angle stands for the latest candidate (REQ-REL-055).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AngleState {
    /// No sub-item: nobody was ever asked, so nothing will close it.
    NotOffered,
    /// Sub-item exists, no PR yet.
    Offered,
    /// Angle PR open.
    InReview,
    Merged,
    /// Report invalid, or the PR closed without merging.
    FailedReview,
}

impl AngleState {
    pub fn name(self) -> &'static str {
        match self {
            AngleState::NotOffered => "not offered",
            AngleState::Offered => "offered",
            AngleState::InReview => "in review",
            AngleState::Merged => "merged",
            AngleState::FailedReview => "failed review",
        }
    }
}

/// Where the coordinator's verdict on the candidate stands (BR-ASDLC-020).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VerdictState {
    /// The candidate has no QA angle, or is a later pass under the lighter
    /// policy that frees no blocking finding: no verdict is asked.
    #[default]
    NotNeeded,
    /// No verdict of the candidate is merged yet.
    Missing,
    /// A verdict PR is merged, but none a release coordinator authored or
    /// approved at its head, nor the bridge merged: it is not the
    /// coordinator's call, so it gives no GO.
    Untrusted,
    /// The merged verdict says `hold`.
    Hold,
    /// The merged verdict says `go`.
    Go,
}

impl VerdictState {
    pub fn name(self) -> &'static str {
        match self {
            VerdictState::NotNeeded => "not needed",
            VerdictState::Missing => "missing",
            VerdictState::Untrusted => "untrusted",
            VerdictState::Hold => "hold",
            VerdictState::Go => "go",
        }
    }
}

/// The facts the GO reads, established by the caller.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GoFacts {
    pub release: String,
    /// `Some(true)` only for a gate run that concluded `success` on the
    /// latest RC; unknown is not green.
    pub gate_green: Option<bool>,
    /// The angles the GO expects, in configuration order, with their state.
    pub angles: Vec<(String, AngleState)>,
    /// The candidate has no QA angle (`release.angles = []`, or the
    /// candidate was recorded while none was configured): an empty `angles`
    /// is then expected, not a round that never ran.
    pub no_qa_angle: bool,
    /// The coordinator's verdict on the candidate.
    pub verdict: VerdictState,
    pub blockers: Vec<String>,
    pub unlinked_blockers: Vec<String>,
    /// Blocking findings whose fix is merged (To Deploy or later) but not in
    /// the candidate, or not known to be: one line each. A finding whose fix
    /// the candidate contains is neither here nor in `blockers`.
    pub fix_gaps: Vec<String>,
    pub tip_gaps: Vec<String>,
    /// The release tag retracted from this candidate, its publication having
    /// failed before deploying: the candidate gets no second GO.
    pub retracted: Option<String>,
    /// The hold label a person put on the release item: the GO is held,
    /// whatever the other facts say, until it is removed.
    pub held: Option<String>,
    pub policy: Policy,
    /// The release's owner forced the GO (ASDLC-BMWU): the angles, the
    /// verdict and the policy are not read. The caller leaves the blocking
    /// findings out of `blockers`, `unlinked_blockers` and `fix_gaps` and
    /// lists them in `carried`.
    pub forced: bool,
    /// Under a forced GO, the open blocking findings the publication
    /// carries to the next release.
    pub carried: Vec<String>,
}

/// Who gives the GO besides the facts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Policy {
    /// The facts alone.
    #[default]
    Computed,
    /// The facts and the owner's approval on the release issue; `None` when
    /// it could not be read, which never passes.
    Human { approved: Option<bool> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoDecision {
    pub go: bool,
    pub release: String,
    pub gate_green: bool,
    pub open_angles: Vec<String>,
    pub missing_angles: Vec<String>,
    pub verdict: VerdictState,
    pub blockers: Vec<String>,
    pub unlinked_blockers: Vec<String>,
    pub fix_gaps: Vec<String>,
    pub tip_gaps: Vec<String>,
    pub retracted: Option<String>,
    pub held: Option<String>,
    pub policy: Policy,
    pub forced: bool,
    pub carried: Vec<String>,
    /// Who forced the GO, set by the caller that read the request.
    pub forced_by: Option<String>,
    /// One English sentence per failing condition; never empty when `go` is false.
    pub reasons: Vec<String>,
}

fn dedup(list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in list {
        if !out.contains(item) {
            out.push(item.clone());
        }
    }
    out
}

/// Compute the GO.
pub fn evaluate(facts: &GoFacts) -> GoDecision {
    let gate_green = facts.gate_green == Some(true);
    let missing_angles: Vec<String> = facts
        .angles
        .iter()
        .filter(|(_, s)| *s == AngleState::NotOffered)
        .map(|(a, _)| a.clone())
        .collect();
    let open_angles: Vec<String> = facts
        .angles
        .iter()
        .filter(|(_, s)| !matches!(s, AngleState::NotOffered | AngleState::Merged))
        .map(|(a, s)| format!("{a} ({})", s.name()))
        .collect();
    let unlinked = dedup(&facts.unlinked_blockers);
    let mut blockers = dedup(&facts.blockers);
    for u in &unlinked {
        if !blockers.contains(u) {
            blockers.push(u.clone());
        }
    }
    let fix_gaps = dedup(&facts.fix_gaps);
    let tip_gaps = dedup(&facts.tip_gaps);

    let mut reasons = Vec::new();
    if !gate_green {
        reasons.push("the CI gate is not green".to_string());
    }
    // A forced GO reads none of the agents' steps (ASDLC-BMWU).
    let qa = !facts.forced;
    if qa && facts.angles.is_empty() && !facts.no_qa_angle {
        reasons.push("the release carries no angle sub-item and no verdict".to_string());
    }
    if qa && !missing_angles.is_empty() {
        reasons.push(format!("angles missing: {}", missing_angles.join(", ")));
    }
    if qa && !open_angles.is_empty() {
        reasons.push(format!("angles not merged: {}", open_angles.join(", ")));
    }
    match facts.verdict {
        _ if !qa => {}
        VerdictState::NotNeeded | VerdictState::Go => {}
        VerdictState::Missing => reasons.push(
            "the coordinator's verdict on the candidate is not merged".to_string(),
        ),
        VerdictState::Untrusted => reasons.push(
            "the merged verdict on the candidate is not the coordinator's: no release coordinator authored it or approved it at its head, and the bridge did not merge it".to_string(),
        ),
        VerdictState::Hold => reasons.push(
            "the coordinator's verdict on the candidate is `hold`: its blocking findings are fixed, then the next candidate is cut".to_string(),
        ),
    }
    if !blockers.is_empty() {
        reasons.push(format!("open blocking issues: {}", blockers.join(", ")));
    }
    if !unlinked.is_empty() {
        reasons.push(format!(
            "findings marked as blocking whose `blocks` relation is missing and could not be re-laid: {}",
            unlinked.join(", ")
        ));
    }
    if !fix_gaps.is_empty() {
        reasons.push(format!(
            "resolved blockers whose fix is not in the candidate (a new candidate that contains it frees them): {}",
            fix_gaps.join("; ")
        ));
    }
    if !tip_gaps.is_empty() {
        reasons.push(format!(
            "the candidate is not the release branch tip: {}",
            tip_gaps.join("; ")
        ));
    }
    if let Some(tag) = &facts.retracted {
        reasons.push(format!(
            "{tag} was retracted from this candidate, its publication having failed before deploying: the next candidate takes it"
        ));
    }
    if let Some(label) = &facts.held {
        reasons.push(format!(
            "the GO is held by the label `{label}` on {}: removing it lets the GO be computed again",
            facts.release
        ));
    }
    match facts.policy {
        // The owner's forced GO is the owner's approval.
        _ if !qa => {}
        Policy::Computed
        | Policy::Human {
            approved: Some(true),
        } => {}
        Policy::Human {
            approved: Some(false),
        } => reasons.push("the owner has not approved the release (GO policy `human`)".to_string()),
        Policy::Human { approved: None } => {
            reasons.push("the owner's approval could not be read (GO policy `human`)".to_string())
        }
    }
    GoDecision {
        go: reasons.is_empty(),
        release: facts.release.clone(),
        gate_green,
        open_angles,
        missing_angles,
        verdict: facts.verdict,
        blockers,
        unlinked_blockers: unlinked,
        fix_gaps,
        tip_gaps,
        retracted: facts.retracted.clone(),
        held: facts.held.clone(),
        policy: facts.policy,
        forced: facts.forced,
        carried: dedup(&facts.carried),
        forced_by: None,
        reasons,
    }
}

impl GoDecision {
    /// The value of the `Blockers-Carried:` line of the HOLD comment and of
    /// `release status`.
    pub fn blockers_carried(&self) -> String {
        if self.blockers.is_empty() {
            "none".to_string()
        } else {
            self.blockers.join(", ")
        }
    }

    /// Every angle has answered: none missing, none still open.
    pub fn every_angle_answered(&self) -> bool {
        self.open_angles.is_empty() && self.missing_angles.is_empty()
    }

    pub fn as_json(&self) -> Value {
        json!({
            "go": self.go,
            "release": self.release,
            "gate_green": self.gate_green,
            "open_angles": self.open_angles,
            "missing_angles": self.missing_angles,
            "verdict": self.verdict.name(),
            "blockers": self.blockers,
            "unlinked_blockers": self.unlinked_blockers,
            "fix_gaps": self.fix_gaps,
            "tip_gaps": self.tip_gaps,
            "retracted": self.retracted,
            "held": self.held,
            "owner_approved": match self.policy {
                Policy::Computed => Value::Null,
                Policy::Human { approved } => json!(approved),
            },
            "blockers_carried": self.blockers_carried(),
            "forced": self.forced,
            "carried": self.carried,
            "reasons": self.reasons,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_good() -> GoFacts {
        GoFacts {
            release: "ABC-100".into(),
            gate_green: Some(true),
            angles: vec![
                ("security".into(), AngleState::Merged),
                ("product".into(), AngleState::Merged),
            ],
            ..GoFacts::default()
        }
    }

    #[test]
    fn the_go_is_computed_when_all_conditions_hold() {
        let d = evaluate(&all_good());
        assert!(d.go, "{:?}", d.reasons);
        assert_eq!(d.blockers_carried(), "none");
    }

    #[test]
    fn a_candidate_with_qa_angles_needs_its_verdict_go() {
        for (verdict, why) in [
            (
                VerdictState::Missing,
                "the coordinator's verdict on the candidate is not merged",
            ),
            (
                VerdictState::Hold,
                "the coordinator's verdict on the candidate is `hold`: its blocking findings are fixed, then the next candidate is cut",
            ),
        ] {
            let d = evaluate(&GoFacts {
                verdict,
                ..all_good()
            });
            assert!(!d.go);
            assert_eq!(d.reasons, vec![why]);
            assert_eq!(d.as_json()["verdict"], verdict.name());
        }
        let d = evaluate(&GoFacts {
            verdict: VerdictState::Go,
            ..all_good()
        });
        assert!(d.go, "{:?}", d.reasons);
    }

    #[test]
    fn a_red_or_unknown_gate_is_not_a_go() {
        for gate in [Some(false), None] {
            let d = evaluate(&GoFacts {
                gate_green: gate,
                ..all_good()
            });
            assert!(!d.go);
            assert_eq!(d.reasons, vec!["the CI gate is not green"]);
        }
    }

    #[test]
    fn a_candidate_whose_release_was_retracted_is_not_a_go() {
        let d = evaluate(&GoFacts {
            retracted: Some("acme-v1.2.0".into()),
            ..all_good()
        });
        assert!(!d.go);
        assert_eq!(
            d.reasons,
            vec![
                "acme-v1.2.0 was retracted from this candidate, its publication having failed before deploying: the next candidate takes it"
            ]
        );
        assert_eq!(d.as_json()["retracted"], "acme-v1.2.0");
    }

    #[test]
    fn a_held_release_is_not_a_go_and_says_by_what() {
        let d = evaluate(&GoFacts {
            held: Some("hold".into()),
            ..all_good()
        });
        assert!(!d.go);
        assert_eq!(
            d.reasons,
            vec![
                "the GO is held by the label `hold` on ABC-100: removing it lets the GO be computed again"
            ]
        );
        assert_eq!(d.as_json()["held"], "hold");
        assert!(evaluate(&all_good()).as_json()["held"].is_null());
    }

    #[test]
    fn an_open_angle_is_not_a_go() {
        let mut f = all_good();
        f.angles[1].1 = AngleState::InReview;
        let d = evaluate(&f);
        assert_eq!(d.reasons, vec!["angles not merged: product (in review)"]);
    }

    #[test]
    fn a_release_missing_a_review_is_not_a_go() {
        let mut f = all_good();
        f.angles[0].1 = AngleState::NotOffered;
        let d = evaluate(&f);
        assert_eq!(d.missing_angles, vec!["security"]);
        assert_eq!(d.reasons, vec!["angles missing: security"]);
    }

    #[test]
    fn a_release_with_no_qa_sub_issue_is_not_a_go() {
        let d = evaluate(&GoFacts {
            angles: vec![],
            ..all_good()
        });
        assert!(
            d.reasons
                .contains(&"the release carries no angle sub-item and no verdict".to_string())
        );
    }

    fn no_qa_angle() -> GoFacts {
        GoFacts {
            angles: vec![],
            no_qa_angle: true,
            ..all_good()
        }
    }

    #[test]
    fn with_no_qa_angle_a_green_gate_is_a_go() {
        let d = evaluate(&no_qa_angle());
        assert!(d.go, "{:?}", d.reasons);
        assert!(d.every_angle_answered());
        assert_eq!(d.blockers_carried(), "none");
    }

    #[test]
    fn with_no_qa_angle_a_red_or_unknown_gate_is_not_a_go() {
        for gate in [Some(false), None] {
            let d = evaluate(&GoFacts {
                gate_green: gate,
                ..no_qa_angle()
            });
            assert!(!d.go);
            assert_eq!(d.reasons, vec!["the CI gate is not green"]);
        }
    }

    #[test]
    fn with_no_qa_angle_the_other_conditions_still_hold_the_go() {
        for facts in [
            GoFacts {
                blockers: vec!["ABC-7".into()],
                ..no_qa_angle()
            },
            GoFacts {
                tip_gaps: vec!["src/a.rs".into()],
                ..no_qa_angle()
            },
            GoFacts {
                policy: Policy::Human {
                    approved: Some(false),
                },
                ..no_qa_angle()
            },
        ] {
            let d = evaluate(&facts);
            assert!(!d.go, "{facts:?}");
            assert_eq!(d.reasons.len(), 1, "{:?}", d.reasons);
        }
    }

    #[test]
    fn a_failed_review_is_not_a_verdict() {
        let mut f = all_good();
        f.angles[0].1 = AngleState::FailedReview;
        assert!(!evaluate(&f).go);
    }

    #[test]
    fn a_blocking_issue_is_not_a_go_and_feeds_blockers_carried() {
        let d = evaluate(&GoFacts {
            blockers: vec!["ABC-7".into(), "ABC-7".into(), "ABC-9".into()],
            ..all_good()
        });
        assert_eq!(d.blockers_carried(), "ABC-7, ABC-9");
        assert_eq!(d.reasons, vec!["open blocking issues: ABC-7, ABC-9"]);
    }

    #[test]
    fn a_finding_marked_but_unlinked_keeps_the_go_false() {
        let d = evaluate(&GoFacts {
            unlinked_blockers: vec!["ABC-8".into()],
            ..all_good()
        });
        assert!(!d.go);
        assert_eq!(d.blockers, vec!["ABC-8"]);
        assert_eq!(d.blockers_carried(), "ABC-8");
    }

    #[test]
    fn a_fix_not_in_the_candidate_or_a_moved_tip_is_not_a_go() {
        assert!(
            !evaluate(&GoFacts {
                fix_gaps: vec!["ABC-3: not in rc".into()],
                ..all_good()
            })
            .go
        );
        let d = evaluate(&GoFacts {
            tip_gaps: vec!["src/a.rs".into()],
            ..all_good()
        });
        assert_eq!(
            d.reasons,
            vec!["the candidate is not the release branch tip: src/a.rs"]
        );
    }

    #[test]
    fn a_blocking_finding_freed_by_the_candidate_is_no_longer_counted_and_a_fix_gap_still_holds() {
        // ASDLC-SEJA: the caller leaves out a blocking finding whose fix is
        // merged and in the candidate, so a release with only such findings
        // is a GO; one whose fix is not in the candidate is a fix gap.
        let freed = evaluate(&GoFacts {
            blockers: Vec::new(),
            fix_gaps: Vec::new(),
            ..all_good()
        });
        assert!(freed.go, "{:?}", freed.reasons);
        let d = evaluate(&GoFacts {
            fix_gaps: vec!["ABC-3: PR #4 is not in v1.2.0-rc.1".into()],
            ..all_good()
        });
        assert!(!d.go);
        assert!(d.blockers.is_empty());
        assert_eq!(
            d.reasons,
            vec![
                "resolved blockers whose fix is not in the candidate (a new candidate that contains it frees them): ABC-3: PR #4 is not in v1.2.0-rc.1"
            ]
        );
    }

    #[test]
    fn a_human_policy_adds_the_owners_approval_and_never_replaces_the_rest() {
        let human = |approved| Policy::Human { approved };
        assert!(
            !evaluate(&GoFacts {
                policy: human(Some(false)),
                ..all_good()
            })
            .go
        );
        assert!(
            evaluate(&GoFacts {
                policy: human(Some(true)),
                ..all_good()
            })
            .go
        );
        assert!(
            !evaluate(&GoFacts {
                policy: human(Some(true)),
                gate_green: None,
                ..all_good()
            })
            .go
        );
        let unread = evaluate(&GoFacts {
            policy: human(None),
            ..all_good()
        });
        assert!(
            !unread.go,
            "an approval that could not be read never passes"
        );
        assert_eq!(
            unread.reasons,
            vec!["the owner's approval could not be read (GO policy `human`)"]
        );
    }

    #[test]
    fn a_forced_go_skips_the_agents_steps_and_never_the_gate_or_the_rest() {
        let forced = |f: GoFacts| GoFacts {
            forced: true,
            carried: vec!["ABC-7".into(), "ABC-7".into()],
            ..f
        };
        let mut skipped = all_good();
        skipped.angles[0].1 = AngleState::NotOffered;
        skipped.angles[1].1 = AngleState::InReview;
        for facts in [
            skipped,
            GoFacts {
                angles: vec![],
                ..all_good()
            },
            GoFacts {
                verdict: VerdictState::Hold,
                ..all_good()
            },
            GoFacts {
                verdict: VerdictState::Missing,
                policy: Policy::Human { approved: None },
                ..all_good()
            },
        ] {
            assert!(!evaluate(&facts).go);
            let d = evaluate(&forced(facts));
            assert!(d.go, "{:?}", d.reasons);
            assert_eq!(d.carried, vec!["ABC-7"]);
            assert_eq!(d.as_json()["forced"], true);
        }
        for facts in [
            GoFacts {
                gate_green: Some(false),
                ..all_good()
            },
            GoFacts {
                gate_green: None,
                ..all_good()
            },
            GoFacts {
                blockers: vec!["ABC-9".into()],
                ..all_good()
            },
            GoFacts {
                tip_gaps: vec!["src/a.rs".into()],
                ..all_good()
            },
            GoFacts {
                retracted: Some("acme-v1.2.0".into()),
                ..all_good()
            },
            GoFacts {
                held: Some("hold".into()),
                ..all_good()
            },
        ] {
            let d = evaluate(&forced(facts.clone()));
            assert!(!d.go, "{facts:?}");
            assert_eq!(d.reasons, evaluate(&facts).reasons);
        }
    }

    #[test]
    fn the_go_decision_serialises_for_the_deployment_guard() {
        let v = evaluate(&GoFacts {
            blockers: vec!["ABC-7".into()],
            ..all_good()
        })
        .as_json();
        assert_eq!(v["go"], false);
        assert_eq!(v["blockers_carried"], "ABC-7");
        assert_eq!(v["release"], "ABC-100");
    }
}
