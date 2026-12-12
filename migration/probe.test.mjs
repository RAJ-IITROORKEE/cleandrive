// Host-side synthetic tests only. Do not copy this file into the recorder stage.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import {
  copyFileSync, linkSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, symlinkSync, writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, toNamespacedPath } from 'node:path';
import test from 'node:test';
import { pathToFileURL } from 'node:url';

const probeSource = new URL('./probe.mjs', import.meta.url);
const casesSource = new URL('./cases.jsonl', import.meta.url);
const cases = readFileSync(casesSource, 'utf8').trim().split('\n').map(JSON.parse);
const windowsTest = { skip: process.platform !== 'win32' };

function stage(t, stub, id = 'scan-basic') {
  const project = mkdtempSync(join(tmpdir(), 'cleandrive-probe-'));
  t.after(() => rmSync(project, { recursive: true, force: true }));
  const temp = join(project, 'dev', 'migration', 'tmp');
  const cwd = join(temp, 'rust-anything-app-run-1-2', 'cwd');
  const probe = join(project, 'dev', 'migration', 'replay', 'probe.mjs');
  const stubPath = join(project, 'cli', 'bin', 'cleandrive.js');
  for (const dir of [cwd, dirname(probe), dirname(stubPath), join(project, 'migration')]) {
    mkdirSync(dir, { recursive: true });
  }
  copyFileSync(probeSource, probe);
  copyFileSync(casesSource, join(project, 'migration', 'cases.jsonl'));
  for (const [name, body] of Object.entries(cases.find(({ args }) => args[0] === id).files)) {
    const path = join(cwd, name);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, body);
  }
  writeFileSync(stubPath, `const root = process.argv[4];
const path = require('node:path');
const fs = require('node:fs');
const target = { path: path.join(root, 'web', '.next'), size: 6 };
const report = (...targets) => console.log(JSON.stringify({ root, targets, groups: [] }));
${stub}`);
  const SystemRoot = process.env.SystemRoot;
  const env = {
    SystemRoot, WINDIR: SystemRoot, PATH: join(SystemRoot, 'System32'),
    NoDefaultCurrentDirectoryInExePath: '1', TEMP: temp, TMP: temp,
    CLEANDRIVE_MIGRATION_PREFLIGHT: 'offline-vm-v1',
  };
  return {
    project, cwd, env,
    // Model the canonicalized executable and unchanged flags upstream passes on Windows.
    run: (args = ['node', id]) => spawnSync(toNamespacedPath(process.execPath), [
      `--eval=import('${pathToFileURL(probe).href}')`, '--', ...args,
    ], {
      cwd, env, encoding: 'utf8',
    }),
  };
}

function rejects(result, diagnostic) {
  assert.equal(result.status, 2);
  assert.equal(result.stdout, '');
  assert.equal(result.stderr, `migration probe: ${diagnostic}\n`);
}

test('duplicate target is rejected instead of recorded', windowsTest, (t) => {
  const sandbox = stage(t, 'report(target, target);');
  rejects(sandbox.run(), 'invalid scanner report');
});

test('approved cases record only projected path and size', windowsTest, async (t) => {
  await t.test('scan-basic', (t) => {
    const sandbox = stage(t, `
const assert = require('node:assert/strict');
assert.deepEqual(process.argv.slice(2), ['dev', 'scan', path.join(process.cwd(), 'fixture'), '--json', '--depth', '3']);
assert.equal(process.env.PATH, path.join(process.env.SystemRoot, 'System32'));
assert.equal(process.env.TEMP, process.env.TMP);
assert.equal(process.env.NoDefaultCurrentDirectoryInExePath, '1');
assert.equal(process.env.CLEANDRIVE_MIGRATION_PREFLIGHT, undefined);
assert.equal(process.env.SYNTHETIC_PROBE_SENTINEL, undefined);
report({ ...target, tier: 1 });`);
    sandbox.env.SYNTHETIC_PROBE_SENTINEL = 'not-for-scanner';
    const result = sandbox.run();
    assert.equal(result.status, 0, result.stderr);
    assert.equal(result.stdout, '[{"path":"web/.next","size":6}]\n');
    assert.equal(result.stderr, '');
    assert.equal(readFileSync(join(sandbox.cwd, 'fixture', 'web', '.next', 'cache.bin'), 'utf8'), 'six123');
  });
  await t.test('scan-empty', (t) => {
    const result = stage(t, 'report();', 'scan-empty').run();
    assert.equal(result.status, 0, result.stderr);
    assert.equal(result.stdout, '[]\n');
    assert.equal(result.stderr, '');
  });
});

