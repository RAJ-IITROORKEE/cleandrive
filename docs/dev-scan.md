# `cleandrive dev scan`

Read-only. Finds development leftovers below one folder by folder name, measures them, and gives each one a tier based on evidence. It never deletes, moves or changes anything, and it has no option that does.

```
cleandrive dev scan <folder> --json [options]
```

`<folder>` may be a projects folder or a drive root such as `D:\`. Forward slashes are accepted, so `D:/` and `"C:/work/projects"` work in every shell and are the safest way to write a path. With backslashes, `"D:\"` breaks in `cmd` because the closing backslash swallows the quote, and an unquoted `D:\` breaks in `bash` because the backslash escapes the space after it.

| Option | Meaning | Default |
| --- | --- | --- |
| `--json` | Required. The report is one JSON document on stdout. | |
| `--depth N` | Folder levels searched below `<folder>`, 0 to 64. With 0 only the folders directly inside `<folder>` are looked at. | 64 |
| `--top N` | List only the N largest targets of each tier. The rest are summed in `omitted` and `by_rule`. 0 lists all. | 50 |
| `--inactive-days N` | Days without a file write before a project counts as idle, 1 to 36500. | 30 |
| `--save FILE` | Also write the report to `FILE`, for a later [`diff`](diff.md). `FILE` must not exist. | |
| `--as-of SECONDS` | Measure ages from this moment, in seconds since 1970-01-01 UTC, instead of now. Makes a report repeatable. | now |
| `--max-entries N` | The walk stops soon after N directory entries and reports `partial`. | 5,000,000 |
| `--max-seconds N` | The command stops soon after N seconds and reports what it saw, 0 to 86400. See [below](#the-time-budget). | no limit |
| `--workers N` | Threads, 1 to 64. | One per processor, up to 8 |
| `--` | The next argument is the folder even if it starts with `-`. | |

## Exit status

| Status | Meaning |
| --- | --- |
| 0 | A report was written. Read its `status`: `complete` or `partial`. |
| 1 | The report could not be written to stdout. |
| 2 | The arguments are not valid. stdout is empty. |
| 3 | The folder was refused. stdout is empty. |

A folder is refused when it:

- is missing or is not a folder;
- is a link or junction, or lies below one;
- is not stored on the local disk;
- is on a network or optical drive, or on a drive letter that is not in use;
- is written as a network share, a device path, a `\\?\` path, a drive-relative `C:name` or an alternate data stream;
- is, or lies inside, a protected location (see below).

Diagnostics go to stderr and never repeat the argument.

## What is scanned

- Every folder is listed once. Sizes, attributes and last-write times come from the listing; no file is opened.
- Links, junctions and every other reparse point are counted in `pruned.links` and never followed, including one whose name matches a rule.
- Files and folders that are not stored locally, such as cloud placeholders, are counted in `pruned.not_local` and neither entered nor sized.
- `.git`, `.svn` and `.hg` folders are counted in `pruned.version_control` and never entered.
- Protected locations are counted in `pruned.protected` and never entered.
- A folder whose name matches a rule becomes a target. Everything below it is added up, to any depth, and nothing inside it is matched again.
- Exact rule names are case-sensitive. A file with a rule's name is not a target.

## Protected locations

A `node_modules` or `bin` folder inside an installed program is part of that program, not a leftover. These locations are therefore never searched, and a scan that starts inside one is refused:

- at the top of any drive: `Windows`, `Windows.old`, `Program Files`, `Program Files (x86)`, `ProgramData`, `$Recycle.Bin`, `System Volume Information`, `Recovery`, `PerfLogs`, `MSOCache`, `Config.Msi`, `$WinREAgent`, `$Windows.~BT`, `$Windows.~WS`;
- directly inside a user profile (`<drive>:\Users\<name>\`): `AppData`, and every folder whose name starts with a dot, such as `.vscode` (editor extensions), `.cargo` and `.rustup` (a toolchain), `.codex` and `.claude` (agent data), `.local` and `.cache` (tool state);
- any folder marked both hidden and system, which is how Windows marks its own folders.

The names are compared without regard to letter case and only count in these places. A folder called `Windows` deeper in a tree is an ordinary folder, and so is a dot-folder inside a project.

Tools installed elsewhere, for example in a folder of their own at the top of a drive, are not recognised by location. Their folders can still be matched by name, but the version-control rule below keeps them out of tier 1.

## Tiers

Each target gets `tier` 1 or 2, a `why` list, and the evidence behind it. A tier is a review priority. It is not permission to delete.

**Tier 1** needs all four:

1. **Regenerable by evidence.** The rule's category is `cache`, or it is `dependencies` or `build-output` and a matching manifest sits in the same folder as the target.
2. **Under version control.** The folder that holds the target, or a folder above it up to the drive root, contains a `.git`, `.svn` or `.hg` entry. A `.git` file counts, as in a Git worktree or submodule. This is what tells a developer's project from an installed tool or an editor extension, which also have a manifest beside their `node_modules`.
3. **Idle.** No file in the target's project was written during the last `--inactive-days` days. The project is the folder that holds the target and everything below it, inside targets included.
4. **Fully read.** The target and the whole project were read without an error, a depth limit or the entry limit cutting anything off.

`why` is then `["regenerable","version-controlled","idle"]`.

**Tier 2** is everything else. `why` lists what kept the target out of tier 1:

| Code | Meaning |
| --- | --- |
| `review-rule` | The rule's category is `review`; the name alone says too little. |
| `no-manifest` | No matching manifest beside a `dependencies` or `build-output` target. |
| `not-version-controlled` | No `.git`, `.svn` or `.hg` in the project folder or above it. Often an installed tool, an extension or a loose folder. |
| `active` | A file in the project was written within the idle period. |
| `unknown-age` | No file was seen anywhere in the project, so its age is unknown. |
| `incomplete-evidence` | Part of the target or the project was not read. |
| `kept-by-policy` | A `.cleandrive.toml` keeps it ([policy.md](policy.md)). |
| `policy-unreadable` | A `.cleandrive.toml` above it cannot be read, so it is kept. |

Manifests that count, compared without regard to letter case:

| Target | Manifest in the same folder |
| --- | --- |
| `node_modules`, `.next`, `.nuxt`, `.svelte-kit`, `.output`, `.angular` | `package.json` |
| `bower_components` | `bower.json` |
| `.venv`, `venv` | `pyproject.toml`, `requirements.txt`, `Pipfile`, `setup.py` |
| `vendor` | `go.mod`, `composer.json`, `Gemfile` |
| `Pods` | `Podfile` |
| `target` | `Cargo.toml`, `pom.xml`, `build.gradle`, `build.gradle.kts` |
| `obj` | `*.csproj`, `*.fsproj`, `*.vbproj`, `*.sln` |
| `DerivedData` | `Package.swift`, `Podfile` |
| `dist`, `build`, `out`, `output` | Any of the above, or `CMakeLists.txt`, `Makefile` |

What the evidence does not show:

- **Idle is not unused.** Only file writes are seen. A project that is run or read but never written looks idle.
- **Times can mislead.** A copied folder keeps its old write times, so a project copied yesterday can look idle for years.
- **Activity is judged downwards.** A recent write counts for the folder that holds it and the projects above it, not for sibling folders. A folder counts as a project when it holds a manifest or a version-control entry of its own; a plain folder that only holds several projects is not made active by one of them. Sources kept outside the folder that holds the target are not seen.
- **A manifest is not a guarantee.** It shows what the folder was probably built from. It does not show that the packages are still available or that the build still works.
- **Version-control history is not read.** `.git` is never entered. Its presence is evidence that the folder is someone's project, not that the work is committed or pushed.
- **A cloned tool looks like a project.** A tool you installed by cloning its repository is under version control, so its idle caches and build output can reach tier 1.

## Report

One top-level member per line, one target per line.

| Member | Meaning |
| --- | --- |
| `schema` | 1 |
| `status` | `complete`: every folder within the depth limit was read and every target fully measured. `partial`: something in `errors` is not zero, a target is incomplete, or the entry limit or the time budget was reached. Totals then describe only what was seen. |
| `root`, `max_depth`, `max_entries`, `max_seconds` | The absolute folder and the limits used. `max_seconds` is `null` when no time budget was set. |
| `inactive_days`, `as_of_unix` | The idle period and the moment ages were measured from. |
| `top` | The per-tier listing limit that was used. 0 means no limit. |
| `totals` | `targets`, `logical_bytes`, `files`, and the same split by tier: `tier1_targets`, `tier1_bytes`, `tier2_targets`, `tier2_bytes`. Each byte count has a text twin: `logical_text`, `tier1_text`, `tier2_text`. |
| `targets[]` | `path` (absolute), `size` (logical bytes of the files seen), `size_text`, `files`, `rule`, `tier`, `why`, `idle_days` (whole days since the newest write in the project, or `null`), `manifest` (the manifest found, or `null`), `complete`. Tier 1 first, then tier 2; within a tier largest first, equal sizes in path order. At most `top` per tier. |
| `omitted` | What `top` left out of `targets`: `tier1_targets`, `tier1_bytes`, `tier1_text`, `tier2_targets`, `tier2_bytes`, `tier2_text`. |
| `by_rule` | For every rule that matched, counting all targets whether listed or not: `targets`, `bytes`, `bytes_text`, `tier1_targets`, `tier1_bytes`, `tier1_text`, and the rule's `category` (`dependencies`, `build-output`, `cache`, `review`), `description` and `regenerate`. |
| `tiers` | One sentence for each tier. |
| `visited` | `directories` listed and `entries` seen. |
| `pruned` | Deliberately not entered: `links`, `not_local`, `version_control`, `protected`, `beyond_depth`. These do not make a report partial. |
| `errors` | `access_denied`, `disappeared`, `other`, `unrepresentable_paths` (a target path that is not valid Unicode is left out and counted here), `unvisited_directories` (left unread after the entry limit or the time budget). |
| `error_samples[]` | Up to ten folders that failed, each with `path` and `error` (`access_denied`, `disappeared`, `other`). The ten that sort first by path, so the choice is repeatable. The counts in `errors` are always complete. |
| `entry_limit_reached` | True when `--max-entries` stopped the scan. |
| `time_limit_reached` | True when `--max-seconds` stopped the scan. |
| `caution` | A reminder of what a tier and a size do and do not mean. |

`size` is a logical size: a hard-linked file counts once per name, and compressed or sparse files count at full length. It is not the space that removing the target would free.

Every member ending in `_text` is the byte count beside it written for people, with one decimal and the 1024-based units that Windows Explorer shows: `512 B`, `9.5 KB`, `364.5 MB`, `9.6 GB`. A reader that builds a table should copy the text and leave the arithmetic to the tool.

## The time budget

A scan that is still running when the caller gives up is lost entirely. `--max-seconds N` makes the command stop by itself: it finishes the folder it is listing, reads nothing further, and writes a normal report with `"status":"partial"` and `"time_limit_reached":true`. Whatever was not read is counted in `errors.unvisited_directories`. Set N a little below the time limit of whatever started the command; an agent's tool call often has one of 60 or 120 seconds.

A target that was found but not measured in time is listed with `complete: false` and is tier 2 with `incomplete-evidence`.

## Differences from the legacy Node `dev scan`

The target paths and sizes are identical on the benchmark fixtures. These behaviours changed on purpose:

1. `--json` is required; there is no Markdown report and no suggested cleanup command.
2. The report has no `groups`, `id`, `desc`, `regen` or `removeSelf`. Rule details appear once in `by_rule` instead of in every target.
3. `tier` means something else. The legacy tier came from the folder name alone. Here it comes from the evidence above, so a `node_modules` folder in an active project is tier 2.
4. The default depth is 64, not 8, and `--depth 0` means 0. The legacy CLI silently treated 0 as 8. On a real drive a depth of 8 from the root missed over a thousand deeper targets.
5. Only the 50 largest targets of each tier are listed by default. `--top 0` lists all, as the legacy CLI did.
6. A folder is reported once. The legacy CLI listed it twice when two patterns matched its name.
7. Links and placeholders are never followed or sized, and are counted.
8. Protected locations are never searched.
9. A folder that cannot be read makes the report `partial`. The legacy CLI reported such a folder as 0 bytes.
10. A refused folder exits 3, and network, device and drive-relative paths are refused.
11. Targets are ordered by tier, then size, then path.
