//! The `spl-asdlc` command line (`docs/reference/07-the-bridge.md`, Verbs).
//!
//! Exit codes: 0 success, 1 a judgement says no (invalid configuration,
//! incomplete contract, no GO), 2 the command could not run (usage, I/O).

use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

use crate::config::{self, Config};

#[derive(Debug, Parser)]
#[command(name = "spl-asdlc", version, about = "The SPL-ASDLC bridge")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run ticks continuously, updating within the major chosen in runner config.
    Runner {
        #[arg(long, default_value = "spl-asdlc-runner.toml")]
        file: PathBuf,
    },
    /// Install the newest stable binary of the explicitly requested major.
    Update {
        #[arg(long)]
        major: u64,
    },
    /// Configuration commands.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// Ticket commands.
    Ticket {
        #[command(subcommand)]
        command: TicketCommand,
    },
    /// Business-rule commands.
    Rules {
        #[command(subcommand)]
        command: RulesCommand,
    },
    /// Run one repository continuously, polling and optionally pulling webhook wakes.
    Watch {
        #[arg(long, default_value = config::DEFAULT_PATH)]
        file: PathBuf,
        #[arg(long)]
        instance: Option<PathBuf>,
    },
    /// One pass of the bridge over the repository of each configuration.
    Tick {
        /// A configuration (`.spl-asdlc/config.toml`); repeat for several repositories.
        #[arg(long = "file", default_value = config::DEFAULT_PATH)]
        files: Vec<PathBuf>,
        /// The instance overlay of a single `--file` (default: `config.instance.toml`
        /// beside each file, when present).
        #[arg(long)]
        instance: Option<PathBuf>,
        /// Read for real, write nothing: print what the tick would do.
        #[arg(long)]
        dry_run: bool,
        /// Reconcile workflow pins with this binary before the normal pass.
        #[arg(long, hide = true)]
        sync_pins: bool,
        /// The action log (default: the user's state directory).
        #[arg(long, visible_alias = "action-log")]
        log: Option<PathBuf>,
    },
    /// One pass of the GitHub → tracker sync over the repository of each
    /// configuration: the PRs linked to the tickets that name them, and
    /// each PR's status and reviews recorded on its open tickets.
    Sync {
        /// A configuration (`.spl-asdlc/config.toml`); repeat for several repositories.
        #[arg(long = "file", default_value = config::DEFAULT_PATH)]
        files: Vec<PathBuf>,
        /// The instance overlay of a single `--file` (default: `config.instance.toml`
        /// beside each file, when present).
        #[arg(long)]
        instance: Option<PathBuf>,
        /// Read for real, write nothing: print what the sync would write.
        #[arg(long)]
        dry_run: bool,
        /// The action log, beside which the sync keeps its memory
        /// (`<stem>.sync.json`; default: the user's state directory).
        #[arg(long, visible_alias = "action-log")]
        log: Option<PathBuf>,
    },
    /// The release cycle's verbs (`docs/reference/09-human-gestures.md`).
    Release {
        #[command(subcommand)]
        command: ReleaseCommand,
        /// The configuration of the product.
        #[arg(long, global = true, default_value = config::DEFAULT_PATH)]
        file: PathBuf,
        /// The instance overlay (default: `config.instance.toml` beside the file, when present).
        #[arg(long, global = true)]
        instance: Option<PathBuf>,
        /// The product, checked against the configuration.
        #[arg(long, global = true)]
        product: Option<String>,
    },
    /// Verify the setup of the repository a configuration names.
    Doctor {
        #[arg(long, default_value = config::DEFAULT_PATH)]
        file: PathBuf,
        /// The instance overlay (default: `config.instance.toml` beside the file, when present).
        #[arg(long)]
        instance: Option<PathBuf>,
        /// Print the checks as a JSON array: each one's name, state, detail
        /// and the gesture that fixes it.
        #[arg(long)]
        json: bool,
        /// The host named by the `bridge-host` check.
        #[arg(long, default_value = "spl-asdlc binary")]
        host: String,
    },
}

