//! What the publication run of a published release says of it
//! (`docs/reference/05-release-cycle.md` §9): whether anything was deployed.
//! A release whose publication failed before deploying is retracted (its
//! GitHub release and its tag deleted), so that the next candidate takes its
//! version; one whose deploy or merge back ran is never retracted.
//!
//! The run is the project's caller of `asdlc-release-publish.yml`, called
//! twice: `verify`, the project's own publication and deployment jobs (which
//! `needs` the verify call), then `close`. GitHub names a job of a called
//! workflow `<caller job name> / <called job name>`, the called job's `name:`
//! when it has one, its id otherwise. The called jobs of
//! `asdlc-release-publish.yml` are `verify`, the merge back (id `close`, named
//! `merge back into main branch`; formerly named `merge-back`, and named
//! `close` up to 1.9.1, all still read so that a project
//! pinned on an earlier tag, or whose two calls pin different tags, is
//! judged the same) and `closing-guard`. Every other job is the project's. Nothing was deployed when a verify job
//! concluded red and every job of the project, and every merge back, was
//! skipped; `closing-guard` deploys nothing, whatever it concluded.
//!
//! A project's job that builds and tests and deploys nothing (its build of
//! the binaries, say) is one of `release.build_jobs` (ASDLC-TP5Y): nothing
//! was deployed either when such a job concluded red, the verification
//! green or red, and every other job of the project, and every merge back,
//! was skipped. A build job deploys nothing, whatever it concluded.

use crate::github::{Job, WorkflowRun};

/// What a publication run says of its release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Publication {
    /// The run, or one of its jobs, has not concluded: wait.
    Running,
    /// Nothing was deployed: the release may be retracted.
    Undeployed { why: String },
    /// Delivered, or something ran past the verification, or nothing tells
    /// that nothing was deployed: never retracted.
    Kept { why: String },
}

/// The called job of `asdlc-release-publish.yml` a job is, by its id
/// (`verify`, `close`, `closing-guard`), read from the last segment of its
/// name (`<caller job> / <called job>`): the merge back is `close` under
/// any of its names, `merge back into main branch`, `merge-back` or `close`.
/// `None` for a job of the
/// project's own.
pub(crate) fn stage_job(name: &str) -> Option<&'static str> {
    let (_, called) = name.rsplit_once(" / ")?;
    match called {
        "verify" => Some("verify"),
        "merge back into main branch" | "merge-back" | "close" => Some("close"),
        "closing-guard" => Some("closing-guard"),
        _ => None,
    }
}

/// Whether the job `name` is one of `build_jobs` (`release.build_jobs`):
/// the name itself, or that name with the ` (…)` a matrix adds.
fn build_job(name: &str, build_jobs: &[String]) -> bool {
    build_jobs.iter().any(|b| {
        name == b
            || name
                .strip_prefix(b.as_str())
                .and_then(|rest| rest.strip_prefix(" ("))
                .and_then(|rest| rest.strip_suffix(')'))
                .is_some_and(|matrix| !matrix.contains(['(', ')']))
    })
}

/// A conclusion that says the job did not succeed.
fn red(conclusion: &str) -> bool {
    matches!(conclusion, "failure" | "cancelled" | "timed_out")
}

