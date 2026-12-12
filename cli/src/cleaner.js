// Deletion engine: contents-only removal inside approved paths, tolerant of locks.

import fsp from 'node:fs/promises';
import path from 'node:path';
import os from 'node:os';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { dirSize } from './scanner.js';

const execFileP = promisify(execFile);
const isWin = process.platform === 'win32';

// Empty a directory FAST using the OS-native tool:
//   Windows: mirror an empty dir over the target with robocopy /MIR (the known
//            fastest way to empty huge trees), then rmdir leftovers.
//   POSIX:   rm -rf <dir>/*  via /bin/sh.
// Falls back to fsp.rm per child if the native tool fails entirely.
async function fastEmptyDir(p, { keepFolder = true } = {}) {
  try {
    if (isWin) {
      const empty = path.join(os.tmpdir(), `cleandrive-empty-${process.pid}`);
      await fsp.mkdir(empty, { recursive: true });
      // robocopy exit codes 0-7 are success-ish; it "fails" with code >= 8 only.
      await execFileP('robocopy', [empty, p, '/MIR', '/NJH', '/NJS', '/NFL', '/NDL', '/NP', '/R:0', '/W:0'], {
        windowsHide: true,
      }).catch((e) => {
        // robocopy "fails" with exit codes 0-7 even on success — accept those.
        if (typeof e.code === 'number' && e.code < 8) return;
        if (e.stdout === undefined) throw e; // spawn failure (tool missing)
      });
      await fsp.rmdir(empty).catch(() => {});
      // rmdir the (now mostly empty) tree to catch stragglers.
      await execFileP('cmd', ['/c', 'rmdir', '/s', '/q', p], { windowsHide: true }).catch(() => {});
      if (keepFolder) await fsp.mkdir(p, { recursive: true }).catch(() => {});
      return true;
    }
    if (keepFolder) {
      await execFileP('/bin/sh', ['-c', `rm -rf "$1"/* "$1"/.[!.]* 2>/dev/null`, 'sh', p]).catch(() => {});
    } else {
      await execFileP('rm', ['-rf', p]).catch(() => {});
    }
    return true;
  } catch {
    return false;
  }
}

// Hard deny-list: never delete anything under these, no matter what.
const DENY = [
  /^[a-z]:\\windows(?!\\(temp|logs|softwaredistribution\\download))/i,
  /^[a-z]:\\program files/i,
  /\\programdata(?!\\microsoft\\windows\\deliveryoptimization)/i,
  /\/(usr|etc|var|system|bin|sbin|lib)(\/|$)/,
  /\/applications(\/|$)/,
];

function denied(p) {
  return DENY.some((re) => re.test(p));
}

// Delete contents of dirPath (or the file itself). Returns { freed, remaining }.
export async function cleanTarget(target) {
  const p = target.path;
  if (denied(p)) {
    return { freed: 0, remaining: target.size || 0, blocked: true, reason: 'protected-path' };
  }
  const before = await dirSize(p, target);
  let st;
  try {
    st = await fsp.lstat(p);
  } catch {
    return { freed: 0, remaining: 0, blocked: false };
  }
  if (st.isFile()) {
    try { await fsp.unlink(p); } catch { /* locked */ }
  } else if (target.glob) {
    // glob mode: only delete matching children, keep the JS walker semantics.
    let entries = [];
    try {
      entries = await fsp.readdir(p);
    } catch {
      entries = [];
    }
    for (const name of entries) {
      if (!target.glob.test(name)) continue;
      const child = path.join(p, name);
      try {
        await fsp.rm(child, { recursive: true, force: true, maxRetries: 1 });
      } catch { /* locked/in-use → skip */ }
    }
  } else {
    // Whole-directory contents: use the fast native emptier first.
    const ok = await fastEmptyDir(p, { keepFolder: !target.removeSelf });
    if (!ok) {
      let entries = [];
      try {
        entries = await fsp.readdir(p);
      } catch {
        entries = [];
      }
      for (const name of entries) {
        try {
          await fsp.rm(path.join(p, name), { recursive: true, force: true, maxRetries: 1 });
        } catch { /* locked/in-use → skip */ }
      }
      if (target.removeSelf) await fsp.rmdir(p).catch(() => {});
    }
  }
  const after = await dirSize(p, target);
  return { freed: Math.max(0, before - after), remaining: after, blocked: false };
}