#[derive(Debug, Subcommand)]
enum ReleaseCommand {
    /// The GO decision and its inputs (exit 1 when there is no GO), or that
    /// no cycle is in flight once the last one closed (exit 0).
    Status {
        #[arg(long)]
        json: bool,
        /// The release branch of the cycle to read, while several cycles
        /// are in flight (a patch beside an open cycle).
        #[arg(long)]
        branch: Option<String>,
    },
    /// Dispatch the cut workflow: the next candidate, or a new cycle.
    Cut {
        #[arg(long, conflicts_with = "branch")]
        open: bool,
        /// The release branch to cut the next candidate on, while several
        /// cycles are in flight (a patch beside an open cycle).
        #[arg(long)]
        branch: Option<String>,
    },
    /// Start a patch release from the published release, carrying merged PRs.
    /// With `--break-glass`, when the bridge itself is broken: prepare the
    /// patch in a checkout instead, with no bridge and no workflow, and stop
    /// before the tag with the commands of the go (ASDLC-KEUY).
    Patch {
        /// A PR already merged into the default branch; repeat for several PRs.
        #[arg(
            long = "pr",
            required_unless_present = "break_glass",
            conflicts_with = "break_glass",
            value_delimiter = ','
        )]
        pulls: Vec<u64>,
        /// Prepare the patch in the checkout `--dir`, without the bridge: a
        /// release branch from the tag in production, the `--commit`s
        /// cherry-picked on it, the patch version and its notes, the
        /// `--test`s run. Pushes and tags nothing; prints the go's commands.
        #[arg(long, requires_all = ["commits", "tests"])]
        break_glass: bool,
        /// `--break-glass`: a commit merged into the default branch; repeat
        /// for several.
        #[arg(long = "commit", requires = "break_glass", value_delimiter = ',')]
        commits: Vec<String>,
        /// `--break-glass`: the project's tests, run with `sh -c` in the
        /// checkout; repeat for several.
        #[arg(long = "test", requires = "break_glass")]
        tests: Vec<String>,
        /// `--break-glass`: the release tag in production (default: the
        /// highest release tag).
        #[arg(long, requires = "break_glass")]
        from: Option<String>,
        /// `--break-glass`: the repository's working tree.
        #[arg(long, default_value = ".", requires = "break_glass")]
        dir: PathBuf,
        /// `--break-glass`: the remote to fetch from and push to.
        #[arg(long, default_value = "origin", requires = "break_glass")]
        remote: String,
        /// `--break-glass`: the default branch (default: the remote's HEAD).
        #[arg(long, requires = "break_glass")]
        default_branch: Option<String>,
        /// `--break-glass`: `<owner>/<repo>` for the notes' links (default:
        /// `product.repository`).
        #[arg(long, requires = "break_glass")]
        repository: Option<String>,
        /// `--break-glass`: read the remote as last fetched.
        #[arg(long, requires = "break_glass")]
        no_fetch: bool,
        /// `--break-glass`: give the go and run it, once the tests pass: the
        /// release branch, a candidate, its gate waited for green, then the
        /// release tag and the release (ASDLC-9J6P). Any refusal stops
        /// before the release tag. Uses the identity `gh` is logged in as.
        #[arg(long, requires = "break_glass")]
        publish: bool,
    },
    /// Prepare the next release in a checkout of the release branch: compute
    /// its version from the commits since the last release, write it into the
    /// version files and the CHANGELOG, and write its notes. Prints
    /// `version=`, `tag=` and `previous-tag=` lines; exit 1 when there is
    /// nothing to release. Reads the repository's file only, never an
    /// instance overlay, and talks to no service.
    Prepare {
        /// Force this version (`X.Y.Z`) instead of the computed one.
        #[arg(long = "version")]
        forced: Option<String>,
        /// Write the release notes (the CHANGELOG section) to this file.
        #[arg(long)]
        notes: Option<PathBuf>,
        /// The repository's working tree.
        #[arg(long, default_value = ".")]
        dir: PathBuf,
        /// `<owner>/<repo>` for the links of the notes (default: `product.repository`).
        #[arg(long)]
        repository: Option<String>,
        /// The date of the CHANGELOG heading, `YYYY-MM-DD` (default: today, UTC).
        #[arg(long)]
        date: Option<String>,
        /// Compute and print; write no file of the working tree.
        #[arg(long)]
        dry_run: bool,
    },
    /// Change whether a finding blocks the release.
    Requalify {
        ticket: String,
        /// `true`: the finding blocks the release; `false`: it is logged for later.
        #[arg(long, action = clap::ArgAction::Set)]
        blocking: bool,
        #[arg(long)]
        reason: String,
    },
    /// Abandon the cycle in flight.
    Abandon {
        /// The release branch of the cycle to abandon, required while
        /// several cycles are in flight (a patch beside an open cycle).
        #[arg(long, conflicts_with = "version")]
        branch: Option<String>,
        /// The version (`X.Y.Z`) of the cycle to abandon: the cycle whose
        /// candidate tags carry it, among the cycles in flight.
        #[arg(long)]
        version: Option<String>,
    },
    /// Retract a release whose publication failed before anything was
    /// deployed: delete its GitHub release and its tag, say so on the release
    /// issue; the next candidate takes the version. Refused when a deploy or
    /// a merge back ran, or when the publication run cannot be read.
    Retract {
        /// The release tag (`release.release_tag`).
        tag: String,
    },
}

#[derive(Debug, Subcommand)]
enum TicketCommand {
    /// The refinement gate (`docs/reference/01-ticket-contract.md`): says whether a
    /// ticket's contract is complete, or lists what is missing (exit 1).
    Check {
        /// The ticket's identifier in the configured tracker.
        item: Option<String>,
        /// Judge a description read from this file instead (`-` for stdin).
        #[arg(long, conflicts_with = "item")]
        description: Option<PathBuf>,
        /// The configuration naming the tracker.
        #[arg(long, default_value = config::DEFAULT_PATH)]
        file: PathBuf,
        /// The instance overlay (default: `config.instance.toml` beside the file, when present).
        #[arg(long)]
        instance: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
enum RulesCommand {
    /// Split a one-file register of rules (`## BR-<PRODUCT>-<NNN>: <title>`
    /// headings) into the registry, one file per rule; a rule that already has
    /// its file is kept as it is.
    Split {
        /// The register, e.g. `docs/business-rules.md`, as the rules' Evidence names it.
        register: PathBuf,
        /// The registry to write into.
        #[arg(long, default_value = crate::method::business_rules::REGISTRY_DIR)]
        out: PathBuf,
    },
    /// Check the registry at a commit of a checkout: each rule file's
    /// format, and the tests each `Enforced` rule cites. With `--base`,
    /// only the errors the commit brings fail (a PR); without it, every
    /// error does (a release candidate). Exit 1 on an error, 2 when the
    /// registry cannot be read.
    Check {
        /// The checkout.
        #[arg(long, default_value = ".")]
        dir: PathBuf,
        /// The commit to check.
        #[arg(long, default_value = "HEAD")]
        rev: String,
        /// The commit to compare with (a PR's base): its errors do not fail.
        #[arg(long)]
        base: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
enum ConfigCommand {
    /// Validate a configuration; exits 1 and lists every problem when it is invalid.
    Check {
        /// The file to check.
        #[arg(long, default_value = config::DEFAULT_PATH)]
        file: PathBuf,
        /// The instance overlay (default: `config.instance.toml` beside the file, when present).
        #[arg(long)]
        instance: Option<PathBuf>,
    },
}

/// Run the command line; `args` includes the program name.
pub fn run<I, T>(args: I) -> ExitCode
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(e) => {
            let _ = e.print();
            return if e.use_stderr() {
                ExitCode::from(2)
            } else {
                ExitCode::SUCCESS
            };
        }
    };
    let mut out = std::io::stdout().lock();
    let mut err = std::io::stderr().lock();
    match cli.command {
        Command::Runner { file } => match crate::update::runner(&file) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                let _ = writeln!(err, "runner: {e}");
                ExitCode::from(2)
            }
        },
        Command::Update { major } => {
            match std::env::current_exe()
                .map_err(|e| e.to_string())
                .and_then(|path| crate::update::update(&path, major))
            {
                Ok(Some(version)) => {
                    let _ = writeln!(out, "installed {version}");
                    ExitCode::SUCCESS
                }
                Ok(None) => {
                    let _ = writeln!(out, "no newer stable release in major {major}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    let _ = writeln!(err, "update: {e}");
                    ExitCode::from(2)
                }
            }
        }
        Command::Config {
            command: ConfigCommand::Check { file, instance },
        } => config_check(&file, instance.as_deref(), &mut out, &mut err),
        Command::Ticket {
            command:
                TicketCommand::Check {
                    item,
                    description,
                    file,
                    instance,
                },
        } => ticket_check(
            item,
            description,
            &file,
            instance.as_deref(),
            &mut out,
            &mut err,
        ),
        Command::Rules {
            command: RulesCommand::Split { register, out: dir },
        } => rules_split(&register, &dir, &mut out, &mut err),
        Command::Rules {
            command: RulesCommand::Check { dir, rev, base },
        } => rules_check(&dir, &rev, base.as_deref(), &mut out, &mut err),
        Command::Watch { file, instance } => watch(&file, instance.as_deref(), &mut out, &mut err),
        Command::Tick {
            files,
            instance,
            dry_run,
            sync_pins,
            log,
        } => tick(
            &files,
            instance.as_deref(),
            dry_run,
            sync_pins,
            log,
            Reach::process(),
            &mut out,
            &mut err,
        ),
        Command::Sync {
            files,
            instance,
            dry_run,
            log,
        } => sync(
            &files,
            instance.as_deref(),
            dry_run,
            log,
            Reach::process(),
            &mut out,
            &mut err,
        ),
        Command::Release {
            command,
            file,
            instance,
            product,
        } => release(
            command,
            &file,
            instance.as_deref(),
            product.as_deref(),
            Reach::process(),
            &mut out,
            &mut err,
        ),
        Command::Doctor {
            file,
            instance,
            json,
            host,
        } => doctor(
            &file,
            instance.as_deref(),
            json,
            &host,
            Reach::process(),
            &mut out,
            &mut err,
        ),
    }
}

/// How a verb reaches the services: the environment its clients read
/// (secrets, the state directory), and the GitHub client, built from the
/// configuration unless one is given. The program reaches the process's;
/// the tests give a fake GitHub, and the tracker is always the
/// configuration's (a Livela one through the runner's socket).
#[derive(Clone, Copy)]
struct Reach<'a> {
    env: &'a dyn Fn(&str) -> Option<String>,
    github: Option<&'a dyn crate::github::GitHub>,
}

