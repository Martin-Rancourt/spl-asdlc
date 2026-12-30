'use strict';
// What main.js and post.js share: the runner's files and commands, the
// inputs, and the names of the lock and holder files. No dependency.

const fs = require('fs');
const path = require('path');

/** The process name of a holder that holds a slot (holder.sh). */
const HOLDER = 'spl-asdlc-host-slot';

function input(name, fallback) {
  const v = process.env[`INPUT_${name.toUpperCase()}`];
  return v === undefined || v.trim() === '' ? fallback : v.trim();
}

/** The inputs, checked: an invalid one is the caller's error. */
function inputs() {
  const name = input('name', 'ci-heavy');
  if (!/^[A-Za-z0-9._-]{1,64}$/.test(name) || name.startsWith('.')) {
    throw new Error(`name "${name}" must be 1 to 64 letters, digits, ".", "_" or "-", not starting with "."`);
  }
  const slotsText = input('slots', '1');
  const slots = Number(slotsText);
  if (!Number.isInteger(slots) || slots < 1 || slots > 64) {
    throw new Error(`slots "${slotsText}" must be a whole number from 1 to 64`);
  }
  const waitText = input('wait-minutes', '90');
  const waitMinutes = Number(waitText);
  if (!Number.isFinite(waitMinutes) || waitMinutes < 0) {
    throw new Error(`wait-minutes "${waitText}" must be a number of minutes, 0 or more`);
  }
  const lockDir = input('lock-dir', '/dev/shm');
  if (!path.isAbsolute(lockDir)) {
    throw new Error(`lock-dir "${lockDir}" must be an absolute path`);
  }
  return { name, slots, waitMinutes, lockDir };
}

function lockFile(dir, name, slot) {
  return path.join(dir, `spl-asdlc-${name}.${slot}.lock`);
}

/** The holder file of one account for one slot: each account writes its own. */
function holderFile(dir, name, slot, uid) {
  return path.join(dir, `spl-asdlc-${name}.${slot}.holder.${uid}`);
}

/** The last job that announced itself as the holder of a slot, or null. */
function lastHolder(dir, name, slot) {
  const prefix = `spl-asdlc-${name}.${slot}.holder.`;
  let best = null;
  let entries;
  try {
    entries = fs.readdirSync(dir);
  } catch {
    return null;
  }
  for (const e of entries) {
    if (!e.startsWith(prefix)) continue;
    const p = path.join(dir, e);
    try {
      const st = fs.lstatSync(p);
      if (!st.isFile() || st.size > 4096) continue;
      if (best === null || st.mtimeMs > best.mtimeMs) best = { p, mtimeMs: st.mtimeMs };
    } catch {
      // Removed meanwhile.
    }
  }
  if (best === null) return null;
  try {
    return JSON.parse(fs.readFileSync(best.p, 'utf8'));
  } catch {
    return null;
  }
}

/** A one-line description of a holder record, for logs and the summary. */
function describe(h) {
  if (!h || typeof h !== 'object') return 'unknown';
  const str = (v) => (typeof v === 'string' || typeof v === 'number' ? String(v) : '?');
  const run = h.run_id ? ` run ${str(h.run_id)}` + (h.run_attempt ? `.${str(h.run_attempt)}` : '') : '';
  const job = h.job ? ` job ${str(h.job)}` : '';
  const since = h.since ? `, since ${str(h.since)}` : '';
  return `${str(h.repository)}${run}${job}${since}`.replace(/[\r\n`|<>]/g, ' ');
}

function appendTo(envName, text) {
  const file = process.env[envName];
  if (file) fs.appendFileSync(file, text);
}

/** Saves a value for post.js (the runner gives it as STATE_<key>). */
function saveState(key, value) {
  appendTo('GITHUB_STATE', `${key}=${value}\n`);
}

function state(key) {
  return process.env[`STATE_${key}`] || '';
}

function summary(markdown) {
  appendTo('GITHUB_STEP_SUMMARY', `${markdown}\n`);
}

function escape(text) {
  return String(text).replace(/%/g, '%25').replace(/\r/g, '%0D').replace(/\n/g, '%0A');
}

function info(text) {
  process.stdout.write(`${text}\n`);
}

function warning(text) {
  process.stdout.write(`::warning title=host-slot::${escape(text)}\n`);
}

function error(text) {
  process.stdout.write(`::error title=host-slot::${escape(text)}\n`);
  process.exitCode = 1;
}

function minutes(ms) {
  return (ms / 60000).toFixed(1);
}

module.exports = {
  HOLDER,
  inputs,
  lockFile,
  holderFile,
  lastHolder,
  describe,
  saveState,
  state,
  summary,
  info,
  warning,
  error,
  minutes,
};
