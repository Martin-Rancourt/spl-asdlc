//! The forced GO (ASDLC-BMWU): the release's owner, a person, asks in the
//! tracker that the latest candidate be published without the steps the
//! agents take (the QA angles, the coordinator's verdict and the blocking
//! findings they raised). The gate, the release note and everything the
//! publication does after the tag (the build, the signature) are never
//! skipped. A forced GO is traced on the release item, which is labelled
//! as published in emergency, and every blocking finding still open is
//! carried to the next release as an urgent ticket related to this one.
//!
//! The request is a comment on the release item that opens with the
//! marker `spl-asdlc:forced-go-request candidate=<tag>`. It counts only for
//! the candidate it names, and only from a person (the tracker says its
//! author is human) whom the configuration names: the configured owner or
//! a configured release coordinator, never the release item's assignee as
//! such, which anyone who writes to the tracker can set (ASDLC-24EF); any
//! other request is refused, once, with its reason on the release item.

use crate::method::texts;
use crate::tracker::{Comment, User};

/// The label of a release published on a forced GO.
pub const EMERGENCY_LABEL: &str = "release/published-in-emergency";

/// The steps a forced GO skips, as the trace names them.
pub const SKIPPED_STEPS: [&str; 3] = [
    "the QA angles of the candidate (the security review included)",
    "the coordinator's verdict",
    "the blocking findings the QA raised",
];

/// The marker that opens the owner's request for a forced GO on `candidate`.
pub fn request_marker(candidate: &str) -> String {
    texts::marker("forced-go-request", &[("candidate", candidate)])
}

/// The marker of the bridge's trace of a forced GO on `candidate`.
pub fn trace_marker(candidate: &str) -> String {
    texts::marker("forced-go", &[("candidate", candidate)])
}

/// The marker of the bridge's refusal of the request comment `comment`.
pub fn refusal_marker(comment: &str) -> String {
    texts::marker("forced-go-refused", &[("comment", comment)])
}

/// The marker of the bridge's note on a finding it carried to the next
/// release.
pub fn carried_marker(release: &str) -> String {
    texts::marker("forced-go-carried", &[("release", release)])
}

/// A request for a forced GO, as the release item's comments give it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// A request that counts: its author, a person who owns the release.
    Accepted { by: User },
    /// A request that does not count, and why; told once on the release.
    Refused {
        comment: String,
        by: String,
        why: String,
    },
}

/// Whether `body` opens with the request marker of any candidate.
fn opens_a_request(body: &str) -> bool {
    let marker = request_marker("x");
    let prefix = texts::token(&marker).trim_end_matches('x');
    let body = body.trim_start();
    body.starts_with(&format!("<!-- {prefix}"))
        || body.starts_with(&format!("`{prefix}"))
        || body.starts_with(prefix)
}

/// Every request comment of the release item judged against `candidate`,
/// oldest first. `owners` are the people who may force the GO: the
/// configured owner and release coordinators (`tracker_verdict::signers`).
pub fn requests(comments: &[Comment], candidate: &str, owners: &[User]) -> Vec<Request> {
    let marker = request_marker(candidate);
    comments
        .iter()
        .filter(|c| !c.by_bridge && opens_a_request(&c.body))
        .map(|c| {
            let by = c.author.clone();
            let name = by.as_ref().map_or("an unknown author".to_string(), |u| u.name.clone());
            let refused = |why: String| Request::Refused {
                comment: c.id.clone(),
                by: name.clone(),
                why,
            };
            if !crate::tick::tracker_verdict::opens_with(&c.body, &marker) {
                return refused(format!(
                    "it does not name the latest candidate, {candidate}: a forced GO counts only for the candidate it names"
                ));
            }
            let Some(by) = by else {
                return refused("the tracker does not say who wrote it".to_string());
            };
            if !owners.iter().any(|o| o.id == by.id) {
                return refused(format!(
                    "{} is not the release's owner: only the release's owner forces its GO",
                    by.name
                ));
            }
            if !c.by_person {
                return refused(format!(
                    "the tracker does not say {} is a person: a forced GO is a person's call, never an agent's",
                    by.name
                ));
            }
            Request::Accepted { by }
        })
        .collect()
}

/// The person whose request forces the GO on `candidate`, if any.
pub fn accepted(requests: &[Request]) -> Option<&User> {
    requests.iter().find_map(|r| match r {
        Request::Accepted { by } => Some(by),
        Request::Refused { .. } => None,
    })
}