impl Reach<'static> {
    fn process() -> Reach<'static> {
        Reach {
            env: &crate::host::process_env,
            github: None,
        }
    }
}

/// The GitHub client of a verb: the one the configuration asks for, or the
/// one a [`Reach`] gives.
enum Hub<'a> {
    Built(crate::github::RestGitHub),
    Given(&'a dyn crate::github::GitHub),
}

/// What a verb needs: the configuration and the two clients.
struct Connected<'a> {
    config: Config,
    /// The instance overlay merged into the configuration, if any.
    instance: Option<config::Source>,
    hub: Hub<'a>,
    tracker: Box<dyn crate::tracker::Tracker>,
    repo: crate::github::RepoSlug,
    login: String,
}

impl Connected<'_> {
    fn github(&self) -> &dyn crate::github::GitHub {
        match &self.hub {
            Hub::Built(g) => g,
            Hub::Given(g) => *g,
        }
    }

    /// The first line of a pass: under which names it writes.
    fn names(&self, dry_run: bool) -> String {
        let tracker_name = self
            .tracker
            .identity()
            .map(|u| u.name)
            .unwrap_or_else(|e| format!("unknown ({e})"));
        format!(
            "{}: GitHub as {}, {} as {}{}",
            self.repo,
            self.login,
            self.config.tracker.kind,
            tracker_name,
            if dry_run {
                " — dry run, nothing is written"
            } else {
                ""
            }
        )
    }
}

/// The configuration of `file`, merged with its instance overlay.
fn load(
    file: &std::path::Path,
    instance: Option<&std::path::Path>,
) -> Result<(Config, Option<config::Source>), String> {
    Config::load_with(file, instance).map_err(|errors| {
        format!(
            "{}: invalid configuration\n{}",
            file.display(),
            errors
                .0
                .iter()
                .map(|e| format!("  {e}"))
                .collect::<Vec<_>>()
                .join("\n")
        )
    })
}

fn connect<'a>(
    file: &std::path::Path,
    instance: Option<&std::path::Path>,
    reach: Reach<'a>,
) -> Result<Connected<'a>, String> {
    let (config, instance) = load(file, instance)?;
    let hub = match reach.github {
        Some(g) => Hub::Given(g),
        None => Hub::Built(crate::host::github(&config, reach.env)?),
    };
    let tracker = crate::host::tracker(&config, reach.env)?;
    let repo = crate::github::RepoSlug::parse(&config.product.repository)
        .ok_or("product.repository is not <owner>/<repo>")?;
    let mut c = Connected {
        config,
        instance,
        hub,
        tracker,
        repo,
        login: String::new(),
    };
    c.login = c
        .github()
        .identity()
        .map_err(|e| format!("GitHub identity: {e}"))?
        .login();
    Ok(c)
}

/// What a pass over one repository says to [`each_repository`].
enum Step {
    /// Clean, or nothing to do.
    Done,
    /// This repository's pass failed with this code; the others go on.
    Failed(u8),
    /// No repository can run: stop with this code.
    Abort(u8),
}

/// A pass over the repository of each configuration, connected first: one
/// that cannot start costs no other (`tick` and `sync`).
fn each_repository<'a>(
    files: &[PathBuf],
    instance: Option<&std::path::Path>,
    reach: Reach<'a>,
    out: &mut dyn Write,
    err: &mut dyn Write,
    mut pass: impl FnMut(&std::path::Path, Connected<'a>, &mut dyn Write, &mut dyn Write) -> Step,
) -> ExitCode {
    if instance.is_some() && files.len() > 1 {
        let _ = writeln!(
            err,
            "--instance names the overlay of one configuration: with several --file, each file's overlay is the one beside it (<stem>.instance.toml, {} beside a {})",
            config::INSTANCE_FILE_NAME,
            config::FILE_NAME
        );
        return ExitCode::from(2);
    }
    let mut code = ExitCode::SUCCESS;
    for file in files {
        let c = match connect(file, instance, reach) {
            Ok(c) => c,
            Err(e) => {
                // One repository that cannot start costs no other.
                let _ = writeln!(err, "{e}");
                code = ExitCode::from(2);
                continue;
            }
        };
        match pass(file, c, out, err) {
            Step::Done => {}
            Step::Failed(n) => code = ExitCode::from(n),
            Step::Abort(n) => return ExitCode::from(n),
        }
    }
    code
}

