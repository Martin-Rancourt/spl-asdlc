'use strict';
// host-slot, post step (post-if: always(), so a failed or cancelled job runs
// it too): end the holder, which gives the slot back. The runner's orphan
// cleanup at the end of the job is the net under it.

const fs = require('fs');
const s = require('./slot.js');

/** True unless /proc says the pid is no longer our holder (pid reuse). */
function isHolder(pid) {
  let cmdline;
  try {
    cmdline = fs.readFileSync(`/proc/${pid}/cmdline`, 'utf8');
  } catch (e) {
    // Gone (ENOENT), or no /proc on this system: kill(2) decides.
    return e.code !== 'ENOENT';
  }
  // Holding, it is a sleep named after the action; still waiting, the script.
  const argv = cmdline.split('\0');
  return argv[0] === s.HOLDER || argv.some((a) => a.endsWith('/holder.sh'));
}

function release() {
  const pid = Number(s.state('pid'));
  if (!Number.isInteger(pid) || pid <= 1) {
    s.info('host-slot: no slot held by this job.');
    return;
  }
  const name = s.state('name') || 'ci-heavy';
  if (!isHolder(pid)) {
    s.info(`host-slot: the holder of "${name}" (pid ${pid}) has already ended.`);
    return;
  }
  // The holder leads its own process group (spawned detached).
  for (const target of [-pid, pid]) {
    try {
      process.kill(target, 'SIGTERM');
    } catch (e) {
      if (e.code !== 'ESRCH') s.info(`host-slot: kill ${target}: ${e.code || e.message}`);
    }
  }
  const acquired = Number(s.state('acquired'));
  const held = Number.isFinite(acquired) && acquired > 0 ? ` after ${s.minutes(Date.now() - acquired)} min` : '';
  s.info(`host-slot: gave back the slot of "${name}"${held}.`);
}

try {
  release();
} catch (e) {
  s.warning(`Could not release the slot (${e && e.message ? e.message : e}); the runner's orphan cleanup ends the holder with the job.`);
}
