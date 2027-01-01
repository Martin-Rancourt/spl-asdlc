//! The `host-slot` action (ASDLC-9QAX): the jobs of the runners that share a
//! machine take its slots in turn. Its scripts run as shipped, under `node`
//! and `flock(1)` as a self-hosted Linux runner has them, with the runner's
//! files and inputs in the environment. Each test has its own lock directory,
//! world-writable and sticky like `/dev/shm`.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::harness::{Scratch, root, workflow};

fn action() -> PathBuf {
    root().join("actions/host-slot")
}

/// One job of the machine: its own runner temp, state and summary files.
struct Job {
    temp: PathBuf,
}

struct Ran {
    code: i32,
    log: String,
}

impl Job {
    fn new(base: &Path, id: &str) -> Job {
        let temp = base.join(id);
        std::fs::create_dir_all(&temp).unwrap();
        for f in ["state", "summary"] {
            std::fs::write(temp.join(f), "").unwrap();
        }
        Job { temp }
    }

    fn id(&self) -> String {
        self.temp
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }

    fn command(&self, script: &str, environment: &str, inputs: &[(&str, &str)]) -> Command {
        let mut cmd = Command::new("node");
        cmd.arg(action().join(script))
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("RUNNER_ENVIRONMENT", environment)
            .env("RUNNER_TEMP", &self.temp)
            .env("GITHUB_STATE", self.temp.join("state"))
            .env("GITHUB_STEP_SUMMARY", self.temp.join("summary"))
            .env("GITHUB_REPOSITORY", "o/r")
            .env("GITHUB_RUN_ID", self.id())
            .env("GITHUB_RUN_ATTEMPT", "1")
            .env("GITHUB_JOB", "test");
        for (k, v) in inputs {
            cmd.env(format!("INPUT_{}", k.to_uppercase()), v);
        }
        cmd
    }

    /// The main step, run to its end.
    fn main(&self, environment: &str, inputs: &[(&str, &str)]) -> Ran {
        finish(
            self.command("main.js", environment, inputs)
                .output()
                .unwrap(),
        )
    }

    /// The main step, started and left running.
    fn start(&self, inputs: &[(&str, &str)]) -> Child {
        self.command("main.js", "self-hosted", inputs)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    }

    /// The post step, with what the main step saved as `STATE_<key>`.
    fn post(&self) -> Ran {
        let mut cmd = self.command("post.js", "self-hosted", &[]);
        for line in self.file("state").lines() {
            if let Some((k, v)) = line.split_once('=') {
                cmd.env(format!("STATE_{k}"), v);
            }
        }
        finish(cmd.output().unwrap())
    }

    fn file(&self, name: &str) -> String {
        std::fs::read_to_string(self.temp.join(name)).unwrap_or_default()
    }

    fn holder_pid(&self) -> Option<i32> {
        self.file("state")
            .lines()
            .find_map(|l| l.strip_prefix("pid="))
            .map(|p| p.parse().unwrap())
    }
}

fn finish(out: std::process::Output) -> Ran {
    Ran {
        code: out.status.code().unwrap_or(-1),
        log: format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    }
}

/// A lock directory shaped like `/dev/shm`, and the jobs' folders beside it.
struct Machine {
    scratch: Scratch,
}

impl Machine {
    fn new(tag: &str) -> Machine {
        let scratch = Scratch::new(tag);
        let locks = scratch.0.join("locks");
        std::fs::create_dir_all(&locks).unwrap();
        std::fs::set_permissions(&locks, std::fs::Permissions::from_mode(0o1777)).unwrap();
        Machine { scratch }
    }

    fn locks(&self) -> String {
        self.scratch.0.join("locks").to_string_lossy().into_owned()
    }

    fn job(&self, id: &str) -> Job {
        Job::new(&self.scratch.0, id)
    }

    /// Whether some process holds the slot's lock now (flock(1) answers 75).
    fn held(&self, name: &str, slot: u32) -> bool {
        let file = format!("{}/spl-asdlc-{name}.{slot}.lock", self.locks());
        let code = Command::new("flock")
            .args(["-n", "-E", "75", "-x", &file, "true"])
            .status()
            .unwrap()
            .code();
        match code {
            Some(0) => false,
            Some(75) => true,
            other => panic!("flock on {file}: {other:?}"),
        }
    }
}

fn alive(pid: i32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
        && !std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .unwrap_or_default()
            .contains(") Z ")
}

fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !ok() {
        assert!(Instant::now() < end, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn the_action_runs_on_node_with_a_post_step_that_always_runs() {
    let doc = workflow("actions/host-slot/action.yml");
    let runs = &doc["runs"];
    assert_eq!(runs["using"].as_str(), Some("node24"));
    assert_eq!(runs["main"].as_str(), Some("main.js"));
    assert_eq!(runs["post"].as_str(), Some("post.js"));
    // A failed or cancelled job gives its slot back too.
    assert_eq!(runs["post-if"].as_str(), Some("always()"));
    for (input, default) in [
        ("name", "ci-heavy"),
        ("slots", "1"),
        ("wait-minutes", "90"),
        ("lock-dir", "/dev/shm"),
    ] {
        assert_eq!(
            doc["inputs"][input]["default"].as_str(),
            Some(default),
            "input {input}"
        );
        assert_eq!(doc["inputs"][input]["required"].as_bool(), Some(false));
    }
}

#[test]
fn on_a_runner_github_hosts_it_takes_nothing() {
    let m = Machine::new("slot-hosted");
    let job = m.job("hosted");
    let inputs = [("name", "t"), ("lock-dir", &*m.locks())];
    let r = job.main("github-hosted", &inputs);
    assert_eq!(r.code, 0, "{}", r.log);
    assert!(r.log.contains("is not self-hosted"), "{}", r.log);
    assert_eq!(job.file("state"), "");
    assert_eq!(std::fs::read_dir(m.locks()).unwrap().count(), 0);
    let r = job.post();
    assert_eq!(r.code, 0, "{}", r.log);
    assert!(r.log.contains("no slot held"), "{}", r.log);
}

#[test]
fn two_jobs_never_hold_the_slot_together_and_the_post_step_gives_it_back() {
    let m = Machine::new("slot-turns");
    let locks = m.locks();
    let (a, b) = (m.job("run-a"), m.job("run-b"));

    let r = a.main("self-hosted", &[("name", "t"), ("lock-dir", &locks)]);
    assert_eq!(r.code, 0, "{}", r.log);
    assert!(r.log.contains("took slot 0"), "{}", r.log);
    assert!(m.held("t", 0));
    // The lock file is readable by every account, which opens it read-only.
    let mode = std::fs::metadata(format!("{locks}/spl-asdlc-t.0.lock"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o644);

    // B waits, gives up after its wait-minutes and goes on without a slot.
    let started = Instant::now();
    let r = b.main(
        "self-hosted",
        &[
            ("name", "t"),
            ("lock-dir", &locks),
            ("wait-minutes", "0.05"),
        ],
    );
    assert!(started.elapsed() >= Duration::from_secs(3), "{}", r.log);
    assert_eq!(r.code, 0, "fails open: {}", r.log);
    assert!(
        r.log
            .contains("::warning title=host-slot::No slot was free within 0.05 min"),
        "{}",
        r.log
    );
    assert!(
        r.log.contains("o/r run run-a.1 job test"),
        "names the holder: {}",
        r.log
    );
    assert!(
        b.file("summary").contains("No slot"),
        "{}",
        b.file("summary")
    );
    // Its gave-up holder is gone; A still holds the slot.
    let pid = b.holder_pid().expect("B saved its holder");
    wait_until("B's holder ends", || !alive(pid));
    assert!(m.held("t", 0));

    // B again, waiting while A's post step gives the slot back.
    let waiting = b.start(&[("name", "t"), ("lock-dir", &locks)]);
    std::thread::sleep(Duration::from_millis(1500));
    let r = a.post();
    assert_eq!(r.code, 0, "{}", r.log);
    assert!(r.log.contains("gave back the slot"), "{}", r.log);
    let out = waiting.wait_with_output().unwrap();
    assert!(out.status.success());
    let summary = b.file("summary");
    assert!(
        summary.contains("| 0 of 1 | o/r run run-a.1 job test"),
        "{summary}"
    );
    assert!(m.held("t", 0));
    let r = b.post();
    assert_eq!(r.code, 0, "{}", r.log);
    wait_until("the slot is free", || !m.held("t", 0));
}

#[test]
fn a_job_cancelled_while_it_waits_leaves_no_holder_behind() {
    let m = Machine::new("slot-cancel");
    let locks = m.locks();
    let (a, b) = (m.job("run-a"), m.job("run-b"));
    assert_eq!(
        a.main("self-hosted", &[("name", "t"), ("lock-dir", &locks)])
            .code,
        0
    );

    // B's main step is killed while it waits, as a cancelled step is.
    let mut waiting = b.start(&[("name", "t"), ("lock-dir", &locks)]);
    wait_until("B saved its holder", || b.holder_pid().is_some());
    waiting.kill().unwrap();
    waiting.wait().unwrap();
    let pid = b.holder_pid().unwrap();
    assert!(alive(pid), "the detached holder outlives its step");
    // B's post step (post-if: always()) ends it before it can take the slot.
    let r = b.post();
    assert_eq!(r.code, 0, "{}", r.log);
    wait_until("B's holder ends", || !alive(pid));

    assert_eq!(a.post().code, 0);
    wait_until("the slot is free", || !m.held("t", 0));
}

#[test]
fn slots_lets_that_many_jobs_hold_at_once() {
    let m = Machine::new("slot-two");
    let locks = m.locks();
    let inputs = [
        ("name", "t"),
        ("lock-dir", &*locks),
        ("slots", "2"),
        ("wait-minutes", "0"),
    ];
    let jobs = [m.job("run-a"), m.job("run-b"), m.job("run-c")];
    assert!(
        jobs[0]
            .main("self-hosted", &inputs)
            .log
            .contains("took slot 0")
    );
    assert!(
        jobs[1]
            .main("self-hosted", &inputs)
            .log
            .contains("took slot 1")
    );
    let r = jobs[2].main("self-hosted", &inputs);
    assert!(r.log.contains("No slot was free"), "{}", r.log);
    assert_eq!(jobs[0].post().code, 0);
    wait_until("slot 0 is free", || !m.held("t", 0));
    let r = jobs[2].main("self-hosted", &inputs);
    assert!(r.log.contains("took slot 0"), "{}", r.log);
    for j in &jobs[1..] {
        assert_eq!(j.post().code, 0);
    }
}

/// Another account's lock file cannot be opened for writing, nor with
/// O_CREAT under fs.protected_regular = 2: the action opens it read-only,
/// which is enough for flock(2).
#[test]
fn a_lock_file_this_account_cannot_write_is_still_a_slot() {
    let m = Machine::new("slot-readonly");
    let locks = m.locks();
    let file = format!("{locks}/spl-asdlc-t.0.lock");
    std::fs::write(&file, "").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o444)).unwrap();
    let job = m.job("run-a");
    let r = job.main("self-hosted", &[("name", "t"), ("lock-dir", &locks)]);
    assert!(r.log.contains("took slot 0"), "{}", r.log);
    assert!(m.held("t", 0));
    assert_eq!(job.post().code, 0);
}

#[test]
fn fifo_and_socket_locks_fail_open_with_a_warning_before_the_deadline() {
    let m = Machine::new("slot-special");
    let locks = m.locks();
    let fifo = format!("{locks}/spl-asdlc-pipe.0.lock");
    assert!(Command::new("mkfifo").arg(fifo).status().unwrap().success());

    // Keep the socket address short even under a long runner temp path.
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixListener;
    let dir = std::fs::File::open(&locks).unwrap();
    let _socket = UnixListener::bind(format!(
        "/proc/self/fd/{}/spl-asdlc-sock.0.lock",
        dir.as_raw_fd()
    ))
    .unwrap();

    for name in ["pipe", "sock"] {
        let job = m.job(name);
        let inputs = [
            ("name", name),
            ("lock-dir", &locks),
            ("wait-minutes", "0.1"),
        ];
        // A blocking open happens before the action starts its own six-second timer.
        let mut child = job
            .command("main.js", "self-hosted", &inputs)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(6);
        while child.try_wait().unwrap().is_none() {
            if Instant::now() >= deadline {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("host-slot blocked on {name}");
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let r = finish(child.wait_with_output().unwrap());
        assert_eq!(r.code, 0, "{}", r.log);
        assert!(
            r.log
                .contains("::warning title=host-slot::No lock file of this name can be opened"),
            "{}",
            r.log
        );
        assert_eq!(job.file("state"), "");
    }
}

#[test]
fn a_lock_that_cannot_be_used_fails_open_with_a_warning() {
    let m = Machine::new("slot-broken");
    let locks = m.locks();
    // Not a regular file: whoever made it, the slot is unusable.
    std::fs::create_dir(format!("{locks}/spl-asdlc-t.0.lock")).unwrap();
    let job = m.job("run-a");
    let r = job.main("self-hosted", &[("name", "t"), ("lock-dir", &locks)]);
    assert_eq!(r.code, 0, "{}", r.log);
    assert!(
        r.log
            .contains("::warning title=host-slot::Lock files that cannot be opened"),
        "{}",
        r.log
    );
    assert!(
        r.log.contains("No lock file of this name can be opened"),
        "{}",
        r.log
    );
    assert_eq!(job.file("state"), "");

    let r = job.main(
        "self-hosted",
        &[("name", "t"), ("lock-dir", "/no/such/dir")],
    );
    assert_eq!(r.code, 0, "{}", r.log);
    assert!(
        r.log
            .contains("The lock directory /no/such/dir cannot be used"),
        "{}",
        r.log
    );
}

#[test]
fn an_invalid_input_is_the_callers_error() {
    let m = Machine::new("slot-input");
    let job = m.job("run-a");
    for (k, v) in [
        ("name", "../x"),
        ("slots", "0"),
        ("slots", "1.5"),
        ("wait-minutes", "-1"),
        ("lock-dir", "relative"),
    ] {
        let r = job.main("self-hosted", &[(k, v)]);
        assert_eq!(r.code, 1, "{k}={v}: {}", r.log);
        assert!(r.log.contains("::error title=host-slot::"), "{}", r.log);
    }
}