#[allow(clippy::too_many_arguments)]
fn tick(
    files: &[PathBuf],
    instance: Option<&std::path::Path>,
    dry_run: bool,
    sync_pins: bool,
    log_path: Option<PathBuf>,
    reach: Reach,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    use crate::action_log::{self, ActionLog};
    use crate::lock::TickLock;
    let env = reach.env;
    each_repository(files, instance, reach, out, err, |_, c, out, err| {
        // One tick at a time per repository (spec 07 invariant 8), beside
        // its action log. The dry run writes nothing and takes no lock.
        let log_file = if dry_run {
            None
        } else {
            match log_path
                .clone()
                .or_else(|| ActionLog::default_path(&c.repo, env))
            {
                Some(p) => Some(p),
                None => {
                    let _ = writeln!(err, "no state directory is known: pass --log <file>");
                    return Step::Abort(2);
                }
            }
        };
        let _lock = match &log_file {
            Some(p) => {
                let lock_path = TickLock::beside(p);
                match TickLock::try_acquire(&lock_path) {
                    Ok(Some(l)) => Some(l),
                    Ok(None) => {
                        let _ = writeln!(
                            out,
                            "{}",
                            crate::lock::already_running(&c.repo.to_string(), &lock_path)
                        );
                        return Step::Done;
                    }
                    Err(e) => {
                        let _ = writeln!(
                            err,
                            "{}: the tick lock {} could not be taken: {e}",
                            c.repo,
                            lock_path.display()
                        );
                        return Step::Failed(2);
                    }
                }
            }
            None => None,
        };
        let _ = writeln!(out, "{}", c.names(dry_run));
        let signal = crate::job::channels(&c.config, env);
        let intents = crate::dry::Intents::default();
        let dry_github = crate::dry::DryGitHub {
            inner: c.github(),
            intents: &intents,
        };
        let dry_tracker = crate::dry::DryTracker {
            inner: c.tracker.as_ref(),
            intents: &intents,
        };
        let dry_signal = crate::dry::DrySignal { intents: &intents };
        let forbidden_words = crate::tick::release_note::parse_forbidden_words(
            env(crate::tick::release_note::FORBIDDEN_WORDS_ENV).as_deref(),
        );
        let t = crate::tick::Tick {
            config: &c.config,
            repo: c.repo.clone(),
            github: if dry_run { &dry_github } else { c.github() },
            tracker: if dry_run {
                &dry_tracker
            } else {
                c.tracker.as_ref()
            },
            signal: if dry_run {
                &dry_signal
            } else {
                signal.as_ref()
            },
            github_login: c.login.clone(),
            now: crate::github::Timestamp::now(),
            deadline: None,
            dry_run,
            method_texts: Default::default(),
            low_quota: false,
            forbidden_words,
        };
        let mut log = match log_file {
            Some(p) => ActionLog::at(p),
            None => ActionLog::in_memory(),
        };
        let report = crate::tick::run_with_pin_sync(&t, &mut log, sync_pins);
        let mut step = Step::Done;
        // A waiting note is said by the report's own line below.
        for e in log
            .entries()
            .iter()
            .filter(|e| e.outcome != action_log::Outcome::Waiting)
        {
            let _ = writeln!(out, "{}", action_log::describe(e));
        }
        if dry_run {
            for line in intents.lines() {
                let _ = writeln!(out, "  would write: {line}");
            }
        }
        if let Err(e) = log.flush() {
            let _ = writeln!(err, "the action log could not be written: {e}");
            step = Step::Failed(1);
        }
        for f in &report.failures {
            let _ = writeln!(err, "{}: {f}", c.repo);
        }
        for line in report.waiting_lines() {
            let _ = writeln!(out, "{}: {line}", c.repo);
        }
        let _ = writeln!(out, "{}: {}", c.repo, report.summary());
        if !report.ok() {
            step = Step::Failed(1);
        }
        step
    })
}

/// `sync`: one pass of the GitHub -> tracker sync (`crate::sync`) over the
/// repository of each configuration, with the clients and the overlay of
/// `tick`. Its memory and its lock are beside the action log.
fn sync(
    files: &[PathBuf],
    instance: Option<&std::path::Path>,
    dry_run: bool,
    log_path: Option<PathBuf>,
    reach: Reach,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let env = reach.env;
    each_repository(files, instance, reach, out, err, |file, c, out, err| {
        let _ = writeln!(out, "{}", c.names(dry_run));
        let intents = crate::dry::Intents::default();
        let dry_tracker = crate::dry::DryTracker {
            inner: c.tracker.as_ref(),
            intents: &intents,
        };
        let host = crate::job::Host {
            config_path: file,
            tracker: if dry_run {
                &dry_tracker
            } else {
                c.tracker.as_ref()
            },
            budget: None,
            log_path: log_path.clone(),
            env,
        };
        let outcome = if dry_run {
            let dry_github = crate::dry::DryGitHub {
                inner: c.github(),
                intents: &intents,
            };
            crate::sync::dry_pass_with(&host, &c.config, &dry_github)
        } else {
            crate::sync::pass_with(&host, &c.config, c.github())
        };
        for line in intents.lines() {
            let _ = writeln!(out, "  would write: {line}");
        }
        if outcome.ok {
            let _ = writeln!(out, "{}", outcome.message);
            Step::Done
        } else {
            let _ = writeln!(err, "{}", outcome.message);
            Step::Failed(1)
        }
    })
}

fn who() -> String {
    crate::host::process_env("USER")
        .or_else(|| crate::host::process_env("USERNAME"))
        .unwrap_or_else(|| "a human at the command line".to_string())
}