/// Judge a publication run from its jobs (those of its latest attempt);
/// `build_jobs` are the project's jobs that deploy nothing
/// (`release.build_jobs`).
pub fn judge(run: &WorkflowRun, jobs: &[Job], build_jobs: &[String]) -> Publication {
    if run.status != "completed" {
        return Publication::Running;
    }
    let conclusion = run.conclusion.as_deref().unwrap_or("unknown");
    if conclusion == "success" {
        return Publication::Kept {
            why: "the publication succeeded".to_string(),
        };
    }
    if jobs.is_empty() {
        // A workflow GitHub could not start (a wiring error) ran nothing.
        return if matches!(conclusion, "failure" | "startup_failure") {
            Publication::Undeployed {
                why: format!(
                    "the publication run concluded `{conclusion}` without starting any job"
                ),
            }
        } else {
            Publication::Kept {
                why: format!(
                    "the publication run concluded `{conclusion}` with no job: nothing tells that nothing was deployed"
                ),
            }
        };
    }
    if jobs.iter().any(|j| j.conclusion.is_none()) {
        return Publication::Running;
    }
    let mut red_verify: Option<(&str, &str)> = None;
    let mut green_verify: Option<&str> = None;
    let mut red_build: Option<(&str, &str)> = None;
    for j in jobs {
        let c = j.conclusion.as_deref().unwrap_or_default();
        match stage_job(&j.name) {
            Some("closing-guard") => {}
            Some("verify") => match c {
                "skipped" => {}
                c if red(c) => red_verify = Some((&j.name, c)),
                // Past a green verification only build jobs may have run.
                "success" if !build_jobs.is_empty() => green_verify = Some(&j.name),
                _ => {
                    return Publication::Kept {
                        why: format!("its verification `{}` concluded `{c}`", j.name),
                    };
                }
            },
            Some(_) if c == "skipped" => {}
            Some(_) => {
                return Publication::Kept {
                    why: format!("its merge back `{}` ran (`{c}`)", j.name),
                };
            }
            None if c == "skipped" => {}
            None if build_job(&j.name, build_jobs) => {
                if red(c) && red_build.is_none() {
                    red_build = Some((&j.name, c));
                }
            }
            None => {
                return Publication::Kept {
                    why: format!(
                        "the job `{}` ran (`{c}`): something may have been deployed",
                        j.name
                    ),
                };
            }
        }
    }
    match (red_verify, red_build, green_verify) {
        (Some((name, c)), _, _) => Publication::Undeployed {
            why: format!(
                "its verification `{name}` concluded `{c}`, so no publication or deployment job ran"
            ),
        },
        (None, Some((name, c)), _) => Publication::Undeployed {
            why: format!(
                "its build job `{name}` concluded `{c}`, so no publication or deployment job ran"
            ),
        },
        (None, None, Some(name)) => Publication::Kept {
            why: format!("its verification `{name}` concluded `success`"),
        },
        (None, None, None) => Publication::Kept {
            why: "no verification job of `asdlc-release-publish.yml` concluded red: nothing tells that nothing was deployed".to_string(),
        },
    }
}

