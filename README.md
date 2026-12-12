# CleanDrive

> **Early preview, unfinished.** One read-only command exists so far, on Windows only. There are no releases or installers; you build it from source. Commands and the report format will change. See [What is not built yet](#what-is-not-built-yet).

**Read-only disk evidence for people and their AI agents.**

Long agent-driven development sessions fill a small SSD with dependency folders, build output and caches. CleanDrive finds them, measures them, and reports what it saw as JSON that a person or an agent (Claude Code, Codex, OpenCode and others) can reason about. It reports; it does not decide, and it does not delete.

## What works today

One command:

```powershell
cleandrive dev scan "C:\work\projects" --json
```

It searches a projects folder for development leftovers by folder name (`node_modules`, `dist`, `target`, `.venv`, `__pycache__` and about 35 more) and reports each one's size. A shortened example of the report:

```json
{"schema":1,"command":"dev scan","status":"complete",
"root":"C:\\work\\projects","max_depth":8,"max_entries":5000000,
"totals":{"targets":2,"logical_bytes":5724,"files":4},
"targets":[
{"path":"C:\\work\\projects\\shop\\node_modules","size":4096,"files":2,"rule":"node_modules","complete":true},
{"path":"C:\\work\\projects\\shop\\dist","size":1628,"files":2,"rule":"dist","complete":true}
],
"rules":{
"node_modules":{"category":"dependencies","description":"Node.js dependencies","regenerate":"npm/pnpm/yarn install"},
"dist":{"category":"build-output","description":"Compiler/bundler output","regenerate":"build command"}
},
"visited":{"directories":9,"entries":14},
"pruned":{"links":0,"not_local":0,"version_control":1,"beyond_depth":0},
"errors":{"access_denied":0,"disappeared":0,"other":0,"unrepresentable_paths":0,"unvisited_directories":0},
"entry_limit_reached":false,
"caution":"Targets are matched by folder name only. ..."}
```

Options, exit statuses and every report field are described in [docs/dev-scan.md](docs/dev-scan.md).

## Safety

- **Read-only.** There is no command that deletes, moves or changes a file, and no option that turns one on.
- **Links are never followed.** Symbolic links, junctions and other reparse points are counted and skipped, including one whose name matches a rule.
- **Cloud placeholders are left alone.** Files that are not stored on the local disk are counted and neither opened nor sized.
- **Version control is protected.** `.git`, `.svn` and `.hg` folders are never entered.
- **Honest about gaps.** If a folder cannot be read or a limit is reached, the report says `partial` and counts what was missed, instead of reporting a smaller number as if it were complete.
- **A match is a candidate, not a verdict.** Folders are matched by name. An installed tool may need its `node_modules`; a folder called `bin` may hold hand-written scripts.
- **Refuses unclear scan roots.** Network paths, device paths, and any folder that is a link or lies below one are refused.

## What is not built yet

| Planned | Status |
| --- | --- |
| Free space per drive | Not started |
| Whole-drive and whole-computer usage view | Not started. A drive root is accepted by `dev scan` but has no test yet |
| Ranking by evidence: regenerable and inactive (tier 1) against needs review (tier 2) | Not started. Today every match is reported as a candidate without a tier |
| An exact, read-only cleanup plan the user can review | Not started |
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

The result is one executable of about 270 KiB with no third-party crates and no runtime to install. Copy it to a folder on your `PATH` to call it as `cleandrive`.

Checks used during development:

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The tests build small throwaway folder trees under `target\tmp`, run the real executable on them, and check its output, exit status and that the tree was left unchanged.

## Use with an agent

[skills/cleandrive/](skills/cleandrive/) is an [Agent Skill](https://agentskills.io) that tells an agent how to run the scan and how to present the result without overstating it. It needs the `cleandrive` executable on `PATH`.

```powershell
npx skills add RAJ-IITROORKEE/cleandrive
```

Like the CLI, the skill is a preview. It only reads and reports.

## Measurements so far

Preliminary, from one development machine (Windows 11, 16 logical processors, NTFS on an external SSD, warm file cache). Repeat medians, including process start. Both programs reported exactly the same folders and sizes on both generated fixture trees.

| Fixture | Legacy Node CLI | Rust preview |
| --- | --- | --- |
| 11 files, 6 targets | 205.5 ms, 51.0 MiB peak | 23.0 ms, 4.1 MiB peak |
| 5,400 files, 48 targets | 721.7 ms, 53.4 MiB peak | 24.5 ms, 4.5 MiB peak |

Read these with care:

- About 21 ms of each Rust figure is Windows starting the process; `cleandrive --version` alone takes that long.
- The legacy memory figure covers its main process only and leaves out the `robocopy` processes it starts.
- On a larger generated tree (53,400 files) the Rust scan took 175 ms with one thread and 64 ms with eight, at 4.1 to 5.0 MiB peak memory.
- These are small synthetic trees on one machine, not a claim about your disk.

The method, the fixtures and the commands to repeat this are in [benchmarks/README.md](benchmarks/README.md).

## Repository layout

| Path | Contents |
| --- | --- |
| `src/`, `tests/`, `Cargo.toml` | The Rust preview and its tests |
| `docs/dev-scan.md` | The `dev scan` command and report, in full |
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