fn release(
    command: ReleaseCommand,
    file: &std::path::Path,
    instance: Option<&std::path::Path>,
    product: Option<&str>,
    reach: Reach,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    if let ReleaseCommand::Prepare {
        forced,
        notes,
        dir,
        repository,
        date,
        dry_run,
    } = command
    {
        let options = crate::prepare::Options {
            dir,
            version: forced,
            notes,
            date,
            repository,
            dry_run,
        };
        return prepare(file, instance, product, &options, out, err);
    }
    if let ReleaseCommand::Patch {
        break_glass: true,
        commits,
        tests,
        from,
        dir,
        remote,
        default_branch,
        repository,
        no_fetch,
        publish,
        ..
    } = command
    {
        let options = crate::break_glass::Options {
            dir,
            commits,
            from,
            tests,
            remote,
            default_branch,
            repository,
            date: None,
            stamp: None,
            no_fetch,
        };
        return break_glass(file, instance, product, &options, publish, out, err);
    }
    let c = match connect(file, instance, reach) {
        Ok(c) => c,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return ExitCode::from(2);
        }
    };
    if let Some(p) = product.filter(|p| *p != c.config.product.name) {
        let _ = writeln!(
            err,
            "{} configures {}, not {p}",
            file.display(),
            c.config.product.name
        );
        return ExitCode::from(2);
    }
    let project = match crate::embed::Project::new(
        &c.config,
        c.github(),
        c.tracker.as_ref(),
        None,
        reach.env,
    ) {
        Ok(p) => p,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return ExitCode::from(2);
        }
    };
    let outcome = match command {
        ReleaseCommand::Status { json, branch } => {
            use crate::embed::ReleaseStatus;
            let status = match branch {
                Some(b) => project.release_status_on(&b),
                None => project.release_status(),
            };
            return match status {
                Ok(status) if json => {
                    let _ = writeln!(out, "{}", status.as_json());
                    status_code(&status)
                }
                Ok(ReleaseStatus::Over { release_tag, item }) => {
                    let _ = writeln!(
                        out,
                        "no cycle in flight: the last cycle closed with {release_tag} ({item})"
                    );
                    ExitCode::SUCCESS
                }
                Ok(ReleaseStatus::InFlight {
                    item,
                    candidate,
                    go,
                    reasons,
                    blockers_carried,
                    ..
                }) => {
                    let _ = writeln!(
                        out,
                        "{item} {candidate}: {}",
                        if go { "GO" } else { "no GO" }
                    );
                    for r in reasons {
                        let _ = writeln!(out, "  - {r}");
                    }
                    let _ = writeln!(out, "  Blockers-Carried: {blockers_carried}");
                    if go {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::from(1)
                    }
                }
                Err(e) => {
                    let _ = writeln!(err, "{e}");
                    ExitCode::from(1)
                }
            };
        }
        ReleaseCommand::Cut { open, branch } => match branch {
            Some(b) => project.cut_on(&b, &who()),
            None => project.cut(open, &who()),
        },
        ReleaseCommand::Patch { pulls, .. } => project.patch(&pulls, &who()),
        ReleaseCommand::Prepare { .. } => unreachable!("prepared above, with no connection"),
        ReleaseCommand::Requalify {
            ticket,
            blocking,
            reason,
        } => project.requalify(&ticket, blocking, &reason, &who()),
        ReleaseCommand::Abandon { branch, version } => match (branch, version) {
            (Some(b), _) => project.abandon_on(&b, &who()),
            (None, Some(v)) => project.abandon_version(&v, &who()),
            (None, None) => project.abandon(&who()),
        },
        ReleaseCommand::Retract { tag } => project.retract(&tag, &who()),
    };
    if outcome.done {
        let _ = writeln!(out, "{}", outcome.message);
        ExitCode::SUCCESS
    } else {
        let _ = writeln!(err, "{}", outcome.message);
        ExitCode::from(1)
    }
}

/// `release status`'s exit code: 1 when a cycle in flight has no GO.
fn status_code(status: &crate::embed::ReleaseStatus) -> ExitCode {
    match status {
        crate::embed::ReleaseStatus::InFlight { go: false, .. } => ExitCode::from(1),
        _ => ExitCode::SUCCESS,
    }
}

/// `release prepare`: the repository's file alone, read in a checkout; no
/// overlay, no client.
/// The repository's file read for a verb that runs in a checkout with no
/// connection (`release prepare`, `release patch --break-glass`).
fn preparation(
    verb: &str,
    file: &std::path::Path,
    instance: Option<&std::path::Path>,
    product: Option<&str>,
    err: &mut dyn Write,
) -> Result<crate::config::Preparation, ExitCode> {
    if instance.is_some() {
        let _ = writeln!(
            err,
            "{verb} reads the repository's file only: --instance is not taken"
        );
        return Err(ExitCode::from(2));
    }
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) => {
            let _ = writeln!(err, "{} could not be read: {e}", file.display());
            return Err(ExitCode::from(2));
        }
    };
    let prep = match Config::preparation(&text) {
        Ok(p) => p,
        Err(errors) => {
            let _ = writeln!(err, "{}: invalid configuration", file.display());
            for e in &errors.0 {
                let _ = writeln!(err, "  {e}");
            }
            return Err(ExitCode::from(2));
        }
    };
    if let Some(p) = product.filter(|p| *p != prep.product) {
        let _ = writeln!(
            err,
            "{} configures {}, not {p}",
            file.display(),
            prep.product
        );
        return Err(ExitCode::from(2));
    }
    Ok(prep)
}

