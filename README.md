# CleanDrive

**Find out what is filling your disk, without deleting anything.** A small read-only command-line tool and an Agent Skill for developers and their AI coding agents.

![License: GPL v3](https://img.shields.io/badge/license-GPL--3.0-blue)
![Platform: Windows](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D6)
![Status: early preview](https://img.shields.io/badge/status-early%20preview-orange)
![Version 0.9.0](https://img.shields.io/badge/version-0.9.0-lightgrey)

> **Early preview, unfinished.** Windows only. The executable is a pre-release without a code-signing certificate or an installer. Commands and the report format will still change. See [Status](#status).

## Why

Long sessions with AI coding agents leave a lot behind: `node_modules` in every experiment, build output, virtual environments, caches. On a 512 GB laptop that fills the disk quickly, and it is hard to tell what can go without breaking a project you are still working on.

CleanDrive answers these questions, and stops there:

| Question | Command |
| --- | --- |
| How full is each drive? | `cleandrive volumes` |
| What is this folder, and can it go? | `cleandrive explain` |
| Where is the space: which folders and files are the largest, and which large files has nobody written for months? | `cleandrive usage` |
| Which folders are development leftovers, and how big is each one? | `cleandrive dev scan` |
| Which of them look regenerable and abandoned, and which need a person to look? | the tiers of `dev scan` |
| Which projects hold the leftovers, and which projects are idle? | `cleandrive projects` |
| Is there work in a repository that exists nowhere else? | `cleandrive repos` |
| What do package managers, browsers, editors and coding agents keep in my user profile? | `cleandrive caches` |
| How much do coding agents keep, and do their worktrees hold unsaved work? | `cleandrive agents` |
| How big have my WSL and Docker disks grown? | `cleandrive virtual` |
| Which old toolchain, runtime and extension versions are still installed? | `cleandrive toolchains` |
| How much do Windows' own files take: Recycle Bin, Windows.old, page file, update cache, temp? | `cleandrive windows` |
| Which files exist more than once? | `cleandrive duplicates` |
| How much would Windows' file compression save, without deleting anything? | `cleandrive compress` |
| Can an old project become one checked ZIP file, without its `node_modules`? | `cleandrive archive` |
| What grew since the last scan? | `--save`, then `cleandrive diff` |
| How fast is each drive filling, and when will it run out? | `cleandrive snapshot` (or `schedule`), then `cleandrive trend` |
| Can my agent stop before the disk fills up mid-task? | `cleandrive guard`, as an agent hook |
| How do I connect it to Claude Code, Codex or OpenCode? | `cleandrive setup` |
| Can I tell it what to keep, what to skip, and how big a folder may get? | a `.cleandrive.toml` policy file; `cleandrive policy` |
| Exactly which folders could go, for me to decide on? | `cleandrive plan` |

It reports and does not decide. Nothing is ever deleted: the folders you approve from a plan are moved to the Recycle Bin, after each one is checked again, and can be put back.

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

Requirements: Windows 10 or 11, x64.

**Download.** Take `cleandrive-<version>-windows-x64.exe` from the [latest release](https://github.com/RAJ-IITROORKEE/cleandrive/releases), rename it to `cleandrive.exe`, and put it in a folder on your `PATH`. It is one file of about 1.4 MB with no runtime to install. Check it against `SHA256SUMS.txt` from the same release, using the name of the file you downloaded:

```powershell
Get-FileHash .\cleandrive-v0.9.0-windows-x64.exe -Algorithm SHA256
```

A release can be older than the source in this repository; the release page says which version it is.

The executable is not code-signed, so Windows SmartScreen may warn the first time it runs. Release executables are built on the author's machine from the tagged commit. A [release workflow](.github/workflows/release.yml) that builds it on GitHub instead is in the repository, but GitHub Actions is not running for this repository yet.

**Or build it.** With [Rust](https://rustup.rs) 1.88 or newer, the MSVC toolchain and the Visual Studio C++ build tools:

```powershell
git clone https://github.com/RAJ-IITROORKEE/cleandrive
cd cleandrive
cargo build --release
```

The result is `target\release\cleandrive.exe`. There are no third-party crates.

Then:

```powershell
cleandrive volumes --json                         # how full is each drive
cleandrive explain "C:/work/shop/node_modules" --json  # what one file or folder is, and how risky removing it is
cleandrive usage D:/ --json                       # largest folders and files, stale files, kinds of file
cleandrive dev scan "C:/work/projects" --json     # development leftovers in one folder
cleandrive projects "C:/work/projects" --json     # one row per project
cleandrive repos "C:/work/projects" --json        # uncommitted, unpushed and stashed work in every Git repository
cleandrive plan "C:/work/projects" --json --save plan.json   # numbered list of what could go; removes nothing
cleandrive apply plan.json --plan-id <id> --items 1,3 --json   # dry run; add --confirm to move them to the Recycle Bin
cleandrive caches --json                          # tool caches and tool folders in your user profile
cleandrive agents --json --max-seconds 120        # what Codex, Claude Code, OpenCode and others keep
cleandrive virtual --json                         # WSL and Docker virtual disks, and Docker's own usage
cleandrive toolchains --json                      # old Rust, Node, Python, JDK, SDK and extension versions
cleandrive windows --json                         # Recycle Bins, Windows.old, page file, update cache, temp, dumps
cleandrive snapshot --json --folder D:/           # record free space (and D:'s usage) for trend
cleandrive trend --json                           # how fast each drive fills, days until low and full
cleandrive schedule --json --every day            # dry run; add --confirm to snapshot daily, no window
cleandrive guard --hook block --min-free-gb 2     # for an agent hook: exit 2 and a reason when space is low
cleandrive policy --json --check-budgets          # the .cleandrive.toml in force, and folders over budget
cleandrive duplicates "C:/work/projects" --json   # files that hold exactly the same bytes
cleandrive compress "C:/work/old-projects" --json # what Windows file compression would save; --apply --confirm does it
cleandrive archive "C:/work/old-shop" --json      # what a ZIP of it would hold; --confirm writes and checks it
cleandrive usage D:/ --json --max-seconds 90      # stop after 90 seconds with what was seen
```

Write paths with forward slashes. They work in every shell; backslashes can trip `cmd` and `bash` ([why](docs/dev-scan.md)).

The output is JSON, made for an agent to read. Every size comes both in bytes and as text such as `364.5 MB`, in the units Windows Explorer shows.

<details>
<summary>A shortened JSON report</summary>

```json
{"schema":1,"command":"dev scan","status":"complete",
"root":"C:\\work\\projects","max_depth":64,"max_entries":5000000,"max_seconds":null,"inactive_days":30,"as_of_unix":1797000000,"top":50,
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
"entry_limit_reached":false,"time_limit_reached":false,
"caution":"Targets are matched by folder name. A tier is a review priority ..."}
```

</details>

Every option, exit status and report field is described in the [documentation](#documentation).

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

## The other views

**`explain`** answers *what is this, and can it go?* for one path: a leftover with the tier `dev scan` would give it, a known cache with its clear command, an agent's or tool's folder, a toolchain version, something Windows keeps, Git data, tracked or untracked files and unsaved work in its repository, and whether a policy keeps it, with a cautious verdict. See [docs/explain.md](docs/explain.md).

**`usage`** judges nothing. It walks everything it may read and ranks it: the largest folders with their share of the total and the age of their newest file, the largest files, the largest files not written for 180 days (`--stale-days` changes that), and totals for thirteen kinds of file such as video, archive, installer, disk image and model. Unlike `dev scan` it also measures Windows, installed software and tool folders, because that is often where the space went; those rows are marked `protected` and are never offered as stale. See [docs/usage.md](docs/usage.md).

**`projects`** groups what `dev scan` finds by project: one row per repository, or per folder with a manifest, with its size, the share of it that is leftovers, the tier 1 part, how long it has been idle, and its version control. The two commands always agree on the totals. See [docs/projects.md](docs/projects.md).

**`caches`** looks where `dev scan` never does. It measures 36 default cache locations of package managers, browsers and editors, says how the owner of each cache clears it, and measures every dot-folder in your user profile, where coding agents keep their data, naming the largest parts of each. On the machine it was first run on, the largest cache was the `Temp` folder at 17.2 GB, and one agent's data folder was 32.8 GB, 20 GB of it working copies of projects. See [docs/caches.md](docs/caches.md).

**`agents`** measures what 14 known coding agents keep in the user profile, splits it into sessions, logs, caches, worktrees and installed parts, names the largest files (on the first machine: a 22.5 GB session database), and reads the Git state of every worktree an agent made. See [docs/agents.md](docs/agents.md).

**`virtual`** finds the virtual disks of WSL distributions (from the registry) and Docker Desktop, with their size on Windows and how their owner compacts them, and asks the Docker engine over its named pipe what its images, containers, volumes and build cache take. A virtual disk grows but does not shrink by itself. See [docs/virtual.md](docs/virtual.md).

**`toolchains`** lists installed versions of Rust toolchains, Node.js, Python, JDKs, Go, Gradle, Android SDK parts, .NET SDKs and editor extensions, marks the one in use where the tool's own settings say so, and flags the older ones with the owner's uninstall command. See [docs/toolchains.md](docs/toolchains.md).

**`windows`** reports what Windows itself keeps on the system drive (the Recycle Bin of each drive, Windows.old, the hibernation and page files, update downloads, memory dumps, error reports, temporary files, thumbnail and installer caches) with the Windows tool that clears each one, and marks what needs administrator rights as unknown instead of guessing. See [docs/windows.md](docs/windows.md).

**`compress`** estimates what Windows' own file compression (`compact /exe:lzx`) would save in a folder, from samples compressed in memory, and with `--apply --confirm` compresses the files in place: nothing moves, every program still reads them, file times are kept, and `--undo` puts them back. On the first machine a 8.4 GB projects folder would shrink by an estimated 4.4 GB. See [docs/compress.md](docs/compress.md).

**`archive`** packs a project you are done with into one ZIP file, with its `.git` but without its regenerable leftovers, reads every entry back to check it, and with `--move-original` then moves the original into the Recycle Bin, where `restore` or Explorer brings it back. The ZIP writer and its DEFLATE compressor are part of CleanDrive; Windows' own `tar` reads the result. See [docs/archive.md](docs/archive.md).

**`duplicates`** finds files that hold exactly the same bytes: the same size and the same SHA-256. Files of a size that occurs once are never opened; the others are sampled, and only those that still match are read in full, up to a read budget. Two names of one file (hard links) count once. It reports each group with every copy's path and age, and it does not say which copy to keep, because it cannot know. See [docs/duplicates.md](docs/duplicates.md).

**`--save` and `diff`** show growth. Any scan can also write its report to a new file, and `diff` compares two saved reports of the same folder: what grew, shrank, appeared and disappeared, largest movement first. A saved report is never overwritten. See [docs/diff.md](docs/diff.md).

**`snapshot`, `trend` and `schedule`** follow a drive over time. `snapshot` records free space per drive, and a usage report of any folder you name, as small files in a history folder; `trend` fits how fast each drive fills and says in how many days it would run low and run out, and what grew in each followed folder; `schedule` creates a Windows task that takes a snapshot every day or week, without elevation and without a window. See [docs/history.md](docs/history.md).

**`guard`** checks free space in about 40 ms and answers with an exit status agent hooks understand: in Claude Code or Codex, `--hook warn` puts a warning into the session when space is low or about to be, and `--hook block` refuses a shell command, with the reason the model reads, once less than the threshold is left. See [docs/guard.md](docs/guard.md) for the hook settings.

**Policy files** (`.cleandrive.toml`, in your profile or in any folder) set the idle and stale periods, keep folders out of tier 1, plans and `apply`, keep folders out of the leftover scans, and give folders size budgets. A policy can only make CleanDrive more careful; a file it cannot read stops the scan instead of being skipped. See [docs/policy.md](docs/policy.md).

**`repos`** reads every Git repository and worktree below a folder straight from `.git`, without Git and without writing anything: staged, changed, deleted and untracked files, stashes, whether the last commit is known to the remote, and worktrees whose folder is gone. On 105 real repositories its counts matched `git status`, apart from four explained cases. See [docs/repos.md](docs/repos.md).

**`plan`** is the step before any removal. It lists every tier 1 leftover as a numbered item, with its size and what identifies the folder on disk, plus any tier 2 leftover you name yourself with `--include`. It removes nothing. See [docs/plan.md](docs/plan.md).

**`apply` and `restore`** are the only commands that change anything. `apply` takes a saved plan, its id and the item numbers you approved, and is a dry run unless given `--confirm`. Just before each move it checks that the folder is the same folder on disk with the same size, file count and newest write as in the plan, and that no running program holds one of its files open (the Windows Restart Manager names the program). It then renames the folder into the Recycle Bin of its own drive, where Explorer shows it with its original location, or into a holding folder you choose. Every move goes into a log, and `restore` puts a folder back. See [docs/apply.md](docs/apply.md).

**`--max-seconds`** bounds every scan in time. A scan that is still running when an agent's tool call times out is lost; with a time budget it stops by itself and reports what it saw, marked `partial`.

Stale and idle mean that nothing was written, not that something is unneeded: a film or a reference document is written once and read for years.

## Use with an agent

There are two ways in, and they work together.

**As tools, through MCP.** `cleandrive mcp` is a [Model Context Protocol](https://modelcontextprotocol.io) server on stdin and stdout. The agent calls `volumes`, `explain`, `usage`, `dev_scan`, `projects`, `repos`, `plan`, `caches`, `agents`, `virtual`, `toolchains`, `windows`, `duplicates`, `diff`, `trend`, `guard`, `policy`, `compress` and `archive` (the last two as estimates and dry runs) as tools that only read, and needs no shell; `save_report` writes one new report file and `snapshot` adds files to CleanDrive's history folder. `apply`, `restore`, `compress_apply` and `archive_apply` exist only on a server started with `--allow-removal`. A scan that is given no time budget gets 50 seconds. With `--allow`, the server only accepts paths inside the folders you name, whatever the agent asks for. See [docs/mcp.md](docs/mcp.md).

```powershell
cleandrive setup claude --allow D:/work --json            # shows what it would add
cleandrive setup claude --allow D:/work --json --confirm  # adds the server, the skill and the guard hooks
```

`setup` does the same for `codex` and `opencode` (or `all`), backs up every file it changes, and `--remove --confirm` takes it out again. See [docs/setup.md](docs/setup.md).

**As a skill.** [skills/cleandrive/](skills/cleandrive/) is an [Agent Skill](https://agentskills.io) for Claude Code, Codex, OpenCode and other agents that load skills. It tells the agent which command answers which question and how to present the result. It needs the `cleandrive` executable on `PATH`, or the MCP tools above.

```powershell
npx skills add RAJ-IITROORKEE/cleandrive
```

The skill makes every agent:

- run only `cleandrive`, and never delete, move or clean anything;
- pick the command that fits the question, and ask before running `duplicates`, which reads file contents;
- scan only a folder or drive the user named, and ask when they named none;
- give every scan a time budget below its own tool-call limit;
- answer in one fixed format per command, with the same sections and columns every time;
- copy sizes from the report and never calculate them;
- give every row a suggestion that starts with a fixed label: **Remove candidate** (tier 1 leftovers only), **Re-scan**, **Keep**, **Archive candidate**, **Leave alone**, **Look closer**, **Clear with its tool**, **Review**;
- show the command that clears a cache and never run it;
- delete nothing by any means, even when told to, and write out no delete command; a removal plan is shown and the user is asked which items they approve;
- never name a duplicate to remove, and never call a stale file, a cache or a tool folder unneeded;
- say so when a scan was partial, and name the folders it could not read.

Both were run in Claude Code on generated folders. The first runs found two faults in the skill: the agent tried to delete when it was told to, and it scanned a drive nobody had named. Both were corrected and tested again; the account is in the [field test](docs/field-test-2026-12-13.md#fourth-round-a-real-agent-2026-12-14).

## Safety

- **Nothing is ever deleted.** Only `apply`, `restore`, `archive --move-original` and `compress --apply`/`--undo` change anything, only with `--confirm`, only for plan items you approved, and only by moving folders into the Recycle Bin or a holding folder and back. Everything else only reads.
- **Little is written, and only when asked.** `--save FILE` writes the report to a new file, `snapshot` adds new files to its history folder, and `schedule --confirm` creates one scheduled task that runs `snapshot`; none of them replaces an existing file, and `schedule --remove` removes only a task that runs `cleandrive snapshot`.
- **A policy can only make it more careful.** A `.cleandrive.toml` keeps folders out of tier 1, plans and `apply`, or out of the scans; nothing in it can make a folder a removal candidate, and a file that cannot be read stops the scan instead of being skipped.
- **Windows, installed software and tool folders are never judged.** `Windows`, `Program Files`, `ProgramData`, the Recycle Bin, and each user's `AppData` and dot-folders such as `.vscode` or `.cargo` are skipped by `dev scan` and `projects` and left out by `duplicates`. `usage` measures them, marks them `protected`, and never lists their files as stale. `caches` measures the cache and tool folders among them and says who owns each.
- **Only `duplicates` opens files, and only to read them.** The other commands work from folder listings alone.
- **Links are never followed.** Symbolic links, junctions and other reparse points are counted and skipped.
- **Cloud placeholders are left alone.** Files that are not stored on the local disk are counted and neither opened nor sized.
- **Version control is protected.** `dev scan` never enters `.git`, `.svn` or `.hg`.
- **Honest about gaps.** If a folder cannot be read or a limit of entries or time is reached, the report says `partial`, counts what was missed and names up to ten of the folders.
- **The MCP server is the same code.** It opens no network connection, keeps no state, and has no tool that deletes. `apply` and `restore` exist only when it is started with `--allow-removal`. `--allow` limits it to the folders you name.
- **A skill is instructions, not a lock.** The skill tells an agent never to delete and to scan only what you named, and in a test an agent followed the corrected wording. An agent that has a shell can still do what it decides to do. What holds regardless is what the tool itself cannot do: it has no command that removes anything, and a limited MCP server refuses paths outside its folders.
- **Refuses unclear scan roots.** Network and optical drives, device paths, and any folder that is a link or lies below one are refused.

## Status

Version 0.9.0. Tested with 218 automated tests on generated folder trees, run on three real drives, and run in one real coding agent.

| Area | State |
| --- | --- |
| Free space per drive (`volumes`) | Done |
| Development leftovers in a folder or on a whole drive (`dev scan`) | Done. Run on three real NTFS drives on one machine; see the [field test](docs/field-test-2026-12-13.md) |
| Evidence-based tiers | Done, second version. The first was wrong on a system drive, and the field test caught it |
| Fixed report format for agents | Done in the skill, with a worked example |
| The skill and the MCP server run by a real agent | Done in Claude Code, on generated folders: eight runs, two faults found in the skill and corrected. Codex and OpenCode are untested |
| Largest folders and files, stale files, kinds of file (`usage`) | Done. Totals, folder sizes and the largest files matched a separate walk of a whole real drive |
| Exact duplicate files (`duplicates`) | Done. Matched a separate finder on a real 13 GB folder, group for group |
| A time budget for long scans (`--max-seconds`) | Done. A system-drive scan cut off at 10 s returned a usable partial report |
| One row per project (`projects`) | Done. Its totals equal those of `dev scan` on a whole real drive |
| Saved reports and what grew between them (`--save`, `diff`) | Done |
| The commands as MCP tools (`mcp`) | Done. Checked with the official MCP Inspector and used from Claude Code. `--allow` limits the server to the folders you name |
| Known cache locations and tool folders (`caches`) | Done for 36 default locations and every dot-folder in the user profile. Paths of tools that were not installed on the test machine are unverified |
| An exact, read-only removal plan the user can review (`plan`) | Done. Numbered items with size and on-disk identity; removes nothing |
| Releases | A pre-release executable with its SHA-256, built on the author's machine from the tag. Not code-signed; no installer and no `PATH` entry |
| Automatic checks on every push | Prepared, not running. The CI and release workflows are in the repository and are started by hand until GitHub Actions is available for it |
| macOS and Linux | Not started. The Rust code compiles on Windows only |
| Moving approved items out of the way (`apply`, `restore`) | Done. Recycle Bin or holding folder, re-check against the plan, in-use check, log, restore. Tested on generated folders only. Permanent deletion is deliberately absent |
| Uncommitted, unpushed and stashed work in every repository (`repos`) | Done. Read from `.git` without Git; matched `git status` on 101 of 105 real repositories, the rest explained |
| What coding agents keep (`agents`) | Done for 14 agents. On the first machine: 11 agents, 66.9 GB, 31 worktrees |
| WSL and Docker disks (`virtual`) | Done. Docker's own numbers need the engine running |
| Old toolchain, runtime and extension versions (`toolchains`) | Done for 19 families |
| Free space over time (`snapshot`, `trend`, `schedule`) | Done. A scheduled snapshot ran from Task Scheduler without a window |
| A free-space guard for agent hooks (`guard`) | Done. Blocked a shell command in a real Claude Code session; Codex hooks follow the same rules but were not run |
| Policy files (`.cleandrive.toml`, `policy`) | Done: keep, ignore, idle and stale periods, size budgets |
| What Windows keeps (`windows`) | Done, unelevated: what needs administrator rights is marked unknown |
| Windows file compression in place (`compress`) | Done: estimate, apply, undo. Checked against `compact /q` on real files |
| Connecting agents (`setup`) | Done for Claude Code, Codex and OpenCode. Checked with `claude mcp list` and `opencode mcp list`; Codex not installed for a real check |
| Checked ZIP archives of idle projects (`archive`) | Done, with its own DEFLATE and ZIP writer. A 703 MB real archive was extracted byte for byte by Windows' `tar` |
| What one path is (`explain`) | Done |

## Measurements so far

**On real drives.** One machine, three NTFS volumes scanned from the drive root, cache state not controlled. Details, checks and limits are in the [field test](docs/field-test-2026-12-13.md).

| Volume | Entries read | Time, two consecutive runs | Peak memory | Report size |
| --- | ---: | --- | ---: | ---: |
| System drive, 91% used | 174,866 | 1.27 s, 0.58 s | 5.1 MiB | 16.6 KiB |
| External SSD | 808,131 | 7.72 s, 3.32 s | 6.3 MiB | 31.6 KiB |
| Second internal volume | 1,533,578 | 10.19 s, 2.95 s | 7.3 MiB | 29.0 KiB |

The first scan of the day on the largest volume took 20.7 s. Sizes were checked against a separate plain walk for 27 real targets and matched exactly.

The table above is `dev scan`. The two newer commands on the same drives, defaults, one run each:

| Command and volume | Read | Time | Peak memory |
| --- | --- | ---: | ---: |
| `usage`, system drive | 2,935,228 entries | 46.9 s | 23.2 MiB |
| `usage`, external SSD | 822,373 entries | 5.9 s | 5.8 MiB |
| `usage`, second internal volume | 1,608,024 entries | 15.8 s | 5.7 MiB |
| `duplicates`, external SSD, 40 GB read budget | 28.5 GB in 3,313 files | 37.8 s | 16.4 MiB |
| `caches`, one user profile | 1,320,968 entries | 10.9 s | 6.2 MiB |
| `projects`, external SSD | 314 projects | 6.5 s | 8.1 MiB |

`usage` is much slower than `dev scan` on a system drive because it lists the 481,000 folders of Windows, installed software and the user profile, which `dev scan` skips. Eight runs there took between 16 s and 56 s, and the very first was stopped after about three minutes. With `--max-seconds 10` the same scan returned a partial report after 10.6 s.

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
| [docs/volumes.md](docs/volumes.md) | `volumes`: the report and its fields |
| [docs/explain.md](docs/explain.md) | `explain`: what one path is, the facts and the verdict |
| [docs/usage.md](docs/usage.md) | `usage`: options, what is measured, file categories, every report field |
| [docs/dev-scan.md](docs/dev-scan.md) | `dev scan`: options, exit statuses, protected locations, tiers, every report field |
| [docs/projects.md](docs/projects.md) | `projects`: what a project is, every report field |
| [docs/repos.md](docs/repos.md) | `repos`: what is read from `.git`, every report field, how it was checked |
| [docs/plan.md](docs/plan.md) | `plan`: what gets into a plan, what an item records |
| [docs/apply.md](docs/apply.md) | `apply` and `restore`: the checks before a move, the Recycle Bin, the log |
| [docs/caches.md](docs/caches.md) | `caches`: the known locations, tool folders, every report field |
| [docs/agents.md](docs/agents.md) | `agents`: known agents, parts by kind, worktrees |
| [docs/virtual.md](docs/virtual.md) | `virtual`: WSL and Docker disks |
| [docs/toolchains.md](docs/toolchains.md) | `toolchains`: families, in use, older |
| [docs/windows.md](docs/windows.md) | `windows`: what Windows keeps and the tool that clears each |
| [docs/archive.md](docs/archive.md) | `archive`: what is packed, how it is checked, moving the original |
| [docs/compress.md](docs/compress.md) | `compress`: the estimate, applying and undoing Windows file compression |
| [docs/duplicates.md](docs/duplicates.md) | `duplicates`: how files are compared, the read budget, every report field |
| [docs/diff.md](docs/diff.md) | `--save` and `diff`: saved reports and what changed between two of them |
| [docs/history.md](docs/history.md) | `snapshot`, `trend` and `schedule`: free space over time, fill rate, the scheduled task |
| [docs/guard.md](docs/guard.md) | `guard`: thresholds, hook modes, Claude Code and Codex settings |
| [docs/policy.md](docs/policy.md) | `.cleandrive.toml`: keep, ignore, periods, budgets; `cleandrive policy` |
| [docs/setup.md](docs/setup.md) | `setup`: the MCP server, skill and guard hooks for Claude Code, Codex and OpenCode |
| [docs/mcp.md](docs/mcp.md) | `mcp`: setup, the tools, limiting it to folders, protocol details |
| [docs/field-test-2026-12-13.md](docs/field-test-2026-12-13.md) | The runs on real drives: numbers, checks, and what they found wrong |
| [docs/research.md](docs/research.md) | Design research: prior tools, Windows scanning, agent safety |
| [skills/cleandrive/](skills/cleandrive/) | The Agent Skill, its report formats and worked examples |
| [benchmarks/](benchmarks/) | Benchmark harnesses and method |
| [AGENTS.md](AGENTS.md) | Development rules for people and agents working on this repository |

`src/` and `tests/` hold the Rust code and its tests. `cli/`, `docs/legacy/` and `migration/` hold the legacy tool and material kept for history.

## The legacy Node CLI

`cli/` holds the earlier Node.js implementation. It is kept byte for byte as the baseline that the benchmarks compare against, and it is not the product. It includes cleanup commands that delete files; the Rust preview has no equivalent and this project does not recommend running them. It will be removed once the Rust CLI replaces it. Its own `package.json` still carries its original MIT notice and an outdated repository address.

## Contributing

This is an early, single-author project, and the interfaces are not stable yet. Bug reports and design feedback are welcome as [GitHub issues](https://github.com/RAJ-IITROORKEE/cleandrive/issues); please open one before starting a larger change.

Before sending a change, run the same checks the project uses. A [CI workflow](.github/workflows/ci.yml) runs them too, on pull requests and when started by hand:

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