/// The merge back of a concluded publication run that failed: the name of
/// its `close` job when that job concluded red (`failure`, `timed_out`,
/// `cancelled`), `None` while the run or a job has not concluded, or when
/// no merge back failed (ASDLC-PQ5J). A release whose close is red and whose
/// branch is not in the default branch is a blocked merge back.
pub fn merge_back_failed(run: &WorkflowRun, jobs: &[Job]) -> Option<String> {
    if run.status != "completed" || jobs.iter().any(|j| j.conclusion.is_none()) {
        return None;
    }
    jobs.iter()
        .find(|j| {
            stage_job(&j.name) == Some("close")
                && matches!(
                    j.conclusion.as_deref(),
                    Some("failure" | "timed_out" | "cancelled")
                )
        })
        .map(|j| j.name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project that declares no build job.
    fn judge(run: &WorkflowRun, jobs: &[Job]) -> Publication {
        super::judge(run, jobs, &[])
    }

    fn run(status: &str, conclusion: Option<&str>) -> WorkflowRun {
        WorkflowRun {
            id: 50,
            head_sha: "c1".into(),
            head_branch: "acme-v1.2.0".into(),
            event: "release".into(),
            display_title: String::new(),
            status: status.into(),
            conclusion: conclusion.map(str::to_string),
            attempt: 1,
            url: "https://github.com/example-org/acme/actions/runs/50".into(),
            created_at: None,
            updated_at: None,
        }
    }

    fn job(name: &str, conclusion: Option<&str>) -> Job {
        Job {
            name: name.into(),
            conclusion: conclusion.map(str::to_string),
        }
    }

    /// The names GitHub gives the merge back: the explicit current name,
    /// `merge-back` on the preceding version, or `close` (its id) before that.
    const NEW: &str = "merge back into main branch";
    const PREVIOUS: &str = "merge-back";
    const OLD: &str = "close";

    /// The jobs of a run whose verify stage refused: as GitHub lists them,
    /// with the merge back of the verify call and of the close call named
    /// as given (each call pins its own tag of the workflow).
    fn refused_named(publish: &str, in_verify: &str, in_close: &str) -> Vec<Job> {
        vec![
            job("verify / verify", Some("failure")),
            job(&format!("verify / {in_verify}"), Some("skipped")),
            job("verify / closing-guard", Some("success")),
            job("publish", Some(publish)),
            job("close / verify", Some("skipped")),
            job(&format!("close / {in_close}"), Some("skipped")),
            job("close / closing-guard", Some("failure")),
        ]
    }

    /// The same, from an earlier tag of the workflow.
    fn refused(publish: &str) -> Vec<Job> {
        refused_named(publish, OLD, OLD)
    }

    /// Every way a run can name its two merge backs: both calls on an
    /// earlier tag, both on this one, or one of each.
    const SHAPES: [(&str, &str); 9] = [
        (OLD, OLD),
        (OLD, PREVIOUS),
        (OLD, NEW),
        (PREVIOUS, OLD),
        (PREVIOUS, PREVIOUS),
        (PREVIOUS, NEW),
        (NEW, OLD),
        (NEW, PREVIOUS),
        (NEW, NEW),
    ];

    #[test]
    fn a_refused_verification_deployed_nothing() {
        let p = judge(&run("completed", Some("failure")), &refused("skipped"));
        assert!(
            matches!(&p, Publication::Undeployed { why } if why.contains("`verify / verify` concluded `failure`")),
            "{p:?}"
        );
    }

    #[test]
    fn a_run_that_started_no_job_deployed_nothing() {
        for c in ["failure", "startup_failure"] {
            assert!(matches!(
                judge(&run("completed", Some(c)), &[]),
                Publication::Undeployed { .. }
            ));
        }
        assert!(matches!(
            judge(&run("completed", Some("cancelled")), &[]),
            Publication::Kept { .. }
        ));
    }

    #[test]
    fn a_publication_that_ran_a_deploy_job_is_kept() {
        for c in ["success", "failure", "cancelled"] {
            let mut jobs = refused(c);
            jobs[0] = job("verify / verify", Some("success"));
            assert!(
                matches!(
                    judge(&run("completed", Some("failure")), &jobs),
                    Publication::Kept { .. }
                ),
                "{c}"
            );
        }
        // A project's job that ran beside a red verification.
        let p = judge(&run("completed", Some("failure")), &refused("failure"));
        assert!(
            matches!(&p, Publication::Kept { why } if why.contains("`publish` ran")),
            "{p:?}"
        );
    }

    #[test]
    fn a_red_merge_back_is_read_under_every_name_and_only_once_concluded() {
        let job = |name: &str, c: Option<&str>| Job {
            name: name.into(),
            conclusion: c.map(str::to_string),
        };
        for name in [
            "close / close",
            "close / merge-back",
            "close / merge back into main branch",
        ] {
            for c in ["failure", "timed_out", "cancelled"] {
                let jobs = [job("verify / verify", Some("success")), job(name, Some(c))];
                assert_eq!(
                    merge_back_failed(&run("completed", Some("failure")), &jobs).as_deref(),
                    Some(name)
                );
                assert_eq!(merge_back_failed(&run("in_progress", None), &jobs), None);
            }
            let green = [job(name, Some("success"))];
            assert_eq!(
                merge_back_failed(&run("completed", Some("success")), &green),
                None
            );
            let pending = [job(name, Some("failure")), job("publish", None)];
            assert_eq!(
                merge_back_failed(&run("completed", Some("failure")), &pending),
                None
            );
        }
        // The project's own job of that name is not the merge back.
        assert_eq!(
            merge_back_failed(
                &run("completed", Some("failure")),
                &[job("close", Some("failure"))]
            ),
            None
        );
    }

    #[test]
    fn a_merge_back_that_ran_is_kept() {
        let mut jobs = refused("skipped");
        jobs[5] = job("close / close", Some("failure"));
        assert!(matches!(
            judge(&run("completed", Some("failure")), &jobs),
            Publication::Kept { .. }
        ));
    }

    #[test]
    fn a_refused_verification_deployed_nothing_under_either_name_of_the_merge_back() {
        for (in_verify, in_close) in SHAPES {
            let p = judge(
                &run("completed", Some("failure")),
                &refused_named("skipped", in_verify, in_close),
            );
            assert!(
                matches!(&p, Publication::Undeployed { why } if why.contains("`verify / verify` concluded `failure`")),
                "{in_verify}/{in_close}: {p:?}"
            );
        }
    }

    #[test]
    fn a_merge_back_that_ran_is_kept_as_a_merge_back_under_either_name() {
        for (in_verify, in_close) in SHAPES {
            for c in ["success", "failure", "cancelled"] {
                let mut jobs = refused_named("skipped", in_verify, in_close);
                jobs[5] = job(&format!("close / {in_close}"), Some(c));
                let p = judge(&run("completed", Some("failure")), &jobs);
                assert!(
                    matches!(&p, Publication::Kept { why }
                        if why == &format!("its merge back `close / {in_close}` ran (`{c}`)")),
                    "{in_verify}/{in_close} {c}: {p:?}"
                );
            }
        }
        // A merge back that ran in the verify call (a caller wired wrong)
        // is a merge back too, whatever its name.
        for name in [OLD, NEW] {
            let mut jobs = refused_named("skipped", name, NEW);
            jobs[1] = job(&format!("verify / {name}"), Some("success"));
            let p = judge(&run("completed", Some("failure")), &jobs);
            assert!(
                matches!(&p, Publication::Kept { why } if why.contains("its merge back")),
                "{name}: {p:?}"
            );
        }
    }

    #[test]
    fn the_merge_back_is_the_stages_only_under_a_caller_job() {
        assert_eq!(stage_job("close / merge-back"), Some("close"));
        assert_eq!(
            stage_job("close / merge back into main branch"),
            Some("close")
        );
        assert_eq!(stage_job("close / close"), Some("close"));
        assert_eq!(stage_job("finish / merge-back"), Some("close"));
        assert_eq!(stage_job("verify / closing-guard"), Some("closing-guard"));
        // Bare, or a segment that is neither name: the project's own job.
        for name in [
            "merge-back",
            "close",
            "close / merge back",
            "close / merge-backs",
        ] {
            assert_eq!(stage_job(name), None, "{name}");
        }
    }

    #[test]
    fn a_running_or_successful_publication_is_never_retracted() {
        assert_eq!(
            judge(&run("in_progress", None), &refused("skipped")),
            Publication::Running
        );
        let mut jobs = refused("skipped");
        jobs[3] = job("publish", None);
        assert_eq!(
            judge(&run("completed", Some("failure")), &jobs),
            Publication::Running
        );
        assert!(matches!(
            judge(&run("completed", Some("success")), &[]),
            Publication::Kept { .. }
        ));
    }

    /// The jobs of a publication whose verification passed and whose build
    /// of the binaries failed on some targets, as GitHub listed them for
    /// spl-asdlc 1.18.0 (ASDLC-TP5Y): the build is a matrix of a called
    /// workflow, beside its attach job, and every later job was skipped.
    fn red_build(linux: &str, mac: &str) -> Vec<Job> {
        vec![
            job("binaries / build (x86_64-pc-windows-msvc)", Some("failure")),
            job("verify / verify", Some("success")),
            job("binaries / build (x86_64-apple-darwin)", Some(mac)),
            job("binaries / build (aarch64-apple-darwin)", Some(mac)),
            job("verify / closing-guard", Some("success")),
            job("binaries / build (x86_64-unknown-linux-gnu)", Some(linux)),
            job("verify / merge back into main branch", Some("skipped")),
            job("close / closing-guard", Some("failure")),
            job("binaries / attach to the release", Some("skipped")),
            job("minor-tag", Some("skipped")),
            job("crates-io", Some("skipped")),
            job("close / merge back into main branch", Some("skipped")),
            job("close / verify", Some("skipped")),
        ]
    }

    fn builds() -> Vec<String> {
        vec!["binaries / build".to_string()]
    }

    #[test]
    fn a_red_build_job_deployed_nothing() {
        // As 1.18.0 ran: Windows and both macOS targets red, Linux green.
        let p = super::judge(
            &run("completed", Some("failure")),
            &red_build("success", "failure"),
            &builds(),
        );
        assert_eq!(
            p,
            Publication::Undeployed {
                why: "its build job `binaries / build (x86_64-pc-windows-msvc)` concluded `failure`, so no publication or deployment job ran".to_string()
            }
        );
        for c in ["failure", "cancelled", "timed_out"] {
            let mut jobs = red_build("success", "success");
            jobs[0] = job("binaries / build (x86_64-pc-windows-msvc)", Some(c));
            let p = super::judge(&run("completed", Some("failure")), &jobs, &builds());
            assert!(
                matches!(&p, Publication::Undeployed { why } if why.contains(&format!("concluded `{c}`"))),
                "{c}: {p:?}"
            );
        }
        // A build job's own name, without a matrix, is one too.
        let mut jobs = red_build("skipped", "skipped");
        jobs[0] = job("binaries / build", Some("timed_out"));
        let p = super::judge(&run("completed", Some("failure")), &jobs, &builds());
        assert!(
            matches!(&p, Publication::Undeployed { why } if why.contains("`binaries / build` concluded `timed_out`")),
            "{p:?}"
        );
        // A red verification is said first, whatever the builds did.
        let mut jobs = red_build("skipped", "skipped");
        jobs[1] = job("verify / verify", Some("failure"));
        let p = super::judge(&run("completed", Some("failure")), &jobs, &builds());
        assert!(
            matches!(&p, Publication::Undeployed { why } if why.contains("`verify / verify` concluded `failure`")),
            "{p:?}"
        );
    }

    #[test]
    fn a_red_build_job_is_kept_when_it_is_not_declared_or_a_deploy_job_ran() {
        let failed = run("completed", Some("failure"));
        // Not declared: the project's job may have deployed something.
        let p = judge(&failed, &red_build("success", "failure"));
        assert!(
            matches!(&p, Publication::Kept { why } if why.contains("`binaries / build (x86_64-pc-windows-msvc)` ran (`failure`)")),
            "{p:?}"
        );
        // A job that deploys ran beside the red build, whatever it concluded.
        for (i, name) in [(8, "binaries / attach to the release"), (10, "crates-io")] {
            for c in ["success", "failure", "cancelled"] {
                let mut jobs = red_build("success", "failure");
                jobs[i] = job(name, Some(c));
                let p = super::judge(&failed, &jobs, &builds());
                assert!(
                    matches!(&p, Publication::Kept { why } if why.contains(&format!("`{name}` ran (`{c}`)"))),
                    "{name} {c}: {p:?}"
                );
            }
        }
        // A merge back that ran beside it.
        let mut jobs = red_build("success", "failure");
        jobs[11] = job("close / merge back into main branch", Some("failure"));
        assert!(matches!(
            super::judge(&failed, &jobs, &builds()),
            Publication::Kept { .. }
        ));
        // Every build green and every deploy skipped: nothing failed before
        // deploying, nothing to retract.
        let mut jobs = red_build("success", "success");
        jobs[0] = job("binaries / build (x86_64-pc-windows-msvc)", Some("success"));
        let p = super::judge(&failed, &jobs, &builds());
        assert!(
            matches!(&p, Publication::Kept { why } if why.contains("concluded `success`")),
            "{p:?}"
        );
        // A build job still running: wait.
        let mut jobs = red_build("success", "failure");
        jobs[5] = job("binaries / build (x86_64-unknown-linux-gnu)", None);
        assert_eq!(
            super::judge(&failed, &jobs, &builds()),
            Publication::Running
        );
    }

    #[test]
    fn a_build_job_is_its_name_or_that_name_with_a_matrix() {
        let b = builds();
        for name in [
            "binaries / build",
            "binaries / build (x86_64-apple-darwin)",
            "binaries / build (macos-latest, tar.gz)",
        ] {
            assert!(build_job(name, &b), "{name}");
        }
        for name in [
            "binaries / attach to the release",
            "binaries / builder",
            "binaries / build-and-deploy",
            "binaries / build (x86_64-apple-darwin) and deploy",
            "binaries / build (a) and deploy (b)",
            "build",
            "other / binaries / build",
        ] {
            assert!(!build_job(name, &b), "{name}");
        }
        assert!(!build_job("binaries / build", &[]));
    }

    #[test]
    fn a_run_with_no_red_verification_is_kept() {
        let jobs = vec![
            job("publish", Some("skipped")),
            job("verify", Some("failure")),
        ];
        assert!(
            matches!(
                judge(&run("completed", Some("failure")), &jobs),
                Publication::Kept { .. }
            ),
            "a bare `verify` is the project's own job, not the stage's"
        );
    }
}
