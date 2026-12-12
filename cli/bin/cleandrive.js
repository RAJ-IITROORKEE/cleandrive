#!/usr/bin/env node
// CleanDrive CLI — safe disk diagnosis & cleanup for Windows, macOS, Linux.
// Zero runtime dependencies. Node >= 18.

import os from 'node:os';
import path from 'node:path';
import fs from 'node:fs';
import readline from 'node:readline';
import { getTargets, tempRoots, scanDirs, DEV_JUNK } from '../src/targets.js';
import { expandTarget, recentLargeFiles, tempLeftovers, freeSpace, dirSize, findDevJunk } from '../src/scanner.js';
import { buildReport, renderText, renderJSON, fmtBytes } from '../src/report.js';
import { cleanTarget } from '../src/cleaner.js';

const VERSION = '1.1.0';

function parseArgs(argv) {
  const args = { _: [], tier: null, json: false, yes: false, help: false, version: false, days: 45, minMB: 100, depth: 8 };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--json') args.json = true;
    else if (a === '--yes' || a === '-y') args.yes = true;
    else if (a === '--help' || a === '-h') args.help = true;
    else if (a === '--version' || a === '-v') args.version = true;
    else if (a === '--tier') args.tier = argv[++i];
    else if (a === '--days') args.days = parseInt(argv[++i], 10) || 45;
    else if (a === '--min-mb') args.minMB = parseInt(argv[++i], 10) || 100;
    else if (a === '--depth') args.depth = parseInt(argv[++i], 10) || 8;
    else args._.push(a);
  }
  return args;
}

const HELP = `CleanDrive v${VERSION} — diagnose a full disk, clean only what you approve.

USAGE
  cleandrive scan [--json] [--days N] [--min-mb N]
  cleandrive clean --tier 1[,2] [--yes]
  cleandrive clean --path <dir> [--yes]
  cleandrive dev scan <folder> [--json] [--depth N]
  cleandrive dev clean <folder> --tier 1[,2] [--yes]

COMMANDS
  scan      Diagnose OS caches/temp. Ranks junk into tiers. Deletes nothing.
  clean     Deletes ONLY the tiers/paths you name. Prompts unless --yes.
  dev scan  Scan a PROJECTS folder for dev junk: node_modules, .next, dist,
            build, out, .turbo, coverage, artifacts... Fast (native tools).
  dev clean Delete approved dev-junk tiers under the folder. Prompts unless --yes.

TIERS (dev)
  1  Pure build/dependency junk (node_modules, .next, dist, build, caches) — safe
  2  Stale session/validation leftovers (.vercel, .next-local, artifacts) — review
  3  Recent large downloads — never auto-cleaned; use clean --path per item

OPTIONS
  --tier 1,2   Which tiers to clean (required for clean)
  --path DIR   Clean one specific approved directory's contents
  --yes        Skip confirmation prompt
  --json       Machine-readable report
  --days N     Recent-file window for scan (default 45)
  --min-mb N   Min file size for recent scan (default 100)
  --depth N    Dev-scan folder depth (default 8)
`;

async function collectScan(args) {
  const platform = process.platform;
  const targets = getTargets(platform);
  const measured = [];
  for (const t of targets) {
    const expanded = await expandTarget(t);
    measured.push(...expanded);
  }
  const tempItems = await tempLeftovers(tempRoots(platform), { staleHours: 48, limit: 20 });
  const recent = await recentLargeFiles(scanDirs(platform), {
    minBytes: args.minMB * 1024 * 1024, days: args.days, limit: 15,
  });
  const disk = await freeSpace(platform === 'win32' ? 'C:\\' : os.homedir());
  return buildReport({ platform, disk, targets: measured, tempItems, recentFiles: recent });
}

async function cmdScan(args) {
  const report = await collectScan(args);
  process.stdout.write(args.json ? renderJSON(report) + '\n' : renderText(report) + '\n');
}

async function confirm(question) {
  const rl = readline.createInterface({ input: process.stdin, output: process.stdout });
  return new Promise((resolve) => {
    rl.question(question, (ans) => {
      rl.close();
      resolve(/^y(es)?$/i.test(ans.trim()));
    });
  });
}

