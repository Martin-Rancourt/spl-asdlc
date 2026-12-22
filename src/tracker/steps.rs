//! A release's steps as the tracker holds them (ASDLC-RM8S): each QA angle,
//! the review, the consolidation and the release note of a candidate is a
//! child item of the release, of a release-step kind, and its result is
//! written in a field of that item, never in a PR nor a committed file.
//!
//! The shapes follow the Livela core's (`release_step.rs`, LVL-P4WD): a
//! [`StepSpec`] names the step, every write of its result is kept with its
//! author and the author's kind, newest first.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Item, User};

/// What a release step is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    /// A QA angle's report (`spl-asdlc/qa-report`), for one angle key.
    Angle,
    /// A review's report: the same schema as an angle's, for its review key.
    Review,
    /// The coordinator's verdict on the candidate (`spl-asdlc/qa-verdict`).
    Consolidation,
    /// The release note, in English and in French.
    ReleaseNote,
}

impl StepKind {
    pub const ALL: [StepKind; 4] = [
        StepKind::Angle,
        StepKind::Review,
        StepKind::Consolidation,
        StepKind::ReleaseNote,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            StepKind::Angle => "angle",
            StepKind::Review => "review",
            StepKind::Consolidation => "consolidation",
            StepKind::ReleaseNote => "release_note",
        }
    }

    pub fn parse(s: &str) -> Option<StepKind> {
        StepKind::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// An angle and a review name their key; the verdict and the note have
    /// none.
    pub fn has_angle(self) -> bool {
        matches!(self, StepKind::Angle | StepKind::Review)
    }
}

/// A step's description, written once as the step is created.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepSpec {
    pub kind: StepKind,
    /// The angle's or the review's key; `None` for the other kinds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle: Option<String>,
    /// The candidate tag the step judges (`v0.30.0-rc.2`).
    pub candidate: String,
}

impl StepSpec {
    pub fn angle(key: &str, candidate: &str) -> StepSpec {
        StepSpec {
            kind: StepKind::Angle,
            angle: Some(key.to_string()),
            candidate: candidate.to_string(),
        }
    }
    pub fn review(key: &str, candidate: &str) -> StepSpec {
        StepSpec {
            kind: StepKind::Review,
            angle: Some(key.to_string()),
            candidate: candidate.to_string(),
        }
    }
    pub fn consolidation(candidate: &str) -> StepSpec {
        StepSpec {
            kind: StepKind::Consolidation,
            angle: None,
            candidate: candidate.to_string(),
        }
    }
    pub fn release_note(candidate: &str) -> StepSpec {
        StepSpec {
            kind: StepKind::ReleaseNote,
            angle: None,
            candidate: candidate.to_string(),
        }
    }
}

/// The kind of the participant who wrote a result, as the tracker stores
/// it. It is the participant's kind, not how the write was authenticated
/// (rule 2W8R reads it with the step's assignee and the release's owner).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuthorKind {
    Human,
    Agent,
    Service,
}

/// One write of a step's result. `value` is null when the result was
/// cleared.
#[derive(Debug, Clone, PartialEq)]
pub struct StepWrite {
    pub value: Value,
    pub author: User,
    /// `None` when the tracker cannot tell; never a person by default.
    pub author_kind: Option<AuthorKind>,
    /// Unix ms.
    pub at: i64,
}

/// A step to create under a release item.
#[derive(Debug, Clone, PartialEq)]
pub struct NewStep {
    pub spec: StepSpec,
    pub title: String,
    pub description: String,
    /// `None` leaves it to any agent.
    pub assignee: Option<User>,
    /// The steps (their keys) it is born blocked by, through their
    /// implementation: written with the step itself, so no one is served it
    /// before each is To Deploy. Only on a tracker that
    /// [`creates blocked steps`](super::Tracker::creates_blocked_steps).
    pub blocked_by: Vec<String>,
}

/// A release step as the bridge reads it at each pass.
#[derive(Debug, Clone, PartialEq)]
pub struct ReleaseStep {
    pub item: Item,
    pub spec: StepSpec,
    /// Every write of its result, newest first; empty while none was given.
    pub writes: Vec<StepWrite>,
}

impl ReleaseStep {
    /// The latest result, `None` while none was given or once it was
    /// cleared.
    pub fn result(&self) -> Option<&Value> {
        self.writes
            .first()
            .map(|w| &w.value)
            .filter(|v| !v.is_null())
    }

    /// The latest write whose author `counts` accepts: the result the bridge
    /// takes (2W8R), with the writes it ignored after it, newest first.
    pub fn counted(
        &self,
        counts: impl Fn(&StepWrite) -> bool,
    ) -> (Option<&StepWrite>, Vec<&StepWrite>) {
        let mut ignored = Vec::new();
        for w in &self.writes {
            if counts(w) {
                return (Some(w).filter(|w| !w.value.is_null()), ignored);
            }
            ignored.push(w);
        }
        (None, ignored)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::method::vocabulary::{ItemState, Status};

    fn user(id: &str) -> User {
        User {
            id: id.into(),
            name: id.into(),
        }
    }

    fn write(by: &str, kind: AuthorKind, value: Value) -> StepWrite {
        StepWrite {
            value,
            author: user(by),
            author_kind: Some(kind),
            at: 0,
        }
    }

    fn step(writes: Vec<StepWrite>) -> ReleaseStep {
        ReleaseStep {
            item: Item {
                id: "s".into(),
                key: "S-1".into(),
                title: "step".into(),
                description: String::new(),
                url: String::new(),
                state: ItemState::of(Status::Ready),
                labels: Vec::new(),
                assignee: None,
                parent: Some("R-1".into()),
                archived: false,
            },
            spec: StepSpec::consolidation("v1.0.0-rc.1"),
            writes,
        }
    }

    #[test]
    fn a_spec_round_trips_as_the_livela_core_writes_it() {
        let spec = StepSpec::angle("security", "v1.0.0-rc.1");
        let json = serde_json::to_value(&spec).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"kind": "angle", "angle": "security", "candidate": "v1.0.0-rc.1"})
        );
        let note: StepSpec = serde_json::from_value(
            serde_json::json!({"kind": "release_note", "candidate": "v1.0.0-rc.1"}),
        )
        .unwrap();
        assert_eq!(note, StepSpec::release_note("v1.0.0-rc.1"));
        for k in StepKind::ALL {
            assert_eq!(StepKind::parse(k.as_str()), Some(k));
        }
    }

    #[test]
    fn the_counted_result_is_the_latest_write_of_an_allowed_author() {
        let s = step(vec![
            write("stranger", AuthorKind::Agent, serde_json::json!({"v": 3})),
            write("owner", AuthorKind::Human, serde_json::json!({"v": 2})),
            write("owner", AuthorKind::Human, serde_json::json!({"v": 1})),
        ]);
        assert_eq!(s.result(), Some(&serde_json::json!({"v": 3})));
        let (taken, ignored) = s.counted(|w| w.author.id == "owner");
        assert_eq!(taken.unwrap().value, serde_json::json!({"v": 2}));
        assert_eq!(ignored.len(), 1);
        assert_eq!(ignored[0].author.id, "stranger");
    }

    #[test]
    fn a_cleared_result_counts_as_none() {
        let s = step(vec![write("owner", AuthorKind::Human, Value::Null)]);
        assert_eq!(s.result(), None);
        assert!(s.counted(|_| true).0.is_none());
    }
}
