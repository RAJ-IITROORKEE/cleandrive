// Filesystem scanning: directory sizes, recent large files. Tolerant of locked files.

import fs from 'node:fs';
import fsp from 'node:fs/promises';
import path from 'node:path';
import os from 'node:os';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';

const execFileP = promisify(execFile);
const isWin = process.platform === 'win32';

// --- Fast native dirSize -----------------------------------------------------
// Windows: `robocopy <dir> <null-dir> /L /S /BYTES /NJH /NFL /NDL /NP /XJ /R:0 /W:0`
// lists-only and prints "Bytes : <total>" — typically 10-50x faster than
// walking with readdir/lstat on huge trees (node_modules, build output).
// POSIX: `du -sb <dir>` (falls back to `du -sk`). JS walk is the last resort.
let nativeSizeTool = null; // null = untested, false = unavailable, true = ok

async function probeNativeSize() {
  if (nativeSizeTool !== null) return nativeSizeTool;
  try {
    if (isWin) {
      await execFileP('robocopy', ['/?'], { windowsHide: true }).catch((e) => {
        if (e.stdout === undefined) throw e; // binary missing
      });
    } else {
      await execFileP('du', ['--version']);
    }
    nativeSizeTool = true;
  } catch {
    nativeSizeTool = false;
  }
  return nativeSizeTool;
}

async function nativeDirSize(root) {
  if (isWin) {
    const nullDir = path.join(os.tmpdir(), `cleandrive-null-${process.pid}`);
    const { stdout } = await execFileP('robocopy', [
      root, nullDir, '/L', '/S', '/BYTES', '/NJH', '/NFL', '/NDL', '/NP', '/XJ', '/R:0', '/W:0',
    ], { maxBuffer: 16 * 1024 * 1024, windowsHide: true }).catch((e) => ({ stdout: e.stdout || '' }));
    const m = /Bytes\s*:\s*(\d+)/i.exec(stdout || '');
    return m ? Number(m[1]) : null;
  }
  try {
    const { stdout } = await execFileP('du', ['-sb', root], { maxBuffer: 4 * 1024 * 1024 });
    const m = /^(\d+)/.exec(stdout.trim());
    return m ? Number(m[1]) : null;
  } catch { /* du -sb unsupported (e.g. macOS) → try -sk */ }
  try {
    const { stdout } = await execFileP('du', ['-sk', root], { maxBuffer: 4 * 1024 * 1024 });
    const m = /^(\d+)/.exec(stdout.trim());
    return m ? Number(m[1]) * 1024 : null;
  } catch {
    return null;
  }
}

// Public: directory size, fastest available method. Falls back to JS walk.
export async function dirSize(root, { glob } = {}) {
  if (glob) return jsDirSize(root, { glob }); // glob mode stays on the JS walker
  if (await probeNativeSize()) {
    const n = await nativeDirSize(root).catch(() => null);
    if (n !== null) return n;
  }
  return jsDirSize(root);
}

// Iterative recursive size (avoids deep recursion, tolerates EPERM/EACCES/ENOENT).
async function jsDirSize(root, { glob } = {}) {
  let total = 0;
  let stack;
  try {
    const entries = await fsp.readdir(root, { withFileTypes: true });
    stack = entries.map((e) => path.join(root, e.name));
  } catch {
    return 0;
  }
  while (stack.length) {
    const p = stack.pop();
    let st;
    try {
      st = await fsp.lstat(p);
    } catch {
      continue;
    }
    if (st.isSymbolicLink()) continue;
    if (st.isDirectory()) {
      if (glob) continue; // glob mode: only match files at root level
      try {
        const entries = await fsp.readdir(p, { withFileTypes: true });
        for (const e of entries) stack.push(path.join(p, e.name));
      } catch { /* locked */ }
    } else if (st.isFile()) {
      if (glob && !glob.test(path.basename(p))) continue;
      total += st.size;
    }
  }
  return total;
}

