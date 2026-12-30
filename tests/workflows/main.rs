//! The workflow shape tests (`.spl-asdlc/requirements/ci.md`, REQ-CI-012): the
//! YAML this repository ships is parsed, the repository lints run on it, and
//! the scripts of its steps are executed as shipped (never a copy), with the
//! untrusted values in the environment. The example callers of
//! `docs/setup/examples/` and this repository's own callers are checked
//! against the workflows they call.
//!
//! The lints run everywhere; the executions need `bash`, `git` and `jq`, so
//! they run on Unix only.

mod binary;
mod examples;
mod harness;
#[cfg(target_os = "linux")]
mod host_slot;
mod lints;
mod own;
#[cfg(unix)]
mod pr_checks;
#[cfg(unix)]
mod pr_edit;
#[cfg(unix)]
mod pr_guards;
#[cfg(unix)]
mod pr_title;
#[cfg(unix)]
mod release_cut;
#[cfg(unix)]
mod release_gate;
#[cfg(unix)]
mod release_publish;
#[cfg(unix)]
mod required_check;
#[cfg(unix)]
mod runner_cleanup;
#[path = "../support/template.rs"]
mod template;
