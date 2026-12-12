// Per-OS cleanup target definitions. Pure data, no dependencies.
// Tiers: 1 = pure cache (regenerates), 2 = temp/session leftovers, 3 = downloads review.
// Tier 0 (protected) paths are listed for transparency and are never scanned for cleaning.

import os from 'node:os';
import path from 'node:path';

const home = os.homedir();
const isWin = process.platform === 'win32';

// Allow CLEANDRIVE_HOME override for testing.
const H = process.env.CLEANDRIVE_HOME || home;

function win(p) { return p; } // readability helper

export function getTargets(platform = process.platform) {
  if (platform === 'win32') return windowsTargets();
  if (platform === 'darwin') return macTargets();
  return linuxTargets();
}

function windowsTargets() {
  const local = process.env.LOCALAPPDATA || path.join(H, 'AppData', 'Local');
  const roaming = process.env.APPDATA || path.join(H, 'AppData', 'Roaming');
  const windir = process.env.WINDIR || 'C:\\Windows';
  return [
    // Tier 1 — pure caches
    { tier: 1, id: 'npm-cacache', path: path.join(local, 'npm-cache', '_cacache'), desc: 'npm package cache' },
    { tier: 1, id: 'npm-npx', path: path.join(local, 'npm-cache', '_npx'), desc: 'npx temp installs' },
    { tier: 1, id: 'pip-cache', path: path.join(local, 'pip', 'cache'), desc: 'pip download cache' },
    { tier: 1, id: 'yarn-cache', path: path.join(local, 'Yarn', 'Cache'), desc: 'Yarn cache' },
    { tier: 1, id: 'chrome-cache', path: path.join(local, 'Google', 'Chrome', 'User Data', 'Default', 'Cache'), desc: 'Chrome cache' },
    { tier: 1, id: 'chrome-codecache', path: path.join(local, 'Google', 'Chrome', 'User Data', 'Default', 'Code Cache'), desc: 'Chrome code cache' },
    { tier: 1, id: 'edge-cache', path: path.join(local, 'Microsoft', 'Edge', 'User Data', 'Default', 'Cache'), desc: 'Edge cache' },
    { tier: 1, id: 'edge-codecache', path: path.join(local, 'Microsoft', 'Edge', 'User Data', 'Default', 'Code Cache'), desc: 'Edge code cache' },
    { tier: 1, id: 'vscode-cache', path: path.join(roaming, 'Code', 'Cache'), desc: 'VS Code cache' },
    { tier: 1, id: 'vscode-cacheddata', path: path.join(roaming, 'Code', 'CachedData'), desc: 'VS Code cached data' },
    { tier: 1, id: 'vscode-logs', path: path.join(roaming, 'Code', 'logs'), desc: 'VS Code logs' },
    { tier: 1, id: 'crashdumps', path: path.join(local, 'CrashDumps'), desc: 'Crash dumps' },
    { tier: 1, id: 'explorer-thumbcache', path: path.join(local, 'Microsoft', 'Windows', 'Explorer'), desc: 'Explorer thumbnail cache', glob: /^(thumbcache|iconcache).*/i },
    { tier: 1, id: 'discord-cache', path: path.join(roaming, 'discord', 'Cache'), desc: 'Discord cache' },
    { tier: 1, id: 'win-temp', path: path.join(windir, 'Temp'), desc: 'Windows temp (needs admin)', elevated: true },
    { tier: 1, id: 'wu-download', path: path.join(windir, 'SoftwareDistribution', 'Download'), desc: 'Windows Update leftovers (needs admin)', elevated: true },
    { tier: 1, id: 'win-logs', path: path.join(windir, 'Logs'), desc: 'Windows logs (needs admin)', elevated: true },
    { tier: 1, id: 'delivery-opt', path: win('C:\\ProgramData\\Microsoft\\Windows\\DeliveryOptimization\\Cache'), desc: 'Update delivery cache (needs admin)', elevated: true },
    // .cache tool caches (opencode, codex, uv, hyperframes, huggingface...)
    ...toolCaches(path.join(H, '.cache')),
    // Tier 2 — temp leftovers handled dynamically by scanner (tempRoot)
    // Tier 3 — downloads handled dynamically (downloadsDir)
  ];
}

