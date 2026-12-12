// Copied into a dedicated dev/migration/replay directory. Not a runtime dependency.
import { lstatSync, readFileSync, readdirSync, realpathSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { win32 as path } from 'node:path';
import { fileURLToPath } from 'node:url';

const { dirname, join, parse, relative, resolve } = path;
const sandboxName = /^rust-anything-app-run-\d+-\d+\\cwd$/;

function requireThat(condition) {
  if (!condition) throw new Error();
}

function isComponent(name) {
  return name.length > 0 && !/[<>:"/\\|?*;\x00-\x1f]|[. ]$/.test(name) &&
    !/^(?:con|prn|aux|nul|com[1-9¹²³]|lpt[1-9¹²³])$/i.test(name.split('.')[0].trimEnd());
}

function isDrivePath(value) {
  return typeof value === 'string' && /^[a-z]:\\/i.test(value) &&
    value.slice(3).split('\\').every(isComponent);
}

// Check each component before following paths to descendants. Node catches ordinary
// symlinks/junctions, not all Windows reparse/offline/recall attributes or namespace races.
function canonicalDirectory(dir) {
  requireThat(isDrivePath(dir));
  let current = parse(dir).root;
  requireThat(lstatSync(current).isDirectory());
  for (const leaf of dir.slice(current.length).split('\\')) {
    current = join(current, leaf);
    const st = lstatSync(current);
    requireThat(!st.isSymbolicLink() && st.isDirectory());
  }
  return realpathSync.native(dir);
}

function ordinaryEntry(full, directory) {
  const st = lstatSync(full);
  requireThat(!st.isSymbolicLink() && (directory ? st.isDirectory() : st.isFile() && st.nlink === 1));
  requireThat(realpathSync.native(full) === full);
  return st;
}

function expectedFixture(project, id) {
  const dir = join(project, 'migration');
  requireThat(canonicalDirectory(dir) === dir);
  const manifest = join(dir, 'cases.jsonl');
  requireThat(ordinaryEntry(manifest, false).size <= 4096);
  const cases = readFileSync(manifest, 'utf8').trim().split('\n').map((line) => JSON.parse(line));
  const inputs = cases.filter((input) => Array.isArray(input?.args) && input.args.length === 1 && input.args[0] === id);
  requireThat(inputs.length === 1 && isObject(inputs[0].files));
  const entries = Object.entries(inputs[0].files);
  requireThat(entries.length > 0);
  return new Map(entries.map(([name, body]) => {
    const parts = name.split('/');
    requireThat(parts.length > 1 && parts.shift() === 'fixture' && parts.every(isComponent) && typeof body === 'string');
    return [parts.join('/'), Buffer.from(body, 'utf8')];
  }));
}

function verifyFixture(cwd, root, expected) {
  requireThat(canonicalDirectory(cwd) === cwd);
  // The frozen Node scanner resolves robocopy by name. Some libuv versions
  // search cwd before PATH, so it must contain only the verified fixture.
  const children = readdirSync(cwd);
  requireThat(children.length === 1 && children[0] === 'fixture');
  const pending = new Map(expected);
  const directories = new Map();
  const files = [];
  function verify(dir, prefix = '') {
    ordinaryEntry(dir, true);
    if (prefix) directories.set(dir, prefix.slice(0, -1));
    for (const leaf of readdirSync(dir)) {
      const name = prefix + leaf;
      const full = join(dir, leaf);
      if ([...pending.keys()].some((key) => key.startsWith(`${name}/`))) {
        verify(full, `${name}/`);
      } else {
        requireThat(pending.has(name));
        const body = pending.get(name);
        requireThat(ordinaryEntry(full, false).size === body.length);
        files.push([full, body]);
        pending.delete(name);
      }
    }
  }
  verify(root);
  requireThat(pending.size === 0);
  // No fixture data reads until the entire exact tree passes metadata checks.
  for (const [full, body] of files) requireThat(readFileSync(full).equals(body));
  return directories;
}

function isObject(value) {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

function projectReport(stdout, fixture, directories) {
  const report = JSON.parse(stdout);
  requireThat(isObject(report) && report.root === fixture && Array.isArray(report.targets));
  const seen = new Set();
  // Narrow parity: compare only exact fixture-relative candidate paths and byte sizes.
  // This does not verify classifications, completeness, or scanner safety.
  const targets = report.targets.map((target) => {
    requireThat(isObject(target) && isDrivePath(target.path) && directories.has(target.path) &&
      !seen.has(target.path) && Number.isSafeInteger(target.size) && target.size >= 0);
    seen.add(target.path);
    return { path: directories.get(target.path), size: target.size };
  });
  return targets.sort((a, b) => a.path < b.path ? -1 : Number(a.path > b.path));
}

let diagnostic = 'outside approved invocation';
try {
  const [, mode, id, ...rest] = process.argv;
  // Upstream canonicalizes ordinary Windows path arguments to verbatim paths,
  // which Node 24 cannot use as the script entry point. Its flag pass-through
  // lets a fixed file-URL import launch this probe without that conversion.
  const bootstrap = `--eval=import('${import.meta.url}')`;
  requireThat(process.platform === 'win32' && process.execArgv.length === 1 && process.execArgv[0] === bootstrap &&
    ['node', 'rust'].includes(mode) && ['scan-basic', 'scan-empty'].includes(id) && !rest.length);
  const dir = dirname(fileURLToPath(import.meta.url));
  const project = resolve(dir, '../../..');
  requireThat(dir === join(project, 'dev', 'migration', 'replay'));

  diagnostic = 'isolated VM preflight required';
  // The trusted launcher must check the fresh offline VM, local non-synced
  // staging/ancestors, attributes, reviewed payload and native helper lookup
  // before starting Node. The marker records that check; it is not a sandbox.
  const startup = process.env;
  const nodeExe = process.execPath.startsWith('\\\\?\\') ? process.execPath.slice(4) : process.execPath;
  requireThat(startup.CLEANDRIVE_MIGRATION_PREFLIGHT === 'offline-vm-v1' &&
    !Object.keys(startup).some((key) => /^node_/i.test(key)) && isDrivePath(nodeExe));
  const { SystemRoot, WINDIR, PATH, NoDefaultCurrentDirectoryInExePath, TEMP, TMP } = startup;
  const tmp = join(project, 'dev', 'migration', 'tmp');
  requireThat(isDrivePath(SystemRoot) && WINDIR === SystemRoot && PATH === join(SystemRoot, 'System32') &&
    NoDefaultCurrentDirectoryInExePath && TEMP === tmp && TMP === tmp);
  const env = { SystemRoot, WINDIR, PATH, NoDefaultCurrentDirectoryInExePath, TEMP, TMP };

  diagnostic = 'outside the isolated recording sandbox';
  const workingDir = process.cwd();
  const sandbox = relative(tmp, workingDir);
  requireThat(sandboxName.test(sandbox) && canonicalDirectory(dir) === dir);
  const cwd = canonicalDirectory(workingDir);
  requireThat(cwd === join(tmp, sandbox));
  const fixture = join(cwd, 'fixture');

  diagnostic = 'invalid case manifest';
  const expected = expectedFixture(project, id);
  diagnostic = 'fixture pre-check failed';
  verifyFixture(cwd, fixture, expected);

  diagnostic = 'scanner failed';
  const scanner = mode === 'node' ? join(project, 'cli', 'bin', 'cleandrive.js') :
    join(project, 'target', 'release', 'cleandrive.exe');
  requireThat(canonicalDirectory(dirname(scanner)) === dirname(scanner));
  ordinaryEntry(scanner, false);
  const args = ['dev', 'scan', fixture, '--json', '--depth', '3'];
  let result, directories;
  try {
    result = spawnSync(mode === 'node' ? nodeExe : scanner, mode === 'node' ? [scanner, ...args] : args, {
      cwd, env, shell: false, stdio: ['ignore', 'pipe', 'pipe'], encoding: 'utf8',
      timeout: 10000, maxBuffer: 64 * 1024, windowsHide: true,
    });
  } finally {
    diagnostic = 'fixture changed';
    directories = verifyFixture(cwd, fixture, expected);
    diagnostic = 'scanner failed';
  }
  requireThat(!result.error && result.status === 0 && result.stderr === '');
  diagnostic = 'invalid scanner report';
  const targets = projectReport(result.stdout, fixture, directories);
  process.stdout.write(`${JSON.stringify(targets)}\n`);
} catch {
  process.stderr.write(`migration probe: ${diagnostic}\n`);
  process.exitCode = 2;
}