test('non-canonical, out-of-fixture and malformed reports are rejected', windowsTest, async (t) => {
  for (const [name, stub] of Object.entries({
    relative: 'report({ ...target, path: path.relative(process.cwd(), target.path) });',
    'forward slashes': 'report({ ...target, path: target.path.split(path.sep).join("/") });',
    'wrong case': 'report({ ...target, path: path.join(root, "WEB", ".next") });',
    'dot segment': 'report({ ...target, path: root + "\\\\web\\\\.\\\\.next" });',
    'outside fixture': 'report({ ...target, path: path.join(path.dirname(root), "unrelated") });',
    'verbatim namespace': 'report({ ...target, path: path.toNamespacedPath(target.path) });',
    'file, not directory': 'report({ ...target, path: path.join(target.path, "cache.bin") });',
    'incorrect report root': 'console.log(JSON.stringify({ root: "relative", targets: [] }));',
    'invalid target shape': 'report(null);',
    'invalid size': 'report({ ...target, size: "6" });',
  })) {
    await t.test(name, (t) => rejects(stage(t, stub).run(), 'invalid scanner report'));
  }
});

test('fixture escapes are rejected even when contents match', windowsTest, async (t) => {
  await t.test('junction within fixture', (t) => {
    const sandbox = stage(t, 'report(target);');
    const cache = join(sandbox.cwd, 'fixture', 'web', '.next');
    const elsewhere = join(sandbox.project, 'other-cache');
    renameSync(cache, elsewhere);
    symlinkSync(elsewhere, cache, 'junction');
    rejects(sandbox.run(), 'fixture pre-check failed');
  });
  await t.test('junction to the working directory', (t) => {
    const sandbox = stage(t, 'report(target);');
    const elsewhere = join(sandbox.project, 'other-cwd');
    renameSync(sandbox.cwd, elsewhere);
    symlinkSync(elsewhere, sandbox.cwd, 'junction');
    rejects(sandbox.run(), 'outside the isolated recording sandbox');
  });
  await t.test('hardlinked file', (t) => {
    const sandbox = stage(t, 'report(target);');
    const file = join(sandbox.cwd, 'fixture', 'web', '.next', 'cache.bin');
    const elsewhere = join(sandbox.project, 'other-cache.bin');
    renameSync(file, elsewhere);
    linkSync(elsewhere, file);
    rejects(sandbox.run(), 'fixture pre-check failed');
  });
});

test('probe fails closed on a changed fixture or a shadow helper in cwd', windowsTest, async (t) => {
  await t.test('same-length fixture mutation', (t) => {
    const sandbox = stage(t, `fs.writeFileSync(path.join(target.path, 'cache.bin'), 'other!'); report(target);`);
    rejects(sandbox.run(), 'fixture changed');
  });
  await t.test('shadow helper', (t) => {
    const sandbox = stage(t, 'report(target);');
    writeFileSync(join(sandbox.cwd, 'robocopy.com'), 'synthetic file, never executed');
    rejects(sandbox.run(), 'fixture pre-check failed');
  });
});

test('probe does not leak candidate streams or filesystem diagnostics', windowsTest, async (t) => {
  await t.test('scanner stderr', (t) => {
    const sandbox = stage(t, 'console.error("synthetic private stderr"); report(target);');
    rejects(sandbox.run(), 'scanner failed');
  });
  await t.test('invalid stdout', (t) => {
    const sandbox = stage(t, 'console.log("synthetic private stdout");');
    rejects(sandbox.run(), 'invalid scanner report');
  });
  await t.test('missing manifest', (t) => {
    const sandbox = stage(t, 'report(target);');
    rmSync(join(sandbox.project, 'migration', 'cases.jsonl'));
    rejects(sandbox.run(), 'invalid case manifest');
  });
});

test('probe denies unapproved invocation and missing or poisoned preflight', windowsTest, (t) => {
  const sandbox = stage(t, 'report(target);');
  rejects(sandbox.run(['node', 'scan-basic', '--extra']), 'outside approved invocation');
  sandbox.env.NODE_PATH = sandbox.project;
  rejects(sandbox.run(), 'isolated VM preflight required');
  delete sandbox.env.NODE_PATH;
  sandbox.env.PATH += `;${sandbox.project}`;
  rejects(sandbox.run(), 'isolated VM preflight required');
  sandbox.env.PATH = join(sandbox.env.SystemRoot, 'System32');
  delete sandbox.env.CLEANDRIVE_MIGRATION_PREFLIGHT;
  rejects(sandbox.run(), 'isolated VM preflight required');
});