function macTargets() {
  const caches = path.join(H, 'Library', 'Caches');
  return [
    { tier: 1, id: 'user-caches', path: caches, desc: 'User app caches (subfolders)', expandChildren: true, top: 15 },
    { tier: 1, id: 'npm-cacache', path: path.join(H, '.npm', '_cacache'), desc: 'npm package cache' },
    { tier: 1, id: 'npm-npx', path: path.join(H, '.npm', '_npx'), desc: 'npx temp installs' },
    { tier: 1, id: 'pip-cache', path: path.join(caches, 'pip'), desc: 'pip cache' },
    { tier: 1, id: 'chrome-cache', path: path.join(caches, 'Google', 'Chrome'), desc: 'Chrome cache' },
    { tier: 1, id: 'edge-cache', path: path.join(caches, 'Microsoft Edge'), desc: 'Edge cache' },
    { tier: 1, id: 'vscode-cache', path: path.join(H, 'Library', 'Application Support', 'Code', 'Cache'), desc: 'VS Code cache' },
    { tier: 1, id: 'vscode-cacheddata', path: path.join(H, 'Library', 'Application Support', 'Code', 'CachedData'), desc: 'VS Code cached data' },
    { tier: 1, id: 'user-logs', path: path.join(H, 'Library', 'Logs'), desc: 'User logs & crash reports', expandChildren: true, top: 10 },
    { tier: 1, id: 'xcode-deriveddata', path: path.join(H, 'Library', 'Developer', 'Xcode', 'DerivedData'), desc: 'Xcode build products' },
    { tier: 1, id: 'brew-cache', path: path.join(caches, 'Homebrew'), desc: 'Homebrew downloads' },
    ...toolCaches(path.join(H, '.cache')),
  ];
}

function linuxTargets() {
  const cache = path.join(H, '.cache');
  return [
    { tier: 1, id: 'user-cache', path: cache, desc: 'User cache (subfolders)', expandChildren: true, top: 15 },
    { tier: 1, id: 'npm-cacache', path: path.join(H, '.npm', '_cacache'), desc: 'npm package cache' },
    { tier: 1, id: 'npm-npx', path: path.join(H, '.npm', '_npx'), desc: 'npx temp installs' },
    { tier: 1, id: 'pip-cache', path: path.join(cache, 'pip'), desc: 'pip cache' },
    { tier: 1, id: 'uv-cache', path: path.join(cache, 'uv'), desc: 'uv cache' },
    { tier: 1, id: 'chrome-cache', path: path.join(cache, 'google-chrome'), desc: 'Chrome cache' },
    { tier: 1, id: 'chromium-cache', path: path.join(cache, 'chromium'), desc: 'Chromium cache' },
    { tier: 1, id: 'firefox-cache', path: path.join(cache, 'mozilla'), desc: 'Firefox cache' },
    { tier: 1, id: 'thumbnails', path: path.join(cache, 'thumbnails'), desc: 'Desktop thumbnails' },
    { tier: 1, id: 'vscode-cache', path: path.join(H, '.config', 'Code', 'Cache'), desc: 'VS Code cache' },
    { tier: 1, id: 'trash', path: path.join(H, '.local', 'share', 'Trash'), desc: 'User trash' },
  ];
}

// Known AI/tool cache names under a .cache-style dir — returned as individual tier-1 targets.
function toolCaches(cacheDir) {
  const known = ['opencode', 'codex', 'codex-runtimes', 'hyperframes', 'uv', 'huggingface', 'torch', 'playwright', 'puppeteer'];
  return known.map((name) => ({
    tier: 1,
    id: `toolcache-${name}`,
    path: path.join(cacheDir, name),
    desc: `${name} tool cache`,
  }));
}

export function tempRoots(platform = process.platform) {
  if (platform === 'win32') {
    const local = process.env.LOCALAPPDATA || path.join(H, 'AppData', 'Local');
    return [path.join(local, 'Temp')];
  }
  const roots = [os.tmpdir()];
  if (platform === 'linux') roots.push('/tmp');
  return [...new Set(roots)];
}

export function scanDirs(platform = process.platform) {
  // User-writable dirs for "recent large files" scan.
  if (platform === 'win32') {
    return ['Downloads', 'Desktop', 'Documents', 'Videos'].map((d) => path.join(H, d))
      .concat(tempRoots(platform));
  }
  if (platform === 'darwin') {
    return ['Downloads', 'Desktop', 'Movies'].map((d) => path.join(H, d)).concat([os.tmpdir()]);
  }
  return ['Downloads', 'Desktop'].map((d) => path.join(H, d)).concat(['/tmp', path.join(H, '.cache')]);
}

