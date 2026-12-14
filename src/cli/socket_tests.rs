//! The program's verbs against a Livela tracker reached through the
//! runner's socket (ASDLC-9TXU): a configuration file and its instance
//! overlay on disk, the overlay naming `[tracker] socket`, the in-memory
//! store served through a real Unix socket as the runner serves its own
//! (`tracker::livela::tests::over_the_socket`), and a fake GitHub given in
//! place of the App's client. Everything else is the verb as it runs.

use super::*;
use crate::github::fake::{FakeGitHub, pull_request};
use crate::github::{Identity, PullRequest, RepoSlug, Timestamp};
use crate::method::vocabulary::Status;
use crate::tick::release_tests::{BRANCH, CAND, just_cut};
use crate::tracker::livela::LivelaStore;
use crate::tracker::livela::tests::MemStore;
use crate::tracker::livela::tests::over_the_socket::{Served, serve};
use std::sync::{Arc, Mutex};

/// The repository's file: a Livela tracker, no PR review, no release QA.
const FILE: &str = r#"schema = 1

[product]
name = "acme"

[tracker]
kind = "livela"
link_fallback = "body-url"

[review]
angles = []

[release]
candidate_tag = "acme-v{version}-rc.{rc}"
release_tag = "acme-v{version}"
angles = []
"#;

/// A ticket whose contract is complete.
const COMPLETE: &str =
    "## Goal\nA thing.\n\n## Acceptance criteria\n- [ ] it works\n\n## Business rules\nNone.\n";

fn repo() -> RepoSlug {
    RepoSlug::parse("example-org/acme").unwrap()
}

/// A configuration on disk whose overlay names the socket of a store
/// served for `connections` connections, and a state directory of its own.
struct Host {
    dir: PathBuf,
    file: PathBuf,
    store: Served,
}

