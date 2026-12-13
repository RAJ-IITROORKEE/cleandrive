# Windows `dev scan` benchmark

Run from the repository root on a fixed NTFS volume with Windows PowerShell 5.1 or newer and, for the legacy run, Node.js 18+ on `PATH`. The harness uses PowerShell, .NET and Win32 only; no package install, build, or elevation is needed. Use a trusted standalone release executable when testing Rust.

```powershell
# Baseline: the legacy CLI in this checkout
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\benchmarks\run.ps1

# Optional: legacy rebaseline against another unchanged checkout containing cli/
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\benchmarks\run.ps1 -LegacyRoot 'E:\path\to\checkout' -Runs 9

# Compare only after the Rust executable has been built separately
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\benchmarks\run.ps1 -RustExe 'E:\path\to\cleandrive.exe'
```

`-Runs` counts repeats after the first sample: the default is one separate first run plus five repeats **per fixture and implementation**. Compare the repeat medians on the same machine and keep the raw samples; background I/O and antivirus can affect results. The first sample follows fixture creation or validation, so it is not a cold-cache measurement. The harness does not flush caches.

The harness passes only `dev scan <fixture-root> --json --depth 4` to the scanner (with the script entrypoint before those arguments for Node). It never runs cleanup or takes a user-supplied scan root. Both scanners see the same two deterministic fixture trees under `dev/benchmark/fixtures-v1/`:

| Fixture | Files | Expected targets | Purpose |
|---|---:|---:|---|
| `small` | 11 | 6 | Spaces in paths, empty candidate, pattern candidate, a nested match counted only as part of its outer target, ordinary and protected decoys, and the depth boundary. Root is depth 0; matches whose parent is at depth 4 are included. |
| `many` | 5,400 | 48 | Twelve small projects with dependency and build/cache trees split across many files. |

On 4 KiB-cluster NTFS the files contain about 5.84 MiB of logical data. The cluster-rounded fixture budget, including a directory cluster and metadata allowance, is about 34.7 MiB total. The runner rejects larger geometry if it would exceed the fixture budget. Existing fixtures are reused only if they pass exact layout and content checks; they are never overwritten or deleted by the harness.

Every stdout is checked for an exact set of `targets` entries with absolute `path` strings and numeric `size` in logical bytes. Order, additional JSON fields, slash direction and the Windows verbatim drive-path prefix do not affect comparison. The harness also snapshots fixture paths, file bytes, file/directory creation and write times and attributes before and after each suite (not access times), and checks that the payload inventory and SHA-256 hashes are unchanged.

Results are stored under `dev/benchmark/runs/<utc-timestamp>-<implementation>-<suffix>/`. `report.json` contains the exact arguments, samples, medians, expected candidates, fixture hashes and payload file hashes. The raw stdout and stderr are saved without text conversion. Output sizes are raw bytes; wall time includes process startup and output pipe drain, not JSON validation or archiving. Peak working set is the Win32 `GetProcessMemoryInfo` high-water mark for **the main process only**; it excludes child processes such as legacy `robocopy`. Payload bytes count the uncompressed legacy `bin/`, `src/`, `package.json` and README, or the Rust exe alone. They exclude Node, `robocopy`, OS/shared runtimes, and ancillary Rust files, so they are not total installed footprint or compressed download size.

## Worker-count comparison: `scale.ps1`

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\benchmarks\scale.ps1 -RustExe 'E:\path\to\cleandrive.exe' -Workers '1,2,4,8,16'
```

Runs only the Rust executable, with `dev scan <fixture> --json --depth 4 --top 0 --workers N`, on one larger generated tree under `dev/benchmark/scale-v1/`: 53,400 files of 96 to 495 bytes in about 7,800 folders, 180 expected targets. The tree is generated once (about 80 MiB of volume space including NTFS metadata; delete the folder to reclaim it), checked against its plan on every run and never overwritten. Every sample must report `complete` and exactly the planned targets and sizes.

Wall time includes process start, which costs about as much as `cleandrive --version`; subtract that to estimate the scan alone. Run a new build a few dozen times before measuring: on the development host the first launches of a freshly built executable took 120 to 380 ms each.