// --- Dev-folder junk (workspace scans) ---------------------------------------
// Regenerable dependency/build/cache artifacts found inside ANY workspace —
// cross-ecosystem (Node, Python, Rust, JVM, .NET, Go, Ruby, PHP, mobile).
//   tier 1 = always regenerates on demand (install/build/test command)
//   tier 2 = leftover that is probably safe but deserves a quick review
// Matching: `name` = exact dir name; `match` = RegExp on dir name.
// Safety: .git/.svn/.hg are never matched or entered (see scanner).
export const DEV_JUNK = [
  // ── Tier 1: dependencies (reinstall on demand) ─────────────────────────────
  { name: 'node_modules', tier: 1, desc: 'Node.js dependencies', regen: 'npm/pnpm/yarn install' },
  { name: 'bower_components', tier: 1, desc: 'Bower dependencies', regen: 'bower install' },
  { name: 'vendor', tier: 1, desc: 'Vendored dependencies (Go/PHP/Ruby)', regen: 'go mod / composer / bundle install' },
  { name: 'Pods', tier: 1, desc: 'CocoaPods dependencies', regen: 'pod install' },
  { name: '.venv', tier: 1, desc: 'Python virtualenv', regen: 'python -m venv .venv && pip install -r requirements.txt' },
  { name: 'venv', tier: 1, desc: 'Python virtualenv', regen: 'python -m venv venv' },
  // ── Tier 1: build output (rebuild on demand) ───────────────────────────────
  { name: 'dist', tier: 1, desc: 'Compiler/bundler output', regen: 'build command' },
  { name: 'build', tier: 1, desc: 'Build output', regen: 'build command' },
  { name: 'out', tier: 1, desc: 'Build/export output', regen: 'build command' },
  { name: 'output', tier: 1, desc: 'Build output', regen: 'build command' },
  { name: '.next', tier: 1, desc: 'Next.js build output', regen: 'next build' },
  { name: '.nuxt', tier: 1, desc: 'Nuxt build output', regen: 'nuxt build' },
  { name: '.svelte-kit', tier: 1, desc: 'SvelteKit output', regen: 'vite build' },
  { name: '.output', tier: 1, desc: 'Nuxt/Nitro output', regen: 'build command' },
  { name: '.angular', tier: 1, desc: 'Angular build cache', regen: 'ng build' },
  { name: 'target', tier: 1, desc: 'Rust/JVM build output', regen: 'cargo build / mvn package' },
  { name: 'obj', tier: 1, desc: '.NET intermediate output', regen: 'dotnet build' },
  { name: 'DerivedData', tier: 1, desc: 'Xcode build products', regen: 'xcodebuild' },
  // ── Tier 1: caches & generated reports ─────────────────────────────────────
  { name: '.turbo', tier: 1, desc: 'Turborepo cache', regen: 'auto on next run' },
  { name: '.parcel-cache', tier: 1, desc: 'Parcel cache', regen: 'auto on next run' },
  { name: '.vite', tier: 1, desc: 'Vite cache', regen: 'auto on next run' },
  { name: '.eslintcache', tier: 1, desc: 'ESLint cache dir', regen: 'auto on next run' },
  { name: 'coverage', tier: 1, desc: 'Test coverage reports', regen: 'test with coverage' },
  { name: '.nyc_output', tier: 1, desc: 'nyc coverage data', regen: 'test with coverage' },
  { name: '__pycache__', tier: 1, desc: 'Python bytecode cache', regen: 'auto on next run' },
  { name: '.pytest_cache', tier: 1, desc: 'pytest cache', regen: 'auto on next run' },
  { name: '.mypy_cache', tier: 1, desc: 'mypy cache', regen: 'auto on next run' },
  { name: '.ruff_cache', tier: 1, desc: 'Ruff cache', regen: 'auto on next run' },
  { name: '.gradle', tier: 1, desc: 'Gradle build cache', regen: 'auto on next build' },
  // ── Tier 2: leftovers — probably safe, review first ────────────────────────
  { name: 'bin', tier: 2, desc: '.NET output OR hand-written scripts — verify before cleaning', regen: 'dotnet build (if build output)' },
  { name: '.cache', tier: 2, desc: 'Tool cache dir (webpack/babel/...)', regen: 'auto on next run' },
  { name: '.vercel', tier: 2, desc: 'Vercel CLI link/deploy metadata', regen: 'vercel link' },
  { name: '.serverless', tier: 2, desc: 'Serverless Framework packaging state', regen: 'serverless deploy' },
  { name: 'artifacts', tier: 2, desc: 'Build artifacts store (project-specific)', regen: 'project build pipeline' },
  { name: 'tmp', tier: 2, desc: 'Project temp dir (check it is not in use)', regen: 'auto' },
  { name: 'temp', tier: 2, desc: 'Project temp dir (check it is not in use)', regen: 'auto' },
  { name: 'logs', tier: 2, desc: 'Project log dir (usually safe to trim)', regen: 'auto' },
  // Orphaned framework-build variants like .next-local, .next-build-check — any
  // ".next*" folder that is not the live ".next" itself (generalized pattern).
  { match: /^\.next[-_].+/i, tier: 2, desc: 'Orphaned Next.js build variant', regen: 'next build' },
  // Stale deploy/backup clones: "*-deploy-*", "*-backup-*", "*-old" dirs.
  { match: /-(deploy|backup|old|copy)([-_.].+)?$/i, tier: 2, desc: 'Possible stale deploy/backup clone — verify before cleaning', regen: 're-clone / re-deploy' },
];

// Tier 0 protected — informational only, never offered for deletion.
export function protectedPaths(platform = process.platform) {
  if (platform === 'win32') {
    const local = process.env.LOCALAPPDATA || path.join(H, 'AppData', 'Local');
    return [
      path.join(local, 'Programs'),
      path.join(local, 'Packages'),
      'C:\\Windows\\Installer',
      path.join(process.env.APPDATA || path.join(H, 'AppData', 'Roaming'), 'npm'),
    ];
  }
  if (platform === 'darwin') {
    return ['/Applications', path.join(H, 'Library', 'Application Support')];
  }
  return [path.join(H, '.local', 'share'), path.join(H, '.config')];
}