impl Host {
    fn new(name: &str, connections: usize) -> Host {
        let dir = std::env::temp_dir().join(format!(
            "spl-asdlc-cli-socket-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store: Served = Arc::new(Mutex::new(MemStore::default()));
        let socket = serve(&store, connections);
        let file = dir.join("config.toml");
        std::fs::write(&file, FILE).unwrap();
        std::fs::write(
            dir.join("config.instance.toml"),
            format!(
                r#"schema = 1

[product]
repository = "example-org/acme"

[owner]
tracker_user = "owner-handle"

[tracker]
team = "TD"
service_identity = "spl-asdlc"
team_keys = ["TD"]
socket = "{}"

[release]
coordinators = ["coordinator-login"]
"#,
                socket.display()
            ),
        )
        .unwrap();
        Host { dir, file, store }
    }

    /// The host's environment: its state directory, no secret.
    fn env(&self) -> impl Fn(&str) -> Option<String> + use<> {
        let state = self.dir.join("state").display().to_string();
        move |name| (name == "XDG_STATE_HOME").then(|| state.clone())
    }

    fn ticket(&self, title: &str) -> String {
        let mut s = self.store.lock().unwrap();
        let id = s
            .create_ticket(
                "project-td",
                title,
                COMPLETE,
                &[],
                None,
                None,
                None,
                "In Progress",
            )
            .unwrap();
        s.item(&id).unwrap().short_id
    }

    fn facts(&self) -> usize {
        self.store.lock().unwrap().facts.len()
    }
}

/// What a verb printed, and its exit code.
struct Ran {
    code: ExitCode,
    out: String,
    err: String,
}

fn ran(f: impl FnOnce(&mut dyn Write, &mut dyn Write) -> ExitCode) -> Ran {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = f(&mut out, &mut err);
    Ran {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

/// A GitHub that knows the App and lists `prs`, open and updated.
fn github_with(prs: Vec<PullRequest>) -> FakeGitHub {
    let g = FakeGitHub::new();
    {
        let mut s = g.state.borrow_mut();
        s.identity = Some(Identity::App {
            slug: "spl-asdlc".into(),
            app_id: "1".into(),
        });
        s.default_branch.insert(repo(), "main".into());
        s.open_pulls.insert(repo(), Ok(prs.clone()));
        s.merged_pulls.insert(repo(), Ok(Vec::new()));
        s.closed_pulls.insert(repo(), Ok(Vec::new()));
        s.updated_pulls.insert(repo(), Ok(prs));
        s.tags.insert(repo(), Vec::new());
    }
    g
}

fn pr(number: u64, title: &str) -> PullRequest {
    PullRequest {
        title: title.into(),
        updated_at: Timestamp::parse(&format!("2026-11-29T00:{number:02}:00Z")),
        ..pull_request(number)
    }
}

#[test]
fn sync_links_a_pr_to_its_ticket_and_records_its_status_through_the_socket() {
    let h = Host::new("sync", 3);
    let key = h.ticket("A thing");
    let pr = pr(7, &format!("feat: a thing ({key})"));
    let g = github_with(vec![pr.clone()]);
    let env = h.env();
    let reach = Reach {
        env: &env,
        github: Some(&g),
    };
    let files = [h.file.clone()];

    // A dry run reads the store through the socket and writes nothing.
    let dry = ran(|o, e| sync(&files, None, true, None, reach, o, e));
    assert_eq!(dry.code, ExitCode::SUCCESS, "{}{}", dry.out, dry.err);
    assert!(
        dry.out
            .contains(&format!("would write: tracker: link {key} to {}", pr.url)),
        "{}",
        dry.out
    );
    let before = h.facts();
    assert!(
        !h.dir.join("state").exists(),
        "a dry run keeps no memory and takes no lock"
    );

    // The pass, its memory beside the action log `--log` names.
    let log = h.dir.join("logs").join("acme.jsonl");
    let real = ran(|o, e| sync(&files, None, false, Some(log.clone()), reach, o, e));
    assert_eq!(real.code, ExitCode::SUCCESS, "{}{}", real.out, real.err);
    assert!(
        real.out
            .contains("1 PR(s) read, 1 link(s) laid, 1 status(es) recorded"),
        "{}",
        real.out
    );
    assert!(h.facts() > before, "the pass wrote through the socket");
    {
        let s = h.store.lock().unwrap();
        let id = s.resolve(&key).unwrap().unwrap();
        let item = s.item(&id).unwrap();
        assert_eq!(item.web_links, vec![pr.url.clone()]);
        assert_eq!(item.pr_statuses.len(), 1, "{:?}", item.pr_statuses);
        assert_eq!(item.status, "In Progress", "the sync never moves a status");
    }
    assert!(log.with_file_name("acme.sync.json").is_file());

    // A second pass has nothing new: it writes nothing.
    let facts = h.facts();
    let again = ran(|o, e| sync(&files, None, false, Some(log.clone()), reach, o, e));
    assert_eq!(again.code, ExitCode::SUCCESS, "{}{}", again.out, again.err);
    assert_eq!(h.facts(), facts);
}

#[test]
fn doctor_through_the_socket_gives_the_checks_of_the_library_s_doctor() {
    let h = Host::new("doctor", 2);
    let g = github_with(Vec::new());
    let env = h.env();
    let reach = Reach {
        env: &env,
        github: Some(&g),
    };
    let doctor_ran = ran(|o, e| doctor(&h.file, None, true, "a host", reach, o, e));
    assert!(doctor_ran.err.is_empty(), "{}", doctor_ran.err);
    let printed: serde_json::Value = serde_json::from_str(&doctor_ran.out).unwrap();

    // The library's doctor for a host, on the same configuration and store.
    let (config, instance) = load(&h.file, None).unwrap();
    let tracker = crate::host::tracker(&config, &env).unwrap();
    let project = crate::embed::Project::new(&config, &g, tracker.as_ref(), None, &env).unwrap();
    let library = project.doctor(instance.as_ref(), "a host");
    assert_eq!(printed, serde_json::to_value(&library).unwrap());

    let state = |name: &str| {
        printed
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .unwrap_or_else(|| panic!("no check {name}: {printed:#}"))["state"]
            .clone()
    };
    assert_eq!(state("tracker"), "ok", "{printed:#}");
    assert_eq!(state("statuses"), "ok", "{printed:#}");
    assert_eq!(state("bridge-host"), "ok");
    state("embedded version");
}

#[test]
fn a_release_cycle_is_abandoned_through_the_socket() {
    let h = Host::new("abandon", 3);
    let g = just_cut();
    let env = h.env();
    let reach = Reach {
        env: &env,
        github: Some(&g),
    };
    let files = [h.file.clone()];
    // The tick opens the release item of the candidate, in the store.
    let tick_ran = ran(|o, e| tick(&files, None, false, false, None, reach, o, e));
    let release_item = || {
        let s = h.store.lock().unwrap();
        s.items("project-td", Some("release/acme-v1.2.0"), None)
            .into_iter()
            .find(|i| i.title.contains("v1.2.0"))
    };
    let item = release_item().unwrap_or_else(|| panic!("{}{}", tick_ran.out, tick_ran.err));
    assert_ne!(item.status, "Canceled");
    // The release branch carries nothing the default branch lacks: no merge back.
    g.state.borrow_mut().compares.insert(
        (repo(), "main".into(), BRANCH.into()),
        Ok(crate::github::Comparison {
            status: crate::github::CompareStatus::Identical,
            ahead_by: 0,
            behind_by: 0,
            commits: Vec::new(),
            files: Vec::new(),
            files_cut: false,
            base_committed_at: None,
        }),
    );

    let abandon = ran(|o, e| {
        release(
            ReleaseCommand::Abandon {
                branch: None,
                version: None,
            },
            &h.file,
            None,
            Some("acme"),
            reach,
            o,
            e,
        )
    });
    assert_eq!(
        abandon.code,
        ExitCode::SUCCESS,
        "{}{}",
        abandon.out,
        abandon.err
    );
    assert!(
        abandon
            .out
            .contains(&format!("{}: cycle of {CAND} abandoned", item.short_id)),
        "{}",
        abandon.out
    );
    let item = release_item().unwrap();
    assert_eq!(item.status, Status::Canceled.to_string());
    assert!(
        item.comments
            .iter()
            .any(|(_, _, text)| text.contains("Cycle abandoned by")),
        "{:?}",
        item.comments
    );
    assert!(
        g.writes()
            .iter()
            .any(|w| w.contains(&format!("delete-branch example-org/acme {BRANCH}"))),
        "{:?}",
        g.writes()
    );
}
