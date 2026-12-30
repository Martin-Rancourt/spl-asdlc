# host-slot

Takes one of a machine's slots for a job's heavy steps (a build, a test suite), so that the self-hosted runners sharing one machine, under one Unix account or several, run them a few at a time instead of all at once on the same disk. A no-op on a runner GitHub hosts.

```yaml
  test:
    runs-on: [self-hosted, linux]
    # The wait (wait-minutes) plus the work.
    timeout-minutes: 120
    steps:
      - uses: actions/checkout@<sha>
      - uses: <owner>/spl-asdlc/actions/host-slot@vX.Y.Z
        with:
          name: ci-heavy      # jobs that give the same name share the slots
          slots: '1'          # how many hold one at once
          wait-minutes: '90'  # past it, the job goes on without a slot
      - name: Test
        timeout-minutes: 30   # the work only: the wait was the step above
        run: make test
```

| Input | Default | Meaning |
|---|---|---|
| `name` | `ci-heavy` | The slots' name, shared by every job, repository and account that gives it. Letters, digits, `.`, `_`, `-`. |
| `slots` | `1` | How many jobs of this name hold a slot at once (1 to 64). |
| `wait-minutes` | `90` | The longest wait. Past it, a warning, and the job goes on without a slot. |
| `lock-dir` | `/dev/shm` | Where the lock files live: a directory every account of the machine shares, world-writable and sticky. |

The slot is held from this step to the end of the job: its post step (`post-if: always()`) gives it back, after a failure or a cancellation too. The job's summary shows the wait, the slot and the previous holder.

It fails open: a lock that cannot be used (no `flock(1)`, no lock directory, a lock file that cannot be opened) or a wait past `wait-minutes` writes a warning, and the job runs without a slot. A broken lock never stops the CI.

How it works, what the machine needs, and how to check it on a machine: `docs/setup/host-slot.md`.
