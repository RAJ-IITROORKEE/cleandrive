# Record the legacy scan in a disposable Windows VM

> **Retired on 2026-12-12.** This procedure was never run. Parity with the legacy scan is checked by the benchmark harness in `benchmarks/` instead. The text below is kept for history.

This development gate is **not** an installation guide. Run it only inside a clean x64 Windows VM, with the network disconnected for execution and host folders, clipboard sharing, and host credential sharing disabled. Use a standard user on the guest. `rust-anything` does not provide an OS sandbox. The guest is the isolation boundary; the probe only checks a known synthetic tree and its output.

## Stage the two cases

Use a fresh, private, local NTFS staging directory. The examples below assume `C:\CleanDriveMigration` with write access for the guest user and no spaces in the path. Do not reuse a stage from a previous run or put it in a sync folder. Transfer only the following reviewed files; do not clone or copy the whole project into the guest:

| Guest path, relative to the staging root | Contents |
| --- | --- |
| `cli/package.json`, `cli/bin/cleandrive.js`, `cli/src/*.js` | Frozen legacy package and its five JS files (one entry point and four modules). Check them against the baseline hashes below. |
| `migration/cases.jsonl` | The two checked-in synthetic cases, unmodified. |
| `dev/migration/replay/probe.mjs` | The reviewed probe from `migration/probe.mjs`. |
| `tools/node.exe` | Verified x64 Node executable; use the baseline version for legacy parity. |
| `tools/rust-anything.exe` | From the pinned [v2.1.0 Windows x64 MSVC release archive](https://github.com/erkamyaman/rust-anything/releases/download/v2.1.0/rust-anything-v2.1.0-x86_64-pc-windows-msvc.zip). Verify the ZIP SHA-256 `ffa1bf427816d28cfa4a2c84dd5a1503474e74091b60cbb21f1e653734082197` before extraction. |
| `dev/migration/tmp/`, `recorder/` | Two fresh, initially empty directories. `recorder/` is the only directory upstream will search for examples. |

Before setting the launcher's preflight marker, confirm the guest is isolated, the stage and its ancestors are on local NTFS, all staged entries are ordinary (no reparse points, offline/recall flags, or shared mounts), and no other process can change the stage. Verify the stock Windows `System32\robocopy.exe`; there must be no `robocopy.com` shadow in `System32` or alternate helper in the tools directory. Do not stage user files, legacy README examples, repo metadata, raw benchmark data, `probe.test.mjs`, or unrelated commands. Stop if there is anything unexpected. The marker attests to these checks; it does not enforce them.

## Record, inspect, then replay

In a guest-only PowerShell session started with `-NoProfile`, launch the pinned tool without inheriting the shell environment. The paths below are fixed for the reviewed layout; do not substitute arbitrary command strings or arguments.

```powershell
$stage = 'C:\CleanDriveMigration'
$repo = "$stage\recorder"
$tmp = "$stage\dev\migration\tmp"
$node = "$stage\tools\node.exe"
$probe = "$stage\dev\migration\replay\probe.mjs"
$probeUri = ([Uri]$probe).AbsoluteUri
$bootstrap = "--eval=import('$probeUri')"
$inputs = "$stage\migration\cases.jsonl"
$windows = [Environment]::GetFolderPath('Windows')

$legacyHashes = @{
    'package.json'      = 'f5e9b45259a24fb2be860772124b26f6665d7e4ca674c47f6f6f1422e6857419'
    'bin/cleandrive.js' = '651d33e1d58eed284eeebc54736cfcc2ac129cf2c01752a5c46ec6bfc632c23e'
    'src/cleaner.js'    = '274abf37695b526cdcd673bb24101853726e39aae01f6cff2db735dc6d658046'
    'src/report.js'     = '593f9eb064b27271f91a0363cfbc6818a3da80f94b38e123ee3b01767e3a5dba'
    'src/scanner.js'    = 'efdfedc0d3b4d64987745739a0f078bed4a8c89f8ef04a1d250788d61e4e6a5d'
    'src/targets.js'    = '7721c5ae9154f8db2a95a167dd1577d9bef627d9b16f4aeeea171328d2325934'
}
foreach ($file in $legacyHashes.Keys) {
    $sha = Get-FileHash -LiteralPath (Join-Path "$stage\cli" $file) -Algorithm SHA256 -ErrorAction Stop
    if ($sha.Hash -ne $legacyHashes[$file]) { throw "Legacy baseline mismatch: $file" }
}

function Invoke-IsolatedRecorder([string]$FixedArguments) {
    $start = New-Object System.Diagnostics.ProcessStartInfo
    $start.FileName = "$stage\tools\rust-anything.exe"
    $start.Arguments = $FixedArguments
    $start.WorkingDirectory = $repo
    $start.UseShellExecute = $false
    $start.EnvironmentVariables.Clear()
    $start.EnvironmentVariables['SystemRoot'] = $windows
    $start.EnvironmentVariables['WINDIR'] = $windows
    $start.EnvironmentVariables['PATH'] = "$windows\System32"
    $start.EnvironmentVariables['NoDefaultCurrentDirectoryInExePath'] = '1'
    $start.EnvironmentVariables['TEMP'] = $tmp
    $start.EnvironmentVariables['TMP'] = $tmp
    $start.EnvironmentVariables['CLEANDRIVE_MIGRATION_PREFLIGHT'] = 'offline-vm-v1'
    $p = [System.Diagnostics.Process]::Start($start)
    try {
        $p.WaitForExit()
        if ($p.ExitCode -ne 0) { throw "Recorder exited with code $($p.ExitCode)" }
    } finally {
        $p.Dispose()
    }
}

Invoke-IsolatedRecorder "app record $repo --inputs $inputs --no-traps --timeout 15 -- $node $bootstrap -- node"
```

The fixed `--eval` imports only the staged probe by file URL; do not substitute code or pass additional Node flags. Node 24 fails to launch the probe as a script if its path has the Windows verbatim prefix that `rust-anything` adds when canonicalizing paths.

Review `recorder/rust/app-cases/` before any replay. Accept exactly `generated-output-and-source` and `no-generated-output`, each with its original argument and exact fixture bytes. Require no discovered examples or traps, no unstable or skipped cases, an empty stderr and exit zero for each case, and no `.out` side effects. Reject saved stdin, environment additions or other execution options, effect hooks, and wildcard, tolerance, or order relaxations. The saved command must be exactly the verified absolute Node executable, `$bootstrap`, `--`, and the literal `node` mode. Check exact projected stdout independently: `[{"path":"web/.next","size":6}]` and `[]`, respectively (one JSON line each).

Only after that review, replay the saved original in the **same** guest with the same sanitized launcher. Require both cases to pass with zero skips. Keep the reviewed cases, tool version, input hashes and result locally as phase evidence. Do not copy a replay config containing guest absolute paths into the release.

```powershell
Invoke-IsolatedRecorder "app replay $repo --timeout 15"
```

After the port exists, replay against the approved Rust preview through the same probe; do not change the original evidence. This proves only exact candidate paths and logical sizes on these fixtures. Protection classification, traversal limits, and no-follow behavior require independent CLI tests; performance uses the separate `benchmarks/` harness. Never run global setup or use generated fallback commands.
