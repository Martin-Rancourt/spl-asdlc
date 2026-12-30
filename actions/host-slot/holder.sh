#!/usr/bin/env bash
# The holder of a host slot, started detached by main.js, which gives it one
# read-only descriptor per lock file, from 3 on.
#
#   holder.sh <signal-file> <wait-seconds> <hold-seconds> <fd>:<slot>...
#
# It tries each lock in turn without blocking until one is free or
# <wait-seconds> have passed (exit 3). Holding one, it closes the others,
# writes the slot's index to <signal-file>, and becomes a `sleep` named
# spl-asdlc-host-slot that keeps the lock until post.js kills it, the
# runner's orphan cleanup does, or <hold-seconds> pass. An error of flock(1)
# writes `error <code>` to <signal-file> instead (exit 4).
set -u
signal=$1
wait_seconds=$2
hold_seconds=$3
shift 3
end=$((SECONDS + wait_seconds))
while :; do
  for pair in "$@"; do
    fd=${pair%%:*}
    slot=${pair#*:}
    rc=0
    flock -n -E 75 -x "$fd" || rc=$?
    if [ "$rc" -eq 75 ]; then
      continue
    fi
    if [ "$rc" -ne 0 ]; then
      printf 'error %s\n' "$rc" > "$signal.part" && mv -f "$signal.part" "$signal"
      exit 4
    fi
    for other in "$@"; do
      o=${other%%:*}
      if [ "$o" != "$fd" ]; then
        eval "exec $o<&-"
      fi
    done
    printf '%s\n' "$slot" > "$signal.part" && mv -f "$signal.part" "$signal"
    exec -a spl-asdlc-host-slot sleep "$hold_seconds"
  done
  if [ "$SECONDS" -ge "$end" ]; then
    exit 3
  fi
  sleep 1
done