/// The bridge's refusal of a request, on the release item.
pub fn refusal_comment(comment: &str, by: &str, why: &str) -> String {
    format!(
        "{}\nThe bridge refuses the forced GO {} asked for: {}. The GO is computed as usual.",
        refusal_marker(comment),
        texts::inert(by),
        texts::inert(why)
    )
}

/// The trace of a forced GO, on the release item, written before the
/// release is tagged: who forced it, when, on which candidate, which steps
/// were skipped and which blocking findings are carried.
pub fn trace_comment(by: &str, at: &str, candidate: &str, carried: &[String]) -> String {
    let steps: String = SKIPPED_STEPS.iter().map(|s| format!("\n- {s}")).collect();
    let carried = if carried.is_empty() {
        "none".to_string()
    } else {
        carried.join(", ")
    };
    format!(
        "{}\nForced GO on {candidate}, asked by {} at {at}: the release is published in emergency (label `{EMERGENCY_LABEL}`).\n\nSteps skipped:{steps}\n\nStill required, and met: the gate green on {candidate}, the release note written. The publication builds and signs the release as any other.\n\nBlocking findings carried to the next release as urgent tickets: {carried}.",
        trace_marker(candidate),
        texts::inert(by),
    )
}

/// The note on a blocking finding carried to the next release.
pub fn carried_comment(release: &str, version: &str) -> String {
    format!(
        "{}\nThe release {version} was published on a forced GO without this finding's fix: this ticket no longer blocks {release} and is carried, urgent, to the next release. Its fix targets the default branch now.",
        carried_marker(release)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(id: &str) -> User {
        User {
            id: id.into(),
            name: id.into(),
        }
    }

    fn comment(id: &str, by: &str, person: bool, body: &str) -> Comment {
        Comment {
            id: id.into(),
            author: Some(user(by)),
            by_bridge: false,
            by_person: person,
            body: body.into(),
        }
    }

    const RC: &str = "acme-v1.2.0-rc.2";

    fn ask(rc: &str) -> String {
        format!("{}\nShip it now.", request_marker(rc))
    }

    #[test]
    fn the_owner_a_person_forces_the_go_on_the_candidate_named() {
        let r = requests(
            &[comment("c1", "owner", true, &ask(RC))],
            RC,
            &[user("owner")],
        );
        assert_eq!(accepted(&r), Some(&user("owner")));
        let visible = format!("`{}`\nShip it.", texts::token(&request_marker(RC)));
        let r = requests(
            &[comment("c1", "owner", true, &visible)],
            RC,
            &[user("owner")],
        );
        assert_eq!(accepted(&r), Some(&user("owner")));
    }

    #[test]
    fn an_agent_another_person_or_another_candidate_is_refused_with_why() {
        let owners = [user("owner")];
        for (c, why) in [
            (comment("c1", "owner", false, &ask(RC)), "never an agent's"),
            (
                comment("c2", "agent", false, &ask(RC)),
                "is not the release's owner",
            ),
            (
                comment("c3", "someone", true, &ask(RC)),
                "is not the release's owner",
            ),
            (
                comment("c4", "owner", true, &ask("acme-v1.2.0-rc.1")),
                "does not name the latest candidate",
            ),
        ] {
            let r = requests(std::slice::from_ref(&c), RC, &owners);
            assert_eq!(accepted(&r), None, "{c:?}");
            match &r[..] {
                [
                    Request::Refused {
                        comment, why: w, ..
                    },
                ] => {
                    assert_eq!(comment, &c.id);
                    assert!(w.contains(why), "{w}");
                }
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn a_comment_that_only_quotes_the_marker_is_no_request() {
        let body = format!("As said: {}", request_marker(RC));
        assert!(requests(&[comment("c1", "owner", true, &body)], RC, &[user("owner")]).is_empty());
    }

    #[test]
    fn the_trace_says_who_when_which_candidate_and_what_was_skipped() {
        let text = trace_comment("owner", "2026-12-13T15:00:00Z", RC, &["ABC-7".into()]);
        assert!(texts::has_marker(&text, &trace_marker(RC)));
        for needle in [
            "asked by owner at 2026-12-13T15:00:00Z",
            RC,
            EMERGENCY_LABEL,
            "the QA angles",
            "the coordinator's verdict",
            "the blocking findings the QA raised",
            "as urgent tickets: ABC-7.",
        ] {
            assert!(text.contains(needle), "{needle}: {text}");
        }
        assert!(!texts::has_marker(&text, &request_marker(RC)));
    }
}