// --- Dev-junk project scan ---------------------------------------------------
// Bounded BFS for regenerable dev/build folders under ANY workspace root.
// defs: [{ name?, match?, tier, desc, regen, exclude? }] — `name` is an exact
// directory-name match; `match` is a RegExp tested against the directory name
// (generalized patterns, e.g. /^\.next[-_]/ for orphaned Next build variants).
// Never descends inside a matched folder; dependency dirs are never entered.
// Returns { groups: [{ projectPath, items, size }], targets: [...] }.
export async function findDevJunk(root, defs, { maxDepth = 8, minSize = 0 } = {}) {
  const byName = new Map();
  const patterns = [];
  for (const d of defs) {
    if (d.name) {
      if (!byName.has(d.name)) byName.set(d.name, []);
      byName.get(d.name).push(d);
    } else if (d.match) {
      patterns.push(d);
    }
  }
  const found = [];

  async function walk(dir, depth) {
    if (depth > maxDepth) return;
    let entries;
    try {
      entries = await fsp.readdir(dir, { withFileTypes: true });
    } catch {
      return;
    }
    for (const e of entries) {
      if (!e.isDirectory()) continue;
      if (e.name === '.git' || e.name === '.svn' || e.name === '.hg') continue; // VCS = protected
      const p = path.join(dir, e.name);
      const matched = byName.get(e.name) || patterns.filter((d) => d.match.test(e.name));
      if (matched.length) {
        for (const def of matched) {
          if (def.exclude && def.exclude.test(p)) continue;
          found.push({
            tier: def.tier,
            id: `dev/${def.name || def.match.source}`,
            path: p,
            desc: def.desc,
            regen: def.regen,
            removeSelf: true, // dev-junk dirs fully regenerate; remove the dir itself
            size: 0, // measured later, concurrently
          });
        }
        continue; // never descend inside a match
      }
      await walk(p, depth + 1);
    }
  }

  await walk(root, 0);

  // Measure all found dirs concurrently, in small batches.
  const CONCURRENCY = 6;
  for (let i = 0; i < found.length; i += CONCURRENCY) {
    const batch = found.slice(i, i + CONCURRENCY);
    await Promise.all(batch.map(async (t) => { t.size = await dirSize(t.path); }));
  }
  const targets = found.filter((t) => t.size >= minSize).sort((a, b) => b.size - a.size);

  // Group by owning project for a compact report: the project is the matched
  // dir's parent path, made relative to the scan root.
  const groups = new Map();
  for (const t of targets) {
    const project = path.relative(root, path.dirname(t.path)) || '.';
    if (!groups.has(project)) groups.set(project, []);
    groups.get(project).push(t);
  }
  const groupList = [...groups.entries()].map(([projectPath, items]) => ({
    projectPath,
    items,
    size: items.reduce((s, t) => s + t.size, 0),
  })).sort((a, b) => b.size - a.size);

  return { groups: groupList, targets };
}

// Expand a target with expandChildren into per-child targets with sizes.
export async function expandTarget(target) {
  if (!target.expandChildren) return [{ ...target, size: await dirSize(target.path, target) }];
  let children = [];
  try {
    children = await fsp.readdir(target.path, { withFileTypes: true });
  } catch {
    return [];
  }
  const out = [];
  for (const c of children) {
    if (!c.isDirectory()) continue;
    const p = path.join(target.path, c.name);
    out.push({
      tier: target.tier,
      id: `${target.id}/${c.name}`,
      path: p,
      desc: `${target.desc.split(' (')[0]} — ${c.name}`,
      size: await dirSize(p),
    });
  }
  out.sort((a, b) => b.size - a.size);
  return target.top ? out.slice(0, target.top) : out;
}

// Find recent large files in given roots.
export async function recentLargeFiles(roots, { minBytes = 100 * 1024 * 1024, days = 45, limit = 15 } = {}) {
  const cutoff = Date.now() - days * 24 * 3600 * 1000;
  const found = [];
  const MAX_DIRS = 4000; // safety bound
  let visited = 0;

  async function walk(root, depth) {
    if (depth > 6 || visited > MAX_DIRS) return;
    let entries;
    try {
      entries = await fsp.readdir(root, { withFileTypes: true });
    } catch {
      return;
    }
    visited++;
    for (const e of entries) {
      const p = path.join(root, e.name);
      try {
        if (e.isDirectory()) {
          if (e.name === 'node_modules' || e.name === '.git') continue;
          await walk(p, depth + 1);
        } else if (e.isFile()) {
          const st = await fsp.stat(p);
          if (st.size >= minBytes && st.birthtimeMs >= cutoff) {
            found.push({ path: p, size: st.size, created: st.birthtime });
          }
        }
      } catch { /* locked/gone */ }
    }
  }

  for (const r of roots) {
    if (fs.existsSync(r)) await walk(r, 0);
  }
  found.sort((a, b) => b.size - a.size);
  return found.slice(0, limit);
}

// List immediate children of temp roots with size + mtime, stale > staleHours.
export async function tempLeftovers(roots, { staleHours = 48, limit = 20 } = {}) {
  const cutoff = Date.now() - staleHours * 3600 * 1000;
  const out = [];
  for (const root of roots) {
    let entries;
    try {
      entries = await fsp.readdir(root, { withFileTypes: true });
    } catch {
      continue;
    }
    for (const e of entries) {
      const p = path.join(root, e.name);
      let st;
      try {
        st = await fsp.stat(p);
      } catch {
        continue;
      }
      if (st.mtimeMs > cutoff) continue; // still fresh
      const size = e.isDirectory() ? await dirSize(p) : st.size;
      out.push({
        tier: 2,
        id: `temp/${e.name}`,
        path: p,
        desc: `Temp leftover (${e.isDirectory() ? 'folder' : 'file'}, last write ${st.mtime.toISOString().slice(0, 10)})`,
        size,
        mtime: st.mtime,
      });
    }
  }
  out.sort((a, b) => b.size - a.size);
  return out.slice(0, limit);
}

// Free space for the drive containing p.
export async function freeSpace(p) {
  try {
    const st = await fsp.statfs(p);
    return { free: st.bavail * st.bsize, total: st.blocks * st.bsize };
  } catch {
    return null;
  }
}