/// `release patch --break-glass`: the patch prepared in a checkout, stopped
/// before the tag, with the go's commands (ASDLC-KEUY).
fn break_glass(
    file: &std::path::Path,
    instance: Option<&std::path::Path>,
    product: Option<&str>,
    options: &crate::break_glass::Options,
    publish: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let prep = match preparation("release patch --break-glass", file, instance, product, err) {
        Ok(p) => p,
        Err(code) => return code,
    };
    match crate::break_glass::run(&prep, options) {
        Ok(r) if publish => {
            let _ = writeln!(
                out,
                "Break-glass patch {} ready on {}, from {}; tests passed: {}. The go:",
                r.tag,
                r.branch,
                r.from,
                r.tests.join("; ")
            );
            let dir = if options.dir.as_os_str().is_empty() {
                std::path::Path::new(".")
            } else {
                options.dir.as_path()
            };
            let repository = options
                .repository
                .clone()
                .or_else(|| prep.repository.clone())
                .unwrap_or_default();
            match crate::break_glass::publish(
                &prep,
                dir,
                &options.remote,
                &repository,
                &r,
                &crate::break_glass::GhForge,
                crate::break_glass::Waits::default(),
            ) {
                Ok(p) => {
                    for w in &p.warnings {
                        let _ = writeln!(out, "  note: {w}");
                    }
                    let _ = writeln!(
                        out,
                        "Published {} (candidate {}, gate green): {}",
                        p.tag, p.candidate, p.release
                    );
                    let _ = writeln!(
                        out,
                        "The project's publication runs on the release and merges {} back; record the go on the ticket.",
                        r.branch
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    let _ = writeln!(err, "release patch --break-glass --publish stopped: {e}");
                    ExitCode::from(1)
                }
            }
        }
        Ok(r) => {
            let _ = writeln!(
                out,
                "Break-glass patch {} ready on {} (local only), from {}:",
                r.tag, r.branch, r.from
            );
            for (sha, subject) in &r.carried {
                let _ = writeln!(out, "  {} {subject}", &sha[..sha.len().min(12)]);
            }
            let _ = writeln!(
                out,
                "  {} chore(release): v{}",
                &r.head[..r.head.len().min(12)],
                r.version
            );
            let _ = writeln!(out, "Tests passed: {}", r.tests.join("; "));
            let _ = writeln!(out, "Notes: {}", r.notes.display());
            let _ = writeln!(
                out,
                "Nothing was pushed nor tagged. Read the commits above; once a person gives the go, run each command, one at a time, stopping at the first that fails (or run again with --publish, which does it):"
            );
            for c in &r.go {
                let _ = writeln!(out, "  {c}");
            }
            let _ = writeln!(
                out,
                "Then the project's publication runs on the published release and merges {} back; record the gesture on the ticket.",
                r.branch
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(err, "release patch --break-glass refused: {e}");
            ExitCode::from(1)
        }
    }
}

fn prepare(
    file: &std::path::Path,
    instance: Option<&std::path::Path>,
    product: Option<&str>,
    options: &crate::prepare::Options,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let prep = match preparation("release prepare", file, instance, product, err) {
        Ok(p) => p,
        Err(code) => return code,
    };
    match crate::prepare::run(&prep, options) {
        Ok(p) => {
            let _ = writeln!(out, "version={}", p.version);
            let _ = writeln!(out, "tag={}", p.tag);
            let _ = writeln!(
                out,
                "previous-tag={}",
                p.previous_tag.as_deref().unwrap_or("")
            );
            let _ = writeln!(
                err,
                "{} {} from {} ({} commit(s)); {} {}",
                if options.dry_run {
                    "Would prepare"
                } else {
                    "Prepared"
                },
                p.tag,
                p.previous_tag
                    .as_deref()
                    .unwrap_or("the repository's root (first release)"),
                p.commits,
                if options.dry_run {
                    "would write"
                } else {
                    "wrote"
                },
                p.files.join(", ")
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(err, "release prepare refused: {e}");
            ExitCode::from(1)
        }
    }
}

/// `doctor`: the checks of the library's doctor for a host
/// (`embed::Project::doctor`), the embedded version being this program's.
fn doctor(
    file: &std::path::Path,
    instance: Option<&std::path::Path>,
    json: bool,
    host: &str,
    reach: Reach,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    if let Ok(runner) = crate::update::RunnerConfig::read(file) {
        let checks = runner.queue_checks();
        if json {
            let _ = writeln!(
                out,
                "{}",
                serde_json::to_string_pretty(&checks).expect("checks serialise")
            );
        } else {
            for check in &checks {
                let _ = writeln!(out, "{check}");
            }
        }
        return if checks
            .iter()
            .all(|c| c.verdict == crate::doctor::Verdict::Ok)
        {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(1)
        };
    }
    let c = match connect(file, instance, reach) {
        Ok(c) => c,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return ExitCode::from(2);
        }
    };
    let project = match crate::embed::Project::new(
        &c.config,
        c.github(),
        c.tracker.as_ref(),
        None,
        reach.env,
    ) {
        Ok(p) => p,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return ExitCode::from(2);
        }
    };
    let checks = project.doctor(c.instance.as_ref(), host);
    if json {
        let _ = writeln!(
            out,
            "{}",
            serde_json::to_string_pretty(&checks).expect("checks serialise")
        );
    } else {
        for check in &checks {
            let _ = writeln!(out, "{check}");
        }
    }
    if checks
        .iter()
        .all(|c| c.verdict == crate::doctor::Verdict::Ok)
    {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn rules_split(
    register: &std::path::Path,
    dir: &std::path::Path,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let text = match std::fs::read_to_string(register) {
        Ok(t) => t,
        Err(e) => {
            let _ = writeln!(err, "{} could not be read: {e}", register.display());
            return ExitCode::from(2);
        }
    };
    let name = register.display().to_string().replace('\\', "/");
    let rules = match crate::method::business_rules::split::split(&name, &text) {
        Ok(r) => r,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return ExitCode::from(1);
        }
    };
    if let Err(e) = std::fs::create_dir_all(dir) {
        let _ = writeln!(err, "{} could not be created: {e}", dir.display());
        return ExitCode::from(2);
    }
    let (mut written, mut kept) = (0, Vec::new());
    for r in &rules {
        let path = dir.join(&r.name);
        if path.exists() {
            kept.push(r.id.as_str());
            continue;
        }
        if let Err(e) = std::fs::write(&path, &r.text) {
            let _ = writeln!(err, "{} could not be written: {e}", path.display());
            return ExitCode::from(2);
        }
        written += 1;
    }
    let _ = writeln!(
        out,
        "{name}: {} rule(s), {written} written to {}",
        rules.len(),
        dir.display()
    );
    if !kept.is_empty() {
        let _ = writeln!(out, "kept, their file already exists: {}", kept.join(", "));
    }
    ExitCode::SUCCESS
}

fn rules_check(
    dir: &std::path::Path,
    rev: &str,
    base: Option<&str>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    use crate::method::business_rules::{REGISTRY_DIR, check::new_errors};
    use crate::rules_check::{check_at, resolve};
    let checked = (|| {
        let head = resolve(dir, rev)?;
        // One label for both sides, so an error reads the same on each.
        let report = check_at(dir, &head, rev)?;
        let base = match base {
            Some(b) => Some((b, check_at(dir, &resolve(dir, b)?, rev)?)),
            None => None,
        };
        Ok::<_, String>((report, base))
    })();
    let (report, base) = match checked {
        Ok(c) => c,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return ExitCode::from(2);
        }
    };
    let failing = match &base {
        Some((_, b)) => new_errors(&report, b),
        None => report.errors.clone(),
    };
    for e in &failing {
        let _ = writeln!(err, "{e}");
    }
    let _ = writeln!(
        out,
        "{REGISTRY_DIR}/ at {rev}: {} rule(s), {} enforced, {} error(s)",
        report.rules,
        report.enforced,
        report.errors.len()
    );
    if let Some((b, _)) = &base {
        let _ = writeln!(
            out,
            "{} error(s) brought since {b}; {} already there, which this change does not have to fix",
            failing.len(),
            report.errors.len() - failing.len()
        );
    }
    if failing.is_empty() {
        ExitCode::SUCCESS
    } else {
        let _ = writeln!(
            err,
            "Fix each rule file under {REGISTRY_DIR}/ (title, `Status:` line, `## Rule`, `## Evidence`, `## Test`) and the tests it cites."
        );
        ExitCode::from(1)
    }
}

fn ticket_check(
    item: Option<String>,
    description: Option<PathBuf>,
    file: &std::path::Path,
    instance: Option<&std::path::Path>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    let (name, text) = match (item, description) {
        (_, Some(path)) => {
            let text = if path.as_os_str() == "-" {
                let mut s = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut s).map(|_| s)
            } else {
                std::fs::read_to_string(&path)
            };
            match text {
                Ok(t) => (path.display().to_string(), t),
                Err(e) => {
                    let _ = writeln!(err, "{} could not be read: {e}", path.display());
                    return ExitCode::from(2);
                }
            }
        }
        (Some(key), None) => {
            let config = match load(file, instance) {
                Ok((c, _)) => c,
                Err(e) => {
                    let _ = writeln!(err, "{e}");
                    return ExitCode::from(2);
                }
            };
            let tracker = match crate::host::tracker(&config, &crate::host::process_env) {
                Ok(t) => t,
                Err(e) => {
                    let _ = writeln!(err, "{e}");
                    return ExitCode::from(2);
                }
            };
            match tracker.get(&key) {
                Ok(item) => (format!("{} {}", item.key, item.title), item.description),
                Err(e) if e.is_not_found() => {
                    let (text, code) =
                        crate::method::contract::Verdict::NoTicket.ticket_check(&key);
                    let _ = write!(err, "{text}");
                    return ExitCode::from(code);
                }
                Err(e) => {
                    let _ = writeln!(err, "{e}");
                    return ExitCode::from(2);
                }
            }
        }
        (None, None) => {
            let _ = writeln!(err, "name a ticket, or pass --description <file>");
            return ExitCode::from(2);
        }
    };
    // The one verdict (rule C9VD): the bridge's gate, comment and check read it too.
    let (report, code) = crate::method::contract::Verdict::of(Some(&text)).ticket_check(&name);
    let _ = write!(out, "{report}");
    ExitCode::from(code)
}

