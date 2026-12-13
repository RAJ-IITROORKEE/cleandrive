# CleanDrive

> **Early preview, unfinished.** Two read-only commands exist so far, on Windows only. There are no releases or installers; you build it from source. Commands and the report format will change. See [What is not built yet](#what-is-not-built-yet).

**Read-only disk evidence for people and their AI agents.**

Long agent-driven development sessions fill a small SSD with dependency folders, build output and caches. CleanDrive shows how full each drive is, finds those leftovers, measures them, and ranks them by evidence into two review tiers. The report is JSON that a person or an agent (Claude Code, Codex, OpenCode and others) can reason about. It reports; it does not decide, and it does not delete.

## What works today

**How full is each drive?**

```powershell
cleandrive volumes --json
```

**What is a projects folder, or a whole drive, wasting space on?**

```powershell
cleandrive dev scan "C:\work\projects" --json
cleandrive dev scan D:\ --json
```

`dev scan` searches for development leftovers by folder name (`node_modules`, `dist`, `target`, `.venv`, `__pycache__` and about 35 more), reports each one's size, and gives it a tier:

- **Tier 1:** regenerable by evidence (a cache, or a manifest such as `package.json` sits beside it), inside a version-controlled project, no file in that project written for 30 days, and fully read.
- **Tier 2:** everything else, with the reason: the project is active, it is not under version control, no manifest was found, the folder name alone says too little, or part of it could not be read.

A report lists the 50 largest targets of each tier and sums the rest, so it stays small enough for an agent to read.

A shortened example of the report:

```json
{"schema":1,"command":"dev scan","status":"complete",
"root":"C:\\work\\projects","max_depth":64,"max_entries":5000000,"inactive_days":30,"as_of_unix":1797000000,"top":50,
"totals":{"targets":2,"logical_bytes":5724,"files":4,"tier1_targets":1,"tier1_bytes":4096,"tier2_targets":1,"tier2_bytes":1628},
"targets":[
{"path":"C:\\work\\projects\\old-shop\\node_modules","size":4096,"files":2,"rule":"node_modules","tier":1,"why":["regenerable","version-controlled","idle"],"idle_days":212,"manifest":"package.json","complete":true},
{"path":"C:\\work\\projects\\new-site\\dist","size":1628,"files":2,"rule":"dist","tier":2,"why":["active"],"idle_days":0,"manifest":"package.json","complete":true}
],
"omitted":{"tier1_targets":0,"tier1_bytes":0,"tier2_targets":0,"tier2_bytes":0},
"by_rule":{
"node_modules":{"targets":1,"bytes":4096,"tier1_targets":1,"tier1_bytes":4096,"category":"dependencies","description":"Node.js dependencies","regenerate":"npm/pnpm/yarn install"},
"dist":{"targets":1,"bytes":1628,"tier1_targets":0,"tier1_bytes":0,"category":"build-output","description":"Compiler/bundler output","regenerate":"build command"}
},
"tiers":{"1":"Regenerable by evidence ...","2":"Needs a person's review. ..."},
"visited":{"directories":14,"entries":23},
"pruned":{"links":0,"not_local":0,"version_control":2,"protected":0,"beyond_depth":0},
"errors":{"access_denied":0,"disappeared":0,"other":0,"unrepresentable_paths":0,"unvisited_directories":0},
"error_samples":[],
"entry_limit_reached":false,
"caution":"Targets are matched by folder name. A tier is a review priority ..."}
```

Options, exit statuses, every report field and the exact tier rules are in [docs/dev-scan.md](docs/dev-scan.md) and [docs/volumes.md](docs/volumes.md).

## Safety

- **Read-only.** There is no command that deletes, moves or changes a file, and no option that turns one on.
- **A tier is a review priority, not a verdict.** Tier 1 means the evidence points to "regenerable and idle". Idle means no file was written, not that the project is unused, and a copied folder keeps its old dates.
- **Windows, installed software and tool folders are never searched.** `Windows`, `Program Files`, `ProgramData`, the Recycle Bin, and each user's `AppData` and dot-folders such as `.vscode` or `.cargo` are skipped and counted, because a `node_modules` inside an installed program is part of that program.
- **Tier 1 needs version control.** An editor extension also has a `package.json` beside its `node_modules`. What tells your project from an installed tool is a `.git`, `.svn` or `.hg` in the project or above it.
- **Links are never followed.** Symbolic links, junctions and other reparse points are counted and skipped, including one whose name matches a rule.
- **Cloud placeholders are left alone.** Files that are not stored on the local disk are counted and neither opened nor sized.
- **Version control is protected.** `.git`, `.svn` and `.hg` folders are never entered.
- **Honest about gaps.** If a folder cannot be read or a limit is reached, the report says `partial` and counts what was missed, instead of reporting a smaller number as if it were complete.
- **Refuses unclear scan roots.** Network and optical drives, device paths, and any folder that is a link or lies below one are refused.

## What is not built yet

| Planned | Status |
| --- | --- |
| Free space per drive | Done: `volumes` |
| Scanning a whole drive for development leftovers | Done: `dev scan` on a drive root. Run on three real drives on one machine; see the [field test](docs/field-test-2026-12-13.md) |
| Evidence-based tiers | Second version done: manifest beside the target, version control, and days since the last file write. The first version was wrong on a system drive; the field test found it |
| A general "biggest folders and files" view of a drive | Not started |
| Known cache locations (npm, pip, cargo, browsers, agent caches) | Not started |
| An exact, read-only cleanup plan the user can review | Not started |
| Testing the skill with real agents | Not started |
| Releases, installers, a `PATH` entry | Not started |
| macOS and Linux | Not started. The Rust code compiles on Windows only |
| Deleting anything | Deliberately absent. If it is ever added, it will be a separate, explicitly approved step |

## Build

Requirements: Windows 10 or 11 (x64), [Rust](https://rustup.rs) 1.85 or newer with the MSVC toolchain, and the Visual Studio C++ build tools.

```powershell
git clone https://github.com/RAJ-IITROORKEE/cleandrive
cd cleandrive
cargo build --release
.\target\release\cleandrive.exe --version
```

The result is one executable of about 290 KiB with no third-party crates and no runtime to install. Copy it to a folder on your `PATH` to call it as `cleandrive`.

Checks used during development:

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The tests build small throwaway folder trees under `target\tmp`, run the real executable on them, and check its output, exit status and that the tree was left unchanged. Drive-root behaviour is tested by mapping a spare drive letter onto such a tree with `subst`, never by scanning a real drive.

## Use with an agent

[skills/cleandrive/](skills/cleandrive/) is an [Agent Skill](https://agentskills.io) that tells an agent how to run the commands and how to present the result without overstating it. It needs the `cleandrive` executable on `PATH`.

```powershell
npx skills add RAJ-IITROORKEE/cleandrive
```

The skill makes every agent answer in the same fixed format: a drive table, a scan summary, one table per tier with a size and a suggestion for every folder, totals by kind, and what was skipped or unreadable. A complete example is in [skills/cleandrive/references/output-format.md](skills/cleandrive/references/output-format.md).

Like the CLI, the skill is a preview. It only reads and reports, and it has not yet been tested with real agents.

## Measurements so far

**On real drives.** One machine, three NTFS volumes scanned from the drive root, cache state not controlled. Details, checks and limits are in the [field test](docs/field-test-2026-12-13.md).

| Volume | Entries read | Time, two consecutive runs | Peak memory | Report size |
| --- | ---: | --- | ---: | ---: |
| System drive, 91% used | 174,866 | 1.27 s, 0.58 s | 5.1 MiB | 16.6 KiB |
| External SSD | 808,131 | 7.72 s, 3.32 s | 6.3 MiB | 31.6 KiB |
| Second internal volume | 1,533,578 | 10.19 s, 2.95 s | 7.3 MiB | 29.0 KiB |

The first scan of the day on the largest volume took 20.7 s. Sizes were checked against a separate plain walk for 27 real targets and matched exactly.

**Against the legacy tool, on generated trees.** Preliminary, from one development machine (Windows 11, 16 logical processors, NTFS on an external SSD, warm file cache). Repeat medians, including process start. Both programs reported exactly the same folders and sizes on both generated fixture trees.

| Fixture | Legacy Node CLI | Rust preview |
| --- | --- | --- |
| 11 files, 6 targets | 205.5 ms, 51.0 MiB peak | 23.0 ms, 4.1 MiB peak |
| 5,400 files, 48 targets | 721.7 ms, 53.4 MiB peak | 24.5 ms, 4.5 MiB peak |

Read these with care:

- About 21 ms of each Rust figure is Windows starting the process; `cleandrive --version` alone takes that long.
- The legacy memory figure covers its main process only and leaves out the `robocopy` processes it starts.
- On a larger generated tree (53,400 files) the Rust scan took 175 ms with one thread and 64 ms with eight, at 4.1 to 5.0 MiB peak memory.
- The figures were taken before the tiers were added. Timed alternately against the earlier builds, the current one is within 3 percent on every workload.
- These are small synthetic trees on one machine, not a claim about your disk.

The method, the fixtures and the commands to repeat this are in [benchmarks/README.md](benchmarks/README.md).

## Repository layout

| Path | Contents |
| --- | --- |
| `src/`, `tests/`, `Cargo.toml` | The Rust preview and its tests |
| `docs/dev-scan.md`, `docs/volumes.md` | The commands and their reports, in full |
| `docs/field-test-2026-12-13.md` | The first run on real drives: numbers, checks, and what it found wrong |
| `docs/research.md` | Design research: prior tools, Windows scanning, agent safety |
| `skills/cleandrive/` | The Agent Skill |
| `benchmarks/` | Benchmark harnesses and method |
| `cli/` | The legacy Node CLI, frozen. See below |
| `docs/legacy/`, `migration/` | Material from the legacy tool and a retired test procedure, kept for history |
| `AGENTS.md` | Development rules for people and agents working on this repository |

## The legacy Node CLI

`cli/` holds the earlier Node.js implementation. It is kept byte for byte as the baseline that the benchmarks compare against, and it is not the product. It includes cleanup commands that delete files; the Rust preview has no equivalent and this project does not recommend running them. It will be removed once the Rust CLI replaces it. Its own `package.json` still carries its original MIT notice and an outdated repository address.

## Status and contributions

This is an early, single-author project. Bug reports and design feedback are welcome as GitHub issues. The interfaces are not stable yet, so please open an issue before starting a larger change.

## License

Copyright (c) 2026 rajra

CleanDrive is free software: you can redistribute it and/or modify it under the terms of the
GNU General Public License, version 3, as published by the Free Software Foundation. It is
distributed without any warranty. See [LICENSE](LICENSE).
