# Sharing a machine between self-hosted runners: `host-slot`

Several self-hosted runners on one machine run their jobs at the same time. When those jobs build and test, they compete for the same disk: on a modest SSD, three builds at once can saturate it, and each job then runs several times slower than alone, until jobs pass their `timeout-minutes`. Giving each job a lower I/O priority does not help with an I/O scheduler that ignores priorities (`mq-deadline`, `none`), and changing the scheduler needs root. What a runner can do without privilege is admission: the heavy steps take turns.

The `host-slot` action (`actions/host-slot`, its inputs in its `README.md`) is that admission. A job takes one of the machine's slots before its heavy steps and gives it back when it ends; the jobs of every runner, repository and Unix account that name the same slots take them in turn.

## Using it

Put it as a step of its own just before the heavy steps of a job, as `docs/setup/examples/pr.yml` does for its `test` job:

- **Timeouts.** The wait is the `host-slot` step's, never the heavy step's. Give the heavy step its own `timeout-minutes` for the work, and the job a `timeout-minutes` that adds `wait-minutes` to it. A job that waits long is then never cut short in the middle of its work.
- **Which steps.** The slot is held until the job ends. Take it in the jobs that do heavy I/O (a compilation, a dependency install, a test suite that writes a database), not in the short jobs (a lint, a title check): they would wait for nothing.
- **Names.** Jobs that give the same `name` share its slots, whatever their repository or account. One name per machine resource is enough: `ci-heavy`, the default. `slots` sets how many jobs of the name run at once: 1 on a machine whose disk takes one build, more on a larger one. Every caller of a name should give the same `slots`.
- **On GitHub's runners** (`runner.environment` is not `self-hosted`) the action does nothing: one caller serves both kinds of runner.

The job's summary shows the wait, the slot taken and the job that held it before (its repository, run and job): the measure of how much the machine is shared. A wait longer than five minutes also prints in the log, every five minutes, who holds each slot.

## How it works

Each slot is a lock file, `<lock-dir>/spl-asdlc-<name>.<i>.lock` (`/dev/shm` by default). The first job to need one creates it, empty and readable by every account (0644); every job then opens it **read-only**, without `O_CREAT`, and takes an exclusive `flock(2)` on it. A read-only descriptor is enough for `flock(2)`, and two descriptors on the same file exclude each other whatever account opened them.

Read-only matters: in a world-writable sticky directory such as `/dev/shm` or `/tmp`, with the kernel's `fs.protected_regular = 2` (Ubuntu's default), an `open` with `O_CREAT` of a file another account owns is refused (`EACCES`), even when the file already exists. `flock(1)` given a path opens it that way, so a plain `flock <file> <command>` cannot share a lock between accounts there; the action never asks for `O_CREAT` on an existing file.

The lock must outlive the step that takes it, and a JavaScript action has no lock of its own: the main step starts a detached holder (`holder.sh`) with the descriptors, which tries the slots until one is free or `wait-minutes` pass, then keeps the lock in a `sleep` named `spl-asdlc-host-slot`. The main step returns once the holder holds a slot. The post step (`post-if: always()`) ends the holder, after a success, a failure or a cancellation, and also a holder still waiting when its step was cancelled. Should the post step never run, the runner's cleanup of a job's orphan processes ends the holder at the end of the job, and the holder itself ends after six hours.

Each holder also writes who it is to `<lock-dir>/spl-asdlc-<name>.<i>.holder.<uid>` (one file per account, since an account cannot rewrite another's): the next job reads the newest one to name its previous holder.

**It fails open.** No `flock(1)` (`util-linux`), no lock directory, a lock file that cannot be opened (not a regular file, no read permission), a failure of `flock(1)`, or a wait past `wait-minutes`: the step writes a warning and the job goes on without a slot. A broken or stuck lock slows the machine at worst; it never stops the CI. An invalid input (a `slots` of 0, a relative `lock-dir`) is the caller's error, and fails the step.

What the machine needs: Linux, `flock(1)`, and a lock directory every runner account can write (`/dev/shm` usually is). Nothing to install as root, no group to share.

## Checking it on a machine

The action's tests (`tests/workflows/host_slot.rs`) run it under one account: two jobs never hold one slot together, a cancelled job leaves no holder, a lock file the account cannot write is still a slot, a broken lock fails open. What they cannot run is two accounts. To check that on a machine whose runners run under several accounts, as each of two accounts `A` and `B`:

With `F=/dev/shm/spl-asdlc-ci-heavy.0.lock`:

1. As `A`: `[ -e "$F" ] || (umask 022 && : > "$F")`, then `( flock -x 9 && sleep 60 ) 9< "$F"`. `A` holds the slot for a minute.
2. As `B`, meanwhile: `flock -n -E 75 -x 8 8< "$F"; echo $?` prints `75`: the slot is held across accounts. `flock -n "$F" true` fails with `Permission denied` where `fs.protected_regular` is 2: the reason the action opens read-only.
3. As `B`, once `A`'s minute is over, the same command prints `0`.

In CI, the summaries of two jobs of different accounts that ran close together show it too: the second names the first as its previous holder, and its wait covers the first one's heavy steps.
