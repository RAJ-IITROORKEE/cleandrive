# `cleandrive caches`

Read-only. Measures the places where tools are known to keep caches, and every tool folder in your user profile. It never deletes, moves or changes anything, and it has no option that does.

```
cleandrive caches --json [options]
```

It takes no folder: it looks at the default locations for the user who runs it.

| Option | Meaning | Default |
| --- | --- | --- |
| `--json` | Required. The report is one JSON document on stdout. | |
| `--top N` | List only the N largest rows of each list. 0 lists all. | 30 |
| `--save FILE` | Also write the report to `FILE`, for a later [`diff`](diff.md). `FILE` must not exist. | |
| `--as-of SECONDS` | Measure ages from this moment, in seconds since 1970-01-01 UTC, instead of now. Makes a report repeatable. | now |
| `--max-entries N` | The walk stops soon after N directory entries and reports `partial`. | 5,000,000 |
| `--max-seconds N` | The command stops soon after N seconds and reports what it saw, 0 to 86400. See [below](#the-time-budget). | no limit |
| `--workers N` | Threads, 1 to 64. | One per processor, up to 8 |

## Why it exists

[`dev scan`](dev-scan.md) never looks inside `AppData` or the dot-folders of a user profile, because a folder there belongs to a tool and not to a project. That is also where package managers, browsers and coding agents keep most of what they download and record. On the machine this was first run on, those places held more than all development leftovers together; see the [field test](field-test-2026-12-13.md#third-round-caches-projects-and-the-time-budget).

`caches` judges nothing. It measures, says what each location is, and says how its owner clears it.

## What is measured

**Known caches.** 36 default locations, each measured when it exists:

| Kind | Locations |
| --- | --- |
| `cache` | npm (three possible locations), pnpm store and metadata cache, Yarn, Bun, pip, uv, Cargo registry and Git checkouts, Go modules and build cache, Gradle, Maven, NuGet packages and HTTP cache, Hugging Face, browsers downloaded by Playwright and Puppeteer, node-gyp, Electron, and four VS Code folders (network cache, compiled-code cache, downloaded extension packages, logs) |
| `browser-cache` | Chrome, Edge and Brave: `Cache`, `Code Cache`, `GPUCache` and `Service Worker\CacheStorage` of every profile. Firefox: `cache2` of every profile. History, bookmarks, passwords and site data are not part of these folders and are not counted |
| `temporary` | your `Temp` folder, crash dumps, the Windows internet cache, Explorer's thumbnail caches |
| `system` | `Windows\Temp` and downloaded Windows updates |

**Tool folders.** Every folder directly inside your user profile whose name starts with a dot, such as `.codex`, `.claude`, `.cursor`, `.local`, `.vscode` or `.cargo`. About thirty are described by name; the rest are listed as "tool folder". Folders known to hold keys or credentials (`.ssh`, `.aws`, `.azure`, `.kube`, `.gnupg`, and `.config` when it holds Google Cloud credentials) are marked `"sensitive": true`.

Each row also names its largest parts: the five largest folders directly inside it, or for a browser, the cache folders of each profile. That is how a 30 GB agent folder turns into "20 GB of it is `worktrees`".

Only default locations are known. A tool that was set up to keep its cache elsewhere is not found, and the report cannot tell that from a tool that is not installed. Locations are found through `LOCALAPPDATA`, `APPDATA`, `USERPROFILE` and `SystemRoot`. A location that is a link or junction, or lies below one, is refused and counted.

## Report

```json
{"schema":1,"command":"caches","status":"complete",
"user_profile":"C:\\Users\\me","top":2,"as_of_unix":1797172000,"max_entries":5000000,"max_seconds":null,
"totals":{"caches":6,"cache_bytes":18000,"cache_text":"17.6 KB","tool_folders":3,"tool_folder_bytes":12400,"tool_folder_text":"12.1 KB"},
"caches":[
{"id":"cargo-registry","kind":"cache","path":"C:\\Users\\me\\.cargo\\registry","size":6000,"size_text":"5.9 KB","files":1,"idle_days":41,"complete":true,"description":"Cargo registry: downloaded crates and their unpacked sources","clear_with":"no command of its own; the tool fills it again when needed","largest":[{"name":"cache","size":6000,"size_text":"5.9 KB","idle_days":41}]},
{"id":"chrome-cache","kind":"browser-cache","path":"C:\\Users\\me\\AppData\\Local\\Google\\Chrome\\User Data","size":5700,"size_text":"5.6 KB","files":3,"idle_days":0,"complete":true,"description":"Chrome disk caches","clear_with":"the browser's own 'Clear browsing data', cached images and files only","largest":[{"name":"Default\\Cache","size":4000,"size_text":"3.9 KB","idle_days":0},{"name":"Default\\Code Cache","size":1000,"size_text":"1000 B","idle_days":0},{"name":"Profile 1\\Cache","size":700,"size_text":"700 B","idle_days":0}]}
],
"tool_folders":[
{"id":".cargo","kind":"tool-folder","path":"C:\\Users\\me\\.cargo","size":7000,"size_text":"6.8 KB","files":2,"idle_days":41,"complete":true,"description":"Rust: Cargo registry cache and installed programs","sensitive":false,"largest":[{"name":"registry","size":6000,"size_text":"5.9 KB","idle_days":41},{"name":"bin","size":1000,"size_text":"1000 B","idle_days":41}]},
{"id":".codex","kind":"tool-folder","path":"C:\\Users\\me\\.codex","size":5300,"size_text":"5.2 KB","files":2,"idle_days":0,"complete":true,"description":"Codex coding agent: its data folder","sensitive":false,"largest":[{"name":"sessions","size":5000,"size_text":"4.9 KB","idle_days":0},{"name":"log","size":300,"size_text":"300 B","idle_days":0}]}
],
"omitted":{"caches":4,"cache_bytes":6300,"cache_text":"6.2 KB","tool_folders":1,"tool_folder_bytes":100,"tool_folder_text":"100 B"},
"known_locations":{"checked":36,"not_found":30,"refused":0,"unmeasured":0},
"visited":{"directories":31,"entries":44},
"pruned":{"links":0,"not_local":0},
"errors":{"access_denied":0,"disappeared":0,"other":0,"unrepresentable_paths":0,"unvisited_directories":0},
"error_samples":[],
"entry_limit_reached":false,"time_limit_reached":false,
"note":"Only default locations are known; ..."}
```

| Member | Meaning |
| --- | --- |
| `status` | `complete`, or `partial` when something in `errors` is not zero, a location was left unmeasured, or a limit was reached. `Windows\Temp` often cannot be read in full without administrator rights, so `partial` is common. |
| `user_profile` | The profile that was looked at, or `null` when `USERPROFILE` is not set. |
| `totals` | Over all rows, listed or not: `caches`, `cache_bytes`, `cache_text`, `tool_folders`, `tool_folder_bytes`, `tool_folder_text`. |
| `caches[]` | Known caches that exist, largest first: `id`, `kind`, `path`, `size`, `size_text`, `files`, `idle_days`, `complete`, `description`, `clear_with`, `largest[]`. |
| `tool_folders[]` | Every dot-folder in the profile, largest first. Same members, with `sensitive` in place of `clear_with`. |
| `largest[]` | Up to five parts of the row, largest first: `name`, `size`, `size_text`, `idle_days`. |
| `omitted` | What `top` left out of the two lists. |
| `known_locations` | `checked`: how many cache locations are known. `not_found`: do not exist here. `refused`: exist but are, or lie below, a link. `unmeasured`: skipped because a limit was reached first. |
| `visited`, `pruned`, `errors`, `error_samples[]` | As in [`usage`](usage.md#report). |
| `entry_limit_reached`, `time_limit_reached` | Which limit, if any, cut the measuring short. |

`idle_days` is whole days since the newest write anywhere inside the row. `complete: false` means part of the row could not be read, so its `size` is a lower bound.

**The two totals must not be added.** A known cache that lies inside a tool folder, such as `.cargo\registry` inside `.cargo`, is counted in both lists.

## What the report cannot show

- **Whether clearing a cache is worth it.** A cache exists to save time and downloads. Clearing one frees space now and costs a download later; a cache that is written every day fills up again.
- **What a tool folder holds.** It can hold settings, sign-in data, conversation history, and work that exists nowhere else, such as the working copies an agent made of your projects. The report names the largest parts and leaves the judgement to you.
- **Other users.** Only the profile of the user who runs the command is looked at.

`clear_with` names the owner's own way of clearing a cache. CleanDrive does not run it.

## The time budget

A scan that is still running when the caller gives up is lost entirely. `--max-seconds N` makes the command stop by itself: it finishes the folder it is listing, reads nothing further, and writes a normal report with `"status":"partial"` and `"time_limit_reached":true`. Whatever was not read is counted in `errors.unvisited_directories`. Set N a little below the time limit of whatever started the command; an agent's tool call often has one of 60 or 120 seconds.