async function cmdClean(args) {
  const platform = process.platform;
  const tiers = (args.tier || '').split(',').map((s) => parseInt(s.trim(), 10)).filter((n) => n === 1 || n === 2);
  const customPaths = [];
  for (let i = 0; i < args._.length; i++) { /* positional paths after --path handled below */ }
  const pathIdx = process.argv.indexOf('--path');
  if (pathIdx !== -1 && process.argv[pathIdx + 1]) customPaths.push(process.argv[pathIdx + 1]);

  if (!tiers.length && !customPaths.length) {
    console.error('❌ clean requires --tier 1[,2] or --path <dir>. Refusing to guess.');
    process.exit(2);
  }

  // Build the exact approved target list.
  let approved = [];
  if (tiers.length) {
    const targets = getTargets(platform);
    for (const t of targets) {
      if (!tiers.includes(t.tier)) continue;
      approved.push(...(await expandTarget(t)));
    }
    if (tiers.includes(2)) {
      approved.push(...await tempLeftovers(tempRoots(platform), { staleHours: 48, limit: 50 }));
    }
    approved = approved.filter((t) => t.size > 0);
  }
  for (const p of customPaths) {
    approved.push({ tier: 3, id: `custom/${p}`, path: p, desc: 'user-specified path', size: await dirSize(p) });
  }

  if (!approved.length) {
    console.log('Nothing to clean — approved targets are already empty.');
    return;
  }

  const total = approved.reduce((s, t) => s + t.size, 0);
  console.log(`About to clean ${approved.length} item(s), up to ${fmtBytes(total)}:`);
  for (const t of approved.slice(0, 30)) console.log(`  ${fmtBytes(t.size).padStart(10)}  ${t.path}`);
  if (approved.length > 30) console.log(`  …and ${approved.length - 30} more`);

  if (!args.yes) {
    const ok = await confirm('\nProceed? [y/N] ');
    if (!ok) { console.log('Aborted. Nothing was deleted.'); return; }
  }

  const freeBefore = await freeSpace(platform === 'win32' ? 'C:\\' : os.homedir());
  let freed = 0;
  const blocked = [];
  for (const t of approved) {
    const r = await cleanTarget(t);
    freed += r.freed;
    if (r.blocked || (r.remaining > 0 && t.elevated)) {
      blocked.push({ path: t.path, remaining: r.remaining, reason: r.reason || 'needs-elevation' });
    }
  }
  const freeAfter = await freeSpace(platform === 'win32' ? 'C:\\' : os.homedir());

  console.log('\n## ✅ CLEANUP COMPLETE');
  console.log(`Freed (measured): ${fmtBytes(freed)}`);
  if (freeBefore && freeAfter) {
    console.log(`Disk free: ${fmtBytes(freeBefore.free)} → ${fmtBytes(freeAfter.free)} (+${fmtBytes(freeAfter.free - freeBefore.free)})`);
  }
  if (blocked.length) {
    console.log('\n⚠️ Blocked (need admin/root or protected):');
    for (const b of blocked) console.log(`  ${fmtBytes(b.remaining).padStart(10)}  ${b.path} — ${b.reason}`);
    if (platform === 'win32') console.log('Tip: run `cleanmgr` as administrator for Windows system paths.');
  }
}

// --- dev command: project-folder junk scan/clean ------------------------------

function renderDevText(root, groups, targets, disk) {
  const L = [];
  L.push('# 🔍 CleanDrive DEV DIAGNOSTIC — READ ONLY, NOTHING DELETED');
  L.push('');
  if (disk) {
    L.push(`Drive free: **${fmtBytes(disk.free)}** / ${fmtBytes(disk.total)}`);
    if (disk.free < 5 * (1 << 30)) L.push('⚠️  **CRITICAL** — less than 5 GB free.');
    L.push('');
  }
  const byTier = { 1: [], 2: [] };
  for (const t of targets) byTier[t.tier === 2 ? 2 : 1].push(t);
  const sub = (k) => byTier[k].reduce((s, t) => s + t.size, 0);

  L.push(`## 🔴 TIER 1 — BUILD/DEPENDENCY JUNK (safe, regenerates) — subtotal ${fmtBytes(sub(1))}`);
  L.push('| # | Size | Location | What it is | Regen with |');
  L.push('|---|------|----------|------------|-----------|');
  byTier[1].forEach((t, i) => L.push(`| ${i + 1} | ${fmtBytes(t.size)} | \`${t.path}\` | ${t.desc} | \`${t.regen}\` |`));
  if (!byTier[1].length) L.push('| - | 0 | _(nothing found)_ | | |');
  L.push('');
  L.push(`## 🟠 TIER 2 — STALE SESSION/LEFTOVERS (review) — subtotal ${fmtBytes(sub(2))}`);
  L.push('| # | Size | Location | What it is |');
  L.push('|---|------|----------|------------|');
  byTier[2].forEach((t, i) => L.push(`| ${i + 1} | ${fmtBytes(t.size)} | \`${t.path}\` | ${t.desc} |`));
  if (!byTier[2].length) L.push('| - | 0 | _(nothing found)_ | |');
  L.push('');
  L.push('## 📁 BY PROJECT (top 15)');
  L.push('| Size | Project | Items |');
  L.push('|------|---------|-------|');
  groups.slice(0, 15).forEach((g) => L.push(`| ${fmtBytes(g.size)} | \`${g.projectPath}\` | ${g.items.map((i) => path.basename(i.path)).join(', ')} |`));
  L.push('');
  L.push(`## 💾 FREE-UP SUMMARY  →  Tier 1: **${fmtBytes(sub(1))}** · Tier 2: **${fmtBytes(sub(2))}** · Total safe: **${fmtBytes(sub(1) + sub(2))}**`);
  L.push(`👉 Clean with: \`cleandrive dev clean "${root}" --tier 1\` (or \`--tier 1,2\`).`);
  return L.join('\n');
}

