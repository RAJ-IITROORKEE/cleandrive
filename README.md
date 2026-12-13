# CleanDrive

**Find out what is filling your disk, without deleting anything.** A small read-only command-line tool and an Agent Skill for developers and their AI coding agents.

![License: GPL v3](https://img.shields.io/badge/license-GPL--3.0-blue)
![Platform: Windows](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D6)
![Status: early preview](https://img.shields.io/badge/status-early%20preview-orange)
![Version 0.4.0](https://img.shields.io/badge/version-0.4.0-lightgrey)

> **Early preview, unfinished.** Two read-only commands exist, on Windows only. There are no releases or installers; you build it from source. Commands and the report format will still change. See [Status](#status).

## Why

Long sessions with AI coding agents leave a lot behind: `node_modules` in every experiment, build output, virtual environments, caches. On a 512 GB laptop that fills the disk quickly, and it is hard to tell what can go without breaking a project you are still working on.

CleanDrive answers three questions, and stops there:

1. **How full is each drive?**
2. **Which folders are development leftovers, and how big is each one?**
3. **Which of them look regenerable and abandoned, and which need a person to look?**

It reports. It does not decide, and it has no command that deletes, moves or changes a file.

## What you get

Ask an agent that has the skill "what is filling my projects folder?" and it answers in one fixed format. A shortened example:

**Tier 1: regenerable, version-controlled and idle**

| # | Folder | Size | What it is | Idle | Evidence | Comes back with | Suggestion |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | `ml-notebooks\.venv` | 11.5 MB | Python virtualenv | 340 days | manifest `requirements.txt`; under version control | `python -m venv .venv && pip install -r requirements.txt` | **Remove candidate**: restore with `python -m venv .venv && pip install -r requirements.txt` |
| 2 | `old-shop\node_modules` | 8.4 MB | Node.js dependencies | 212 days | manifest `package.json`; under version control | `npm/pnpm/yarn install` | **Remove candidate**: restore with `npm/pnpm/yarn install` |

**Tier 2: needs your review**

| # | Folder | Size | What it is | Idle | Why it is tier 2 | Suggestion |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | `new-site\node_modules` | 9.8 MB | Node.js dependencies | 2 days | the project was written to recently | **Keep**: project written to 2 days ago |
| 2 | `old-shop-backup` | 7.4 MB | Possible stale deploy/backup clone - verify first | 500 days | the folder name alone says too little; not inside a version-controlled project | **Archive candidate**: looks like an old copy; compress it into an archive if you still want it |
| 4 | `tools\portable-editor\node_modules` | 4.7 MB | Node.js dependencies | 400 days | not inside a version-controlled project | **Leave alone**: may belong to an installed tool; touch only if you know it is yours |

The full report also has a drive table, a scan summary, totals by kind of folder, what was skipped or could not be read, and a short list of insights. The complete example is in [skills/cleandrive/references/output-format.md](skills/cleandrive/references/output-format.md).

## Quick start

Requirements: Windows 10 or 11 (x64), [Rust](https://rustup.rs) 1.85 or newer with the MSVC toolchain, and the Visual Studio C++ build tools.

```powershell
git clone https://github.com/RAJ-IITROORKEE/cleandrive
cd cleandrive
cargo build --release
```

The result is `target\release\cleandrive.exe`: one file of about 290 KiB, with no third-party crates and no runtime to install. Copy it to a folder on your `PATH`, then:

```powershell
cleandrive volumes --json                       # how full is each drive
cleandrive dev scan "C:/work/projects" --json   # leftovers in one folder
cleandrive dev scan D:/ --json                  # leftovers on a whole drive
```

Write paths with forward slashes. They work in every shell; backslashes can trip `cmd` and `bash` ([why](docs/dev-scan.md)).

The output is JSON, made for an agent to read. Every size comes both in bytes and as text such as `364.5 MB`, in the units Windows Explorer shows.

<details>
<summary>A shortened JSON report</summary>

```json
{"schema":1,"command":"dev scan","status":"complete",
"root":"C:\\work\\projects","max_depth":64,"max_entries":5000000,"inactive_days":30,"as_of_unix":1797000000,"top":50,
"totals":{"targets":2,"logical_bytes":5724,"logical_text":"5.6 KB","files":4,"tier1_targets":1,"tier1_bytes":4096,"tier1_text":"4.0 KB","tier2_targets":1,"tier2_bytes":1628,"tier2_text":"1.6 KB"},
"targets":[
{"path":"C:\\work\\projects\\old-shop\\node_modules","size":4096,"size_text":"4.0 KB","files":2,"rule":"node_modules","tier":1,"why":["regenerable","version-controlled","idle"],"idle_days":212,"manifest":"package.json","complete":true},
{"path":"C:\\work\\projects\\new-site\\dist","size":1628,"size_text":"1.6 KB","files":2,"rule":"dist","tier":2,"why":["active"],"idle_days":0,"manifest":"package.json","complete":true}
],
"omitted":{"tier1_targets":0,"tier1_bytes":0,"tier1_text":"0 B","tier2_targets":0,"tier2_bytes":0,"tier2_text":"0 B"},
"by_rule":{
"node_modules":{"targets":1,"bytes":4096,"bytes_text":"4.0 KB","tier1_targets":1,"tier1_bytes":4096,"tier1_text":"4.0 KB","category":"dependencies","description":"Node.js dependencies","regenerate":"npm/pnpm/yarn install"},
"dist":{"targets":1,"bytes":1628,"bytes_text":"1.6 KB","tier1_targets":0,"tier1_bytes":0,"tier1_text":"0 B","category":"build-output","description":"Compiler/bundler output","regenerate":"build command"}
},
"tiers":{"1":"Regenerable by evidence ...","2":"Needs a person's review. ..."},
"visited":{"directories":14,"entries":23},
"pruned":{"links":0,"not_local":0,"version_control":2,"protected":0,"beyond_depth":0},
"errors":{"access_denied":0,"disappeared":0,"other":0,"unrepresentable_paths":0,"unvisited_directories":0},
"error_samples":[],
"entry_limit_reached":false,
"caution":"Targets are matched by folder name. A tier is a review priority ..."}
```

</details>

Every option, exit status and report field is described in [docs/dev-scan.md](docs/dev-scan.md) and [docs/volumes.md](docs/volumes.md).

## How the tiers work

`dev scan` matches about 40 folder names (`node_modules`, `dist`, `target`, `.venv`, `__pycache__` and so on) and gives each match a tier from evidence it collects on the way.

**Tier 1** needs all four:

| Evidence | What it means |
| --- | --- |
| Regenerable | It is a cache, or a matching manifest sits beside it: `package.json` for `node_modules`, `Cargo.toml` for `target`, and so on |
| Version-controlled | A `.git`, `.svn` or `.hg` is in the project folder or above it. This is what tells your project from an installed tool, which also has a `package.json` beside its `node_modules` |
| Idle | No file in the project was written for 30 days (`--inactive-days` changes that) |
| Fully read | Nothing was cut off by an error or a limit |

**Tier 2** is everything else, and the report says why: the project is active, it is not under version control, no manifest was found, the folder name alone says too little, or part of it could not be read.

A tier is a review priority, not a verdict. Idle means that no file was written, not that the project is unused, and a copied folder keeps its old dates. The exact rules and their limits are in [docs/dev-scan.md](docs/dev-scan.md#tiers).

## Use with an agent

[skills/cleandrive/](skills/cleandrive/) is an [Agent Skill](https://agentskills.io) for Claude Code, Codex, OpenCode and other agents that load skills. It needs the `cleandrive` executable on `PATH`.

```powershell
npx skills add RAJ-IITROORKEE/cleandrive
```

The skill makes every agent:

- run only `cleandrive`, and never delete, move or clean anything;
- answer in the same eight sections, with the same columns, every time;
- copy sizes from the report and never calculate them;
- give every folder a suggestion that starts with one of six labels: **Remove candidate** (tier 1 only), **Re-scan**, **Keep**, **Archive candidate**, **Leave alone**, **Review**;
- say so when a scan was partial, and name the folders it could not read.

The skill has not yet been run end to end in a real agent; see [Status](#status).

## Safety

- **Read-only.** There is no command that deletes, moves or changes a file, and no option that turns one on.
- **Windows, installed software and tool folders are never searched.** `Windows`, `Program Files`, `ProgramData`, the Recycle Bin, and each user's `AppData` and dot-folders such as `.vscode` or `.cargo` are skipped and counted.
- **Links are never followed.** Symbolic links, junctions and other reparse points are counted and skipped.
- **Cloud placeholders are left alone.** Files that are not stored on the local disk are counted and neither opened nor sized.
- **Version control is protected.** `.git`, `.svn` and `.hg` folders are never entered.
- **Honest about gaps.** If a folder cannot be read or a limit is reached, the report says `partial`, counts what was missed and names up to ten of the folders.
- **Refuses unclear scan roots.** Network and optical drives, device paths, and any folder that is a link or lies below one are refused.

## Status

Version 0.4.0. Tested with 39 automated tests on generated folder trees, and run once on three real drives.

| Area | State |
| --- | --- |
| Free space per drive (`volumes`) | Done |
| Development leftovers in a folder or on a whole drive (`dev scan`) | Done. Run on three real NTFS drives on one machine; see the [field test](docs/field-test-2026-12-13.md) |
| Evidence-based tiers | Done, second version. The first was wrong on a system drive, and the field test caught it |
| Fixed report format for agents | Done in the skill, with a worked example |
| The skill run by a real agent | Not yet. A test with only the scan commands allowed is prepared but has not been completed |
| A general "biggest folders and files" view of a drive | Not started |
| Known cache locations (npm, pip, cargo, browsers, agent caches) | Not started |
| An exact, read-only cleanup plan the user can review | Not started |
| Releases, installers, a `PATH` entry | Not started |
| macOS and Linux | Not started. The Rust code compiles on Windows only |
| Deleting anything | Deliberately absent. If it is ever added, it will be a separate, explicitly approved step |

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
- The figures were taken before the tiers were added. Timed alternately against the earlier builds, the current one is within 3 percent on every workload.
- These are small synthetic trees on one machine, not a claim about your disk.

The method, the fixtures and the commands to repeat this are in [benchmarks/README.md](benchmarks/README.md).

## Documentation

| Path | Contents |
| --- | --- |
| [docs/dev-scan.md](docs/dev-scan.md) | `dev scan`: options, exit statuses, protected locations, tiers, every report field |
| [docs/volumes.md](docs/volumes.md) | `volumes`: the report and its fields |
| [docs/field-test-2026-12-13.md](docs/field-test-2026-12-13.md) | The first run on real drives: numbers, checks, and what it found wrong |
| [docs/research.md](docs/research.md) | Design research: prior tools, Windows scanning, agent safety |
| [skills/cleandrive/](skills/cleandrive/) | The Agent Skill, its report format and a worked example |
| [benchmarks/](benchmarks/) | Benchmark harnesses and method |
| [AGENTS.md](AGENTS.md) | Development rules for people and agents working on this repository |

`src/` and `tests/` hold the Rust code and its tests. `cli/`, `docs/legacy/` and `migration/` hold the legacy tool and material kept for history.

## The legacy Node CLI

`cli/` holds the earlier Node.js implementation. It is kept byte for byte as the baseline that the benchmarks compare against, and it is not the product. It includes cleanup commands that delete files; the Rust preview has no equivalent and this project does not recommend running them. It will be removed once the Rust CLI replaces it. Its own `package.json` still carries its original MIT notice and an outdated repository address.

## Contributing

This is an early, single-author project, and the interfaces are not stable yet. Bug reports and design feedback are welcome as [GitHub issues](https://github.com/RAJ-IITROORKEE/cleandrive/issues); please open one before starting a larger change.

Before sending a change, run the same checks the project uses:

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The tests build small throwaway folder trees under `target\tmp`, run the real executable on them, and check its output, its exit status and that the tree was left unchanged. Drive-root behaviour is tested by mapping a spare drive letter onto such a tree with `subst`, never by scanning a real drive. Two rules are not negotiable: the tool stays read-only, and tests never use real user data. The rest is in [AGENTS.md](AGENTS.md).

## License

Copyright (c) 2026 rajra

CleanDrive is free software: you can redistribute it and/or modify it under the terms of the
GNU General Public License, version 3, as published by the Free Software Foundation. It is
distributed without any warranty. See [LICENSE](LICENSE).
