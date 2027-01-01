'use strict';
// host-slot, main step: wait for a free slot of the machine, then leave a
// detached holder that keeps it until post.js (or the runner's orphan
// cleanup) ends it. It fails open: whatever goes wrong with the lock, the
// job goes on without a slot, with a warning.

const fs = require('fs');
const os = require('os');
const path = require('path');
const { spawn, spawnSync } = require('child_process');
const s = require('./slot.js');

/** How long a holder keeps a slot at most, should nothing end it. */
const HOLD_SECONDS = 6 * 60 * 60;
const POLL_MS = 250;

/**
 * Opens a slot's lock file read-only, creating it (0644) when it is missing.
 * Never O_CREAT on an existing file: in a sticky directory, with
 * fs.protected_regular = 2, that is refused on another account's file.
 */
function openLock(file) {
  const { O_RDONLY, O_CREAT, O_EXCL, O_NOFOLLOW, O_NONBLOCK } = fs.constants;
  // A FIFO would wait for a writer before fstat could reject it.
  const flags = O_RDONLY | (O_NOFOLLOW || 0) | O_NONBLOCK;
  let fd;
  try {
    fd = fs.openSync(file, flags);
  } catch (e) {
    if (e.code !== 'ENOENT') throw e;
    try {
      fd = fs.openSync(file, flags | O_CREAT | O_EXCL, 0o644);
      // The umask may have taken read bits away; every account needs them.
      fs.fchmodSync(fd, 0o644);
    } catch (e2) {
      if (e2.code !== 'EEXIST') throw e2;
      fd = fs.openSync(file, flags);
    }
  }
  if (!fs.fstatSync(fd).isFile()) {
    fs.closeSync(fd);
    throw new Error('not a regular file');
  }
  return fd;
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function readSignal(file) {
  try {
    return fs.readFileSync(file, 'utf8').trim();
  } catch {
    return null;
  }
}

/** Writes this job's holder record for the slot; a failure only loses the record. */
function announce(cfg, slot, since) {
  const record = {
    repository: process.env.GITHUB_REPOSITORY || '',
    run_id: process.env.GITHUB_RUN_ID || '',
    run_attempt: process.env.GITHUB_RUN_ATTEMPT || '',
    job: process.env.GITHUB_JOB || '',
    runner: process.env.RUNNER_NAME || '',
    since: new Date(since).toISOString(),
  };
  const uid = typeof process.getuid === 'function' ? process.getuid() : 'x';
  const file = s.holderFile(cfg.lockDir, cfg.name, slot, uid);
  try {
    const { O_WRONLY, O_CREAT, O_TRUNC, O_NOFOLLOW } = fs.constants;
    const fd = fs.openSync(file, O_WRONLY | O_CREAT | O_TRUNC | (O_NOFOLLOW || 0), 0o644);
    try {
      fs.fchmodSync(fd, 0o644);
      fs.writeSync(fd, `${JSON.stringify(record)}\n`);
    } finally {
      fs.closeSync(fd);
    }
  } catch (e) {
    s.info(`host-slot: could not write the holder record ${file}: ${e.code || e.message}`);
  }
}

function busyReport(cfg) {
  const lines = [];
  for (let i = 0; i < cfg.slots; i++) {
    lines.push(`slot ${i}: ${s.describe(s.lastHolder(cfg.lockDir, cfg.name, i))}`);
  }
  return lines.join('; ');
}

function failOpen(cfg, why, waitedMs) {
  s.warning(`${why} The job goes on without a slot of "${cfg.name}".`);
  s.summary(
    `### host-slot \`${cfg.name}\`\n\nNo slot: ${why.replace(/[`|<>]/g, ' ')}` +
      (waitedMs === undefined ? '' : ` Waited ${s.minutes(waitedMs)} min.`) +
      '\n',
  );
}

function killGroup(pid) {
  for (const target of [-pid, pid]) {
    try {
      process.kill(target, 'SIGTERM');
    } catch {
      // Already gone.
    }
  }
}

async function main() {
  let cfg;
  try {
    cfg = s.inputs();
  } catch (e) {
    s.error(e.message);
    return;
  }
  if (process.env.RUNNER_ENVIRONMENT !== 'self-hosted') {
    s.info(`host-slot: runner environment "${process.env.RUNNER_ENVIRONMENT || ''}" is not self-hosted: no slot to take.`);
    return;
  }
  try {
    if (!fs.statSync(cfg.lockDir).isDirectory()) throw new Error('not a directory');
  } catch (e) {
    failOpen(cfg, `The lock directory ${cfg.lockDir} cannot be used (${e.code || e.message}).`);
    return;
  }
  const probe = spawnSync('flock', ['--version'], { stdio: 'ignore' });
  if (probe.error || probe.status !== 0) {
    failOpen(cfg, 'flock(1) is not installed on this runner (util-linux).');
    return;
  }

  const fds = [];
  const unusable = [];
  for (let i = 0; i < cfg.slots; i++) {
    const file = s.lockFile(cfg.lockDir, cfg.name, i);
    try {
      fds.push({ fd: openLock(file), slot: i });
    } catch (e) {
      unusable.push(`${file} (${e.code || e.message})`);
    }
  }
  if (unusable.length > 0) {
    s.warning(`Lock files that cannot be opened: ${unusable.join(', ')}.`);
  }
  if (fds.length === 0) {
    failOpen(cfg, 'No lock file of this name can be opened.');
    return;
  }

  const temp = process.env.RUNNER_TEMP || os.tmpdir();
  const tag = `spl-asdlc-host-slot-${cfg.name}-${process.pid}`;
  const signal = path.join(temp, `${tag}.signal`);
  const log = path.join(temp, `${tag}.log`);
  fs.rmSync(signal, { force: true });
  const logFd = fs.openSync(log, 'a', 0o600);
  const waitSeconds = Math.ceil(cfg.waitMinutes * 60);
  const pairs = fds.map((f, k) => `${3 + k}:${f.slot}`);
  const started = Date.now();
  const child = spawn(
    'bash',
    [path.join(__dirname, 'holder.sh'), signal, String(waitSeconds), String(HOLD_SECONDS), ...pairs],
    { detached: true, stdio: ['ignore', logFd, logFd, ...fds.map((f) => f.fd)] },
  );
  let exited = null;
  child.on('exit', (code, sig) => {
    exited = sig ? `signal ${sig}` : `code ${code}`;
  });
  child.on('error', (e) => {
    exited = `error ${e.message}`;
  });
  for (const f of fds) fs.closeSync(f.fd);
  fs.closeSync(logFd);
  if (!child.pid) {
    await sleep(0);
    failOpen(cfg, `The holder could not start (${exited || 'no pid'}).`);
    return;
  }
  // Saved now: a step cancelled while it waits leaves post.js the holder to end.
  s.saveState('pid', child.pid);
  s.saveState('name', cfg.name);
  s.info(`host-slot: waiting for one of ${cfg.slots} slot(s) "${cfg.name}" in ${cfg.lockDir}, at most ${cfg.waitMinutes} min.`);

  // The holder gives up on its own at its deadline; this one is a margin.
  const deadline = started + waitSeconds * 1000 + 15000;
  let lastNote = started;
  let got = null;
  while (got === null) {
    const sig = readSignal(signal);
    if (sig !== null && sig !== '') {
      got = sig;
      break;
    }
    if (exited !== null) break;
    if (Date.now() > deadline) break;
    if (Date.now() - lastNote >= 5 * 60000) {
      lastNote = Date.now();
      s.info(`host-slot: still waiting after ${s.minutes(lastNote - started)} min (${busyReport(cfg)}).`);
    }
    await sleep(POLL_MS);
  }
  const waited = Date.now() - started;

  if (got === null || !/^[0-9]+$/.test(got)) {
    killGroup(child.pid);
    let why;
    if (got !== null) {
      why = `flock(1) failed on the lock (${got}); see ${log}.`;
    } else if (exited !== null && exited !== 'code 3') {
      why = `The holder ended (${exited}) before taking a slot; see ${log}.`;
    } else {
      why = `No slot was free within ${cfg.waitMinutes} min (${busyReport(cfg)}).`;
    }
    failOpen(cfg, why, waited);
    return;
  }

  const slot = Number(got);
  const previous = s.lastHolder(cfg.lockDir, cfg.name, slot);
  const now = Date.now();
  announce(cfg, slot, now);
  s.saveState('acquired', now);
  fs.writeFileSync(path.join(temp, `spl-asdlc-host-slot-${cfg.name}.pid`), `${child.pid}\n`);
  child.unref();
  s.info(
    `host-slot: took slot ${slot} of "${cfg.name}" after ${s.minutes(waited)} min; ` +
      `previous holder: ${s.describe(previous)}. Held until the job ends (holder pid ${child.pid}).`,
  );
  s.summary(
    `### host-slot \`${cfg.name}\`\n\n` +
      '| Waited | Slot | Previous holder |\n|---|---|---|\n' +
      `| ${s.minutes(waited)} min | ${slot} of ${cfg.slots} | ${s.describe(previous)} |\n`,
  );
}

main().then(
  () => process.exit(),
  (e) => {
    // An unexpected failure is the lock's, never the job's.
    s.warning(`Unexpected failure (${e && e.stack ? e.stack : e}). The job goes on without a slot.`);
    process.exit(0);
  },
);