async function cmdDev(args) {
  const sub = args._[1]; // scan | clean
  const root = args._[2];
  if (!sub || !root || !/^(scan|clean)$/.test(sub)) {
    console.error('❌ Usage: cleandrive dev scan|clean <folder> [--tier 1,2] [--yes] [--json] [--depth N]');
    process.exit(2);
  }
  const absRoot = path.resolve(root);
  if (!fs.existsSync(absRoot)) {
    console.error(`❌ Folder not found: ${absRoot}`);
    process.exit(2);
  }

  const { groups, targets } = await findDevJunk(absRoot, DEV_JUNK, { maxDepth: args.depth });

  if (sub === 'scan') {
    if (args.json) {
      process.stdout.write(JSON.stringify({ root: absRoot, targets, groups }, null, 2) + '\n');
    } else {
      const driveRoot = path.parse(absRoot).root;
      const disk = await freeSpace(driveRoot);
      process.stdout.write(renderDevText(absRoot, groups, targets, disk) + '\n');
    }
    return;
  }

  // clean
  const tiers = (args.tier || '').split(',').map((s) => parseInt(s.trim(), 10)).filter((n) => n === 1 || n === 2);
  if (!tiers.length) {
    console.error('❌ dev clean requires --tier 1[,2]. Refusing to guess.');
    process.exit(2);
  }
  const approved = targets.filter((t) => tiers.includes(t.tier));
  if (!approved.length) {
    console.log('Nothing to clean — approved tiers are empty.');
    return;
  }
  const total = approved.reduce((s, t) => s + t.size, 0);
  console.log(`About to clean ${approved.length} item(s), up to ${fmtBytes(total)}:`);
  for (const t of approved.slice(0, 30)) console.log(`  ${fmtBytes(t.size).padStart(10)}  ${t.path}`);
  if (approved.length > 30) console.log(`  …and ${approved.length - 30} more`);
  if (!args.yes) {
    const ok = await confirm('\nProceed? [y/N] ');
    if (!ok) { console.log('Aborted. Nothing was deleted.'); return; }
  }

  const driveRoot = path.parse(absRoot).root;
  const freeBefore = await freeSpace(driveRoot);
  let freed = 0;
  let failed = 0;
  const CONCURRENCY = 4;
  for (let i = 0; i < approved.length; i += CONCURRENCY) {
    const batch = approved.slice(i, i + CONCURRENCY);
    const results = await Promise.all(batch.map((t) => cleanTarget(t)));
    for (const r of results) { freed += r.freed; if (r.blocked) failed++; }
    process.stdout.write(`\r  …cleaned ${Math.min(i + CONCURRENCY, approved.length)}/${approved.length}`);
  }
  console.log('');
  const freeAfter = await freeSpace(driveRoot);

  console.log('\n## ✅ CLEANUP COMPLETE');
  console.log(`Freed (measured): ${fmtBytes(freed)}`);
  if (freeBefore && freeAfter) {
    console.log(`Disk free: ${fmtBytes(freeBefore.free)} → ${fmtBytes(freeAfter.free)} (+${fmtBytes(freeAfter.free - freeBefore.free)})`);
  }
  if (failed) console.log(`⚠️ ${failed} item(s) were blocked/locked — skipped.`);
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  if (args.version) { console.log(VERSION); return; }
  if (args.help || !args._.length) { console.log(HELP); return; }
  const cmd = args._[0];
  if (cmd === 'scan') return cmdScan(args);
  if (cmd === 'clean') return cmdClean(args);
  if (cmd === 'dev') return cmdDev(args);
  console.error(`Unknown command: ${cmd}\n`);
  console.log(HELP);
  process.exit(2);
}

main().catch((err) => {
  console.error(`cleandrive: ${err.message}`);
  process.exit(1);
});