fn config_check(
    file: &std::path::Path,
    instance: Option<&std::path::Path>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    if !file.is_file() {
        let _ = writeln!(err, "{} could not be read: no such file", file.display());
        return ExitCode::from(2);
    }
    let overlay = match config::instance_path(file, instance) {
        Ok(o) => o,
        Err(errors) => {
            let _ = writeln!(err, "{errors}");
            return ExitCode::from(2);
        }
    };
    let name = match &overlay {
        Some(o) => format!("{} with {}", file.display(), o.display()),
        None => file.display().to_string(),
    };
    match Config::load_with(file, overlay.as_deref()) {
        Ok((c, _)) => {
            let _ = writeln!(
                out,
                "{name}: valid — product {} ({}), tracker {} team {}, {} release angle(s), {}",
                c.product.name,
                c.product.repository,
                c.tracker.kind,
                c.tracker.team,
                c.release.angles.len(),
                if c.review.angle_possible() {
                    format!("{} review angle(s)", c.review.angles.len())
                } else {
                    "no PR review".to_string()
                },
            );
            ExitCode::SUCCESS
        }
        Err(errors) => {
            let _ = writeln!(
                err,
                "{name}: invalid — the bridge will not serve this repository"
            );
            for e in &errors.0 {
                let _ = writeln!(err, "  {e}");
            }
            ExitCode::from(1)
        }
    }
}

