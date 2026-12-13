# `cleandrive projects`

Read-only. Lists every project below a folder with its size, how much of it is leftovers, how long it has been idle, and its version control. It never deletes, moves or changes anything, and it has no option that does.

```
cleandrive projects <folder> --json [options]
```

`<folder>` may be a folder or a drive root such as `D:\`. Write it with forward slashes (`D:/`, `"C:/work/projects"`); the reason is in [dev-scan.md](dev-scan.md).

| Option | Meaning | Default |
| --- | --- | --- |
| `--json` | Required. The report is one JSON document on stdout. | |
| `--top N` | List only the N projects with the most leftovers; the rest are summed in `omitted`. 0 lists all. | 50 |
| `--inactive-days N` | Days without a file write before a project counts as idle, 1 to 36500. | 30 |
| `--depth N` | Folder levels searched below `<folder>`, 0 to 64. | 64 |
| `--save FILE` | Also write the report to `FILE`, for a later [`diff`](diff.md). `FILE` must not exist. | |
| `--as-of SECONDS` | Measure ages from this moment, in seconds since 1970-01-01 UTC, instead of now. Makes a report repeatable. | now |
| `--max-entries N` | The walk stops soon after N directory entries and reports `partial`. | 5,000,000 |
| `--max-seconds N` | The command stops soon after N seconds and reports what it saw, 0 to 86400. See [below](#the-time-budget). | no limit |
| `--workers N` | Threads, 1 to 64. | One per processor, up to 8 |

Exit statuses and the folders that are refused are the same as for [`dev scan`](dev-scan.md#exit-status).

## What a project is

- A folder that holds its own version-control entry (`.git`, `.svn` or `.hg`) is a project, and everything below it belongs to it. A repository with many packages is one row.
- Outside any repository, the outermost folder that holds a manifest (`package.json`, `Cargo.toml`, `pyproject.toml` and the others listed in [dev-scan.md](dev-scan.md#tiers)) is a project.
- A repository nested inside another project, such as a submodule or a worktree, is a row of its own.

The walk is the one `dev scan` does, with the same protected locations and the same rules for leftovers. `projects` only groups the result differently, and the two always agree: the leftovers of all projects plus `outside_projects` equal the totals of `dev scan` for the same folder and moment.

## Report

```json
{"schema":1,"command":"projects","status":"complete",
"root":"C:\\work","max_depth":64,"max_entries":5000000,"max_seconds":null,"inactive_days":30,"as_of_unix":1797172000,"top":50,
"totals":{"projects":3,"bytes":10440,"bytes_text":"10.2 KB","leftover_targets":3,"leftover_bytes":7800,"leftover_text":"7.6 KB","tier1_targets":1,"tier1_bytes":2000,"tier1_text":"2.0 KB"},
"projects":[
{"path":"C:\\work\\shop","size":6830,"size_text":"6.7 KB","files":4,"leftover_targets":2,"leftover_bytes":5800,"leftover_text":"5.7 KB","leftover_percent":84,"tier1_targets":0,"tier1_bytes":0,"tier1_text":"0 B","idle_days":0,"state":"active","version_control":".git","manifests":["package.json"],"complete":true},
{"path":"C:\\work\\mono","size":2960,"size_text":"2.9 KB","files":6,"leftover_targets":1,"leftover_bytes":2000,"leftover_text":"2.0 KB","leftover_percent":67,"tier1_targets":1,"tier1_bytes":2000,"tier1_text":"2.0 KB","idle_days":100,"state":"idle","version_control":".git","manifests":[],"complete":true},
{"path":"C:\\work\\notes","size":650,"size_text":"650 B","files":2,"leftover_targets":0,"leftover_bytes":0,"leftover_text":"0 B","leftover_percent":0,"tier1_targets":0,"tier1_bytes":0,"tier1_text":"0 B","idle_days":100,"state":"idle","version_control":null,"manifests":["Cargo.toml"],"complete":true}
],
"omitted":{"projects":0,"bytes":0,"bytes_text":"0 B","leftover_bytes":0,"leftover_text":"0 B"},
"outside_projects":{"leftover_targets":1,"leftover_bytes":700,"leftover_text":"700 B"},
"visited":{"directories":18,"entries":31},
"pruned":{"links":0,"not_local":0,"version_control":2,"protected":0,"beyond_depth":0},
"errors":{"access_denied":0,"disappeared":0,"other":0,"unrepresentable_paths":0,"unvisited_directories":0},
"error_samples":[],
"entry_limit_reached":false,"time_limit_reached":false,
"note":"A project is a folder with its own version-control entry, ..."}
```

| Member | Meaning |
| --- | --- |
| `status` | `complete`, or `partial` when something in `errors` is not zero, a project is incomplete, or a limit was reached. |
| `totals` | Over all projects, listed or not: `projects`, `bytes`, `bytes_text`, the leftovers (`leftover_targets`, `leftover_bytes`, `leftover_text`) and the tier 1 part of them (`tier1_targets`, `tier1_bytes`, `tier1_text`). |
| `projects[]` | Most leftovers first, then the larger project; at most `top`. |
| `size`, `size_text`, `files` | Everything seen in the project, leftovers included. The version-control folder itself is never entered and is not part of the size. |
| `leftover_targets`, `leftover_bytes`, `leftover_text` | The folders `dev scan` would report inside the project, and their size. |
| `leftover_percent` | Whole-number share of `size` that is leftovers. |
| `tier1_targets`, `tier1_bytes`, `tier1_text` | The leftovers that are tier 1: regenerable, version-controlled, idle and fully read. |
| `idle_days` | Whole days since the newest file write anywhere in the project. `null` when no file was seen. |
| `state` | `active` when `idle_days` is below `inactive_days`, otherwise `idle`; `unknown` when no file was seen. |
| `version_control` | `.git`, `.svn` or `.hg` when the project folder holds one; `above` when a folder above it does; `null` when it is not under version control. |
| `manifests[]` | The manifests found directly in the project folder. |
| `complete` | False when part of the project could not be read; its numbers are then lower bounds. |
| `omitted` | What `top` left out. |
| `outside_projects` | Leftovers that lie in no project: `leftover_targets`, `leftover_bytes`, `leftover_text`. `dev scan` lists them. |
| `visited`, `pruned`, `errors`, `error_samples[]`, `entry_limit_reached`, `time_limit_reached` | As in [`dev scan`](dev-scan.md#report). |

## What the report cannot show

- **Whether the work is committed or pushed.** `version_control` says that a repository is there. It says nothing about uncommitted changes, unpushed commits or stashes. Check with the version-control tool before treating a project as backed up.
- **Whether an idle project is abandoned.** Idle means no file was written. A project that is only read, run or served looks idle, and a copied folder keeps its old dates.
- **The size of the history.** The `.git` folder is not entered. [`usage`](usage.md) measures it.

## The time budget

A scan that is still running when the caller gives up is lost entirely. `--max-seconds N` makes the command stop by itself: it finishes the folder it is listing, reads nothing further, and writes a normal report with `"status":"partial"` and `"time_limit_reached":true`. Whatever was not read is counted in `errors.unvisited_directories`. Set N a little below the time limit of whatever started the command; an agent's tool call often has one of 60 or 120 seconds.