fn watch(
    file: &std::path::Path,
    instance: Option<&std::path::Path>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> ExitCode {
    use std::time::{Duration, Instant};
    let config = match Config::load_with(file, instance) {
        Ok((c, _)) => c,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return ExitCode::from(2);
        }
    };
    let interval = Duration::from_secs(u64::from(config.bridge.poll_minutes) * 60);
    let mut schedule = crate::relay::Schedule::new(interval);
    let mut elapsed = std::time::Duration::ZERO;
    let started = Instant::now();
    loop {
        if schedule.due(elapsed, false) {
            let _ = tick(
                &[file.to_path_buf()],
                instance,
                false,
                true,
                None,
                Reach::process(),
                out,
                err,
            );
            let _ = out.flush();
        }
        // One connection waits out the whole period: a hibernated relay
        // bills nothing while it is held open.
        let wait = schedule.remaining(started.elapsed());
        if config.bridge.queue_url.is_some() {
            match crate::relay::pull(
                &config.bridge,
                &config.product.repository,
                wait,
                &crate::host::process_env,
            ) {
                Ok(wake) => {
                    if schedule.due(started.elapsed(), wake) {
                        let _ = tick(
                            &[file.to_path_buf()],
                            instance,
                            false,
                            true,
                            None,
                            Reach::process(),
                            out,
                            err,
                        );
                        let _ = out.flush();
                    }
                    // Also bound traffic when a queue answers empty immediately.
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(e) => {
                    // At most one attempt per period: a relay over its plan
                    // quota or down is never hammered with reconnections.
                    let _ = writeln!(err, "webhook queue: {e}; periodic polling continues");
                    std::thread::sleep(schedule.remaining(started.elapsed()));
                }
            }
        } else {
            std::thread::sleep(wait);
        }
        elapsed = started.elapsed();
    }
}

/// Whether `args` (the program name first) parse as a command: the
/// runner's passes are commands of the program.
#[cfg(test)]
pub(crate) fn parses<I, T>(args: I) -> Result<(), String>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    Cli::try_parse_from(args)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(all(test, unix))]
mod socket_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn requalify(args: &[&str]) -> Result<(String, bool, String), String> {
        let mut argv = vec!["spl-asdlc", "release", "requalify"];
        argv.extend_from_slice(args);
        match Cli::try_parse_from(argv)
            .map_err(|e| e.to_string())?
            .command
        {
            Command::Release {
                command:
                    ReleaseCommand::Requalify {
                        ticket,
                        blocking,
                        reason,
                    },
                ..
            } => Ok((ticket, blocking, reason)),
            other => Err(format!("{other:?}")),
        }
    }

    #[test]
    fn the_retract_verb_takes_the_release_tag_and_no_force() {
        let parse = |args: &[&str]| {
            let mut argv = vec!["spl-asdlc", "release", "retract"];
            argv.extend_from_slice(args);
            Cli::try_parse_from(argv).map(|c| c.command)
        };
        match parse(&["acme-v1.2.0"]) {
            Ok(Command::Release {
                command: ReleaseCommand::Retract { tag },
                ..
            }) => assert_eq!(tag, "acme-v1.2.0"),
            other => panic!("{other:?}"),
        }
        assert!(parse(&[]).is_err(), "the tag is required");
        assert!(parse(&["acme-v1.2.0", "--force"]).is_err(), "no override");
    }

    #[test]
    fn the_requalify_verb_says_whether_the_finding_blocks() {
        assert_eq!(
            requalify(&["ABC-7", "--blocking", "false", "--reason", "cosmetic"]),
            Ok(("ABC-7".into(), false, "cosmetic".into()))
        );
        assert_eq!(
            requalify(&["ABC-7", "--blocking", "true", "--reason", "data loss"]),
            Ok(("ABC-7".into(), true, "data loss".into()))
        );
        assert!(
            requalify(&["ABC-7", "--blocking", "--reason", "r"]).is_err(),
            "a value is required"
        );
        assert!(requalify(&["ABC-7", "--blocking", "maybe", "--reason", "r"]).is_err());
        assert!(
            requalify(&["ABC-7", "--severity", "nit", "--reason", "r"]).is_err(),
            "the severities are gone"
        );
    }

    #[test]
    fn the_patch_verb_takes_prs_or_a_break_glass_with_commits_and_tests() {
        let parse = |args: &[&str]| {
            let mut argv = vec!["spl-asdlc", "release", "patch"];
            argv.extend_from_slice(args);
            Cli::try_parse_from(argv).map(|c| c.command)
        };
        match parse(&["--pr", "12,13"]) {
            Ok(Command::Release {
                command:
                    ReleaseCommand::Patch {
                        pulls, break_glass, ..
                    },
                ..
            }) => {
                assert_eq!(pulls, [12, 13]);
                assert!(!break_glass);
            }
            other => panic!("{other:?}"),
        }
        match parse(&[
            "--break-glass",
            "--commit",
            "abc123",
            "--commit",
            "def456",
            "--test",
            "cargo test --locked",
            "--from",
            "v0.28.0",
        ]) {
            Ok(Command::Release {
                command:
                    ReleaseCommand::Patch {
                        pulls,
                        break_glass,
                        commits,
                        tests,
                        from,
                        remote,
                        ..
                    },
                ..
            }) => {
                assert!(pulls.is_empty());
                assert!(break_glass);
                assert_eq!(commits, ["abc123", "def456"]);
                assert_eq!(tests, ["cargo test --locked"]);
                assert_eq!(from.as_deref(), Some("v0.28.0"));
                assert_eq!(remote, "origin");
            }
            other => panic!("{other:?}"),
        }
        assert!(parse(&[]).is_err(), "PRs or a break-glass");
        assert!(
            parse(&["--break-glass", "--test", "true"]).is_err(),
            "its commits"
        );
        assert!(
            parse(&["--break-glass", "--commit", "abc"]).is_err(),
            "its tests"
        );
        assert!(
            parse(&[
                "--pr",
                "12",
                "--break-glass",
                "--commit",
                "a",
                "--test",
                "t"
            ])
            .is_err()
        );
        assert!(
            parse(&["--pr", "12", "--commit", "abc"]).is_err(),
            "commits are break-glass only"
        );
    }

    /// ASDLC-9TXU: `sync` takes the options of `tick`; the action log is
    /// `--log` or `--action-log` for both.
    #[test]
    fn sync_takes_the_options_of_tick() {
        let parse = |args: &[&str]| {
            let argv = std::iter::once("spl-asdlc").chain(args.iter().copied());
            match Cli::try_parse_from(argv).unwrap().command {
                Command::Tick {
                    files,
                    instance,
                    dry_run,
                    log,
                    ..
                } => ("tick", files, instance, dry_run, log),
                Command::Sync {
                    files,
                    instance,
                    dry_run,
                    log,
                } => ("sync", files, instance, dry_run, log),
                other => panic!("{other:?}"),
            }
        };
        for verb in ["tick", "sync"] {
            for log_flag in ["--log", "--action-log"] {
                let (parsed, files, instance, dry_run, log) = parse(&[
                    verb,
                    "--file",
                    "a.toml",
                    "--instance",
                    "a.instance.toml",
                    "--dry-run",
                    log_flag,
                    "a.jsonl",
                ]);
                assert_eq!(parsed, verb);
                assert_eq!(files, [PathBuf::from("a.toml")]);
                assert_eq!(instance, Some(PathBuf::from("a.instance.toml")));
                assert!(dry_run);
                assert_eq!(log, Some(PathBuf::from("a.jsonl")));
            }
            let (_, files, instance, dry_run, log) = parse(&[verb]);
            assert_eq!(files, [PathBuf::from(config::DEFAULT_PATH)]);
            assert_eq!((instance, dry_run, log), (None, false, None));
        }
    }

    #[test]
    fn doctor_names_its_host() {
        for (args, want) in [
            (vec!["spl-asdlc", "doctor"], "spl-asdlc binary"),
            (vec!["spl-asdlc", "doctor", "--host", "a host"], "a host"),
        ] {
            match Cli::try_parse_from(args).unwrap().command {
                Command::Doctor { host, .. } => assert_eq!(host, want),
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn doctor_takes_json() {
        for (args, want) in [
            (vec!["spl-asdlc", "doctor"], false),
            (vec!["spl-asdlc", "doctor", "--json"], true),
        ] {
            match Cli::try_parse_from(args).unwrap().command {
                Command::Doctor { json, .. } => assert_eq!(json, want),
                other => panic!("{other:?}"),
            }
        }
    }
}
