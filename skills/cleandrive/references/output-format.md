# The reports an agent must produce

Complete examples of the formats required by [SKILL.md](../SKILL.md): first a leftovers report, then a [usage report](#usage-report-example), a [duplicates report](#duplicates-report-example), a [projects report](#projects-report-example), a [removal plan](#removal-plan-example), a [caches report](#caches-report-example) and a [changes report](#changes-report-example).

The leftovers report is first. It was produced from a real run of `cleandrive volumes --json` and `cleandrive dev scan <folder> --json` on a small generated tree; only the drive table and the folder name were replaced with made-up ones.

Things to notice:

- Every size is copied from a `..._text` field of the JSON. None was calculated.
- Every row has a suggestion, and every suggestion starts with one of the six labels.
- **Remove candidate** appears only in the tier 1 table.
- `old-shop-backup` is 500 days old and sits beside an active project; it keeps its own age and gets **Archive candidate**.
- `tools\portable-editor\node_modules` has a `package.json` beside it and is 400 days old, but it is not in a version-controlled project, so it is tier 2 and gets **Leave alone**.

---

# CleanDrive report: `C:\work\projects`

Read-only scan. Nothing was deleted or changed.

## 1. Drives

| Drive | Kind | Size | Available | Used | Low space |
| --- | --- | --- | --- | --- | --- |
| `C:\` | fixed | 475.8 GB | 18.2 GB | 96 % | yes |
| `D:\` | fixed | 931.5 GB | 640.1 GB | 31 % | no |
| `E:\` | removable | - | - | - | - |

## 2. Scan summary

| Item | Value |
| --- | --- |
| Scanned | `C:\work\projects` |
| Status | complete |
| Read | 48 entries in 27 folders |
| Leftover folders found | 9, 47.8 MB |
| Tier 1, lowest risk | 4 folders, 20.8 MB |
| Tier 2, needs review | 5 folders, 27.1 MB |
| Idle period | 30 days |

## 3. Tier 1: regenerable, version-controlled and idle

| # | Folder | Size | What it is | Idle | Evidence | Comes back with | Suggestion |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | `ml-notebooks\.venv` | 11.5 MB | Python virtualenv | 340 days | manifest `requirements.txt`; under version control | `python -m venv .venv && pip install -r requirements.txt` | **Remove candidate**: restore with `python -m venv .venv && pip install -r requirements.txt` |
| 2 | `old-shop\node_modules` | 8.4 MB | Node.js dependencies | 212 days | manifest `package.json`; under version control | `npm/pnpm/yarn install` | **Remove candidate**: restore with `npm/pnpm/yarn install` |
| 3 | `old-shop\dist` | 900.0 KB | Compiler/bundler output | 212 days | manifest `package.json`; under version control | `build command` | **Remove candidate**: restore with `build command` |
| 4 | `ml-notebooks\__pycache__` | 40.0 KB | Python bytecode cache | 340 days | cache, needs none; under version control | `auto on next run` | **Remove candidate**: restore with `auto on next run` |

## 4. Tier 2: needs your review

| # | Folder | Size | What it is | Idle | Why it is tier 2 | Suggestion |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | `new-site\node_modules` | 9.8 MB | Node.js dependencies | 2 days | the project was written to recently | **Keep**: project written to 2 days ago |
| 2 | `old-shop-backup` | 7.4 MB | Possible stale deploy/backup clone - verify first | 500 days | the folder name alone says too little; not inside a version-controlled project | **Archive candidate**: looks like an old copy; compress it into an archive if you still want it |
| 3 | `new-site\.next` | 5.2 MB | Next.js build output | 2 days | the project was written to recently | **Keep**: project written to 2 days ago |
| 4 | `tools\portable-editor\node_modules` | 4.7 MB | Node.js dependencies | 400 days | not inside a version-controlled project | **Leave alone**: may belong to an installed tool; touch only if you know it is yours |
| 5 | `api\bin` | 2.0 KB | .NET output OR hand-written scripts - verify first | 120 days | the folder name alone says too little | **Review**: may hold hand-written files or the only copy of something |

## 5. By kind

| Kind | Folders | Total size | Of which tier 1 | What it is |
| --- | --- | --- | --- | --- |
| `node_modules` | 3 | 22.9 MB | 1 folders, 8.4 MB | Node.js dependencies |
| `.venv` | 1 | 11.5 MB | 1 folders, 11.5 MB | Python virtualenv |
| `stale-clone` | 1 | 7.4 MB | 0 folders, 0 B | Possible stale deploy/backup clone - verify first |
| `.next` | 1 | 5.2 MB | 0 folders, 0 B | Next.js build output |
| `dist` | 1 | 900.0 KB | 1 folders, 900.0 KB | Compiler/bundler output |
| `__pycache__` | 1 | 40.0 KB | 1 folders, 40.0 KB | Python bytecode cache |
| `bin` | 1 | 2.0 KB | 0 folders, 0 B | .NET output OR hand-written scripts - verify first |

## 6. Not listed, skipped or unreadable

| Item | Count | Note |
| --- | --- | --- |
| Tier 1 folders not listed above | 0 | 0 B; rerun with `--top 0` to list all |
| Tier 2 folders not listed above | 0 | 0 B |
| Protected locations not searched | 0 | Windows, installed software, tool folders |
| Version-control folders not entered | 4 | `.git`, `.svn`, `.hg` |
| Links not followed | 0 | |
| Cloud-only files not read | 0 | |
| Folders that could not be read | 0 |  |

## 7. Insights

- The largest kind is `node_modules`: 3 folders, 22.9 MB of 47.8 MB found.
- Tier 1 is 20.8 MB in 4 folders; tier 2 is 27.1 MB in 5 folders.
- Among the tier 2 folders listed, the most common reason is that the project was written to recently (2 of 5).
- Low on space: `C:\`.
- Idle means no file was written, not that a project is unused, and a copied folder keeps its old dates.

## 8. What you can do next

- Nothing was deleted or changed, and this skill will not delete anything.
- Review the tier 1 list; those are the lowest-risk candidates, and each row says how the folder comes back.
- To see how the picture changes, rerun with another idle period, for example `--inactive-days 14` (now 30).

Which would you like to look at next: the tier 1 list in detail, another idle period, or another folder or drive?

---

# Usage report example

Produced from a real run of `cleandrive usage <folder> --json --top 6 --folder-depth 1` on the same generated tree. The drive table is the same as above and is not repeated here; a real report repeats it.

Things to notice:

- Every unprotected folder gets **Look closer** with the command to run next.
- A file written two days ago gets **Keep**, even though it is among the largest.
- The stale archive gets **Review**; nothing here is of a kind that gets **Archive candidate**.
- No row says a file is unneeded. Stale only means not written.

# CleanDrive usage report: `C:\work\projects`

Read-only scan. Nothing was deleted or changed.

## 2. Scan summary

| Item | Value |
| --- | --- |
| Scanned | `C:\work\projects` |
| Status | complete |
| Read | 48 entries in 31 folders |
| Total size | 18 files, 47.9 MB |
| Stale period | 180 days |
| Stale files | 12 files, 32.9 MB |

## 3. Largest folders

| # | Folder | Size | Share | Files | Level | Last written | Suggestion |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | `new-site` | 15.0 MB | 31 % | 4 | 1 | 2 days ago | **Look closer**: holds a project; run `dev scan` on it |
| 2 | `ml-notebooks` | 11.5 MB | 24 % | 4 | 1 | 340 days ago | **Look closer**: holds a project; run `dev scan` on it |
| 3 | `old-shop` | 9.3 MB | 19 % | 5 | 1 | 212 days ago | **Look closer**: holds a project; run `dev scan` on it |
| 4 | `old-shop-backup` | 7.4 MB | 15 % | 1 | 1 | 500 days ago | **Look closer**: one archive; see the stale files below |
| 5 | `tools` | 4.7 MB | 9 % | 2 | 1 | 400 days ago | **Look closer**: run `usage` on it for more detail |
| 6 | `api` | 8.0 KB | 0 % | 2 | 1 | 120 days ago | **Look closer**: holds a project; run `dev scan` on it |

## 4. Largest files

| # | File | Size | Kind | Last written | Suggestion |
| --- | --- | --- | --- | --- | --- |
| 1 | `ml-notebooks\.venv\Lib\site-packages\numpy\core.pyd` | 11.5 MB | program | 340 days ago | **Review**: part of a Python environment; `dev scan` judges the whole `.venv` |
| 2 | `new-site\node_modules\next\dist\server.js` | 9.8 MB | code | 2 days ago | **Keep**: written 2 days ago |
| 3 | `old-shop-backup\site.zip` | 7.4 MB | archive | 500 days ago | **Review**: an old archive; check whether its content still exists elsewhere |
| 4 | `old-shop\node_modules\react\index.js` | 6.3 MB | code | 212 days ago | **Review**: part of `node_modules`; `dev scan` judges the whole folder |
| 5 | `new-site\.next\cache\webpack.pack` | 5.2 MB | other | 2 days ago | **Keep**: written 2 days ago |
| 6 | `tools\portable-editor\node_modules\electron\index.js` | 4.7 MB | code | 400 days ago | **Review**: belongs to a tool's `node_modules`; check whether the tool is still used |

## 5. Stale files

| # | File | Size | Kind | Last written | Suggestion |
| --- | --- | --- | --- | --- | --- |
| 1 | `ml-notebooks\.venv\Lib\site-packages\numpy\core.pyd` | 11.5 MB | program | 340 days ago | **Review**: part of a Python environment; `dev scan` judges the whole `.venv` |
| 2 | `old-shop-backup\site.zip` | 7.4 MB | archive | 500 days ago | **Review**: an old archive; check whether its content still exists elsewhere |
| 3 | `old-shop\node_modules\react\index.js` | 6.3 MB | code | 212 days ago | **Review**: part of `node_modules`; `dev scan` judges the whole folder |
| 4 | `tools\portable-editor\node_modules\electron\index.js` | 4.7 MB | code | 400 days ago | **Review**: belongs to a tool's `node_modules`; check whether the tool is still used |
| 5 | `old-shop\node_modules\lodash\lodash.js` | 2.1 MB | code | 212 days ago | **Review**: part of `node_modules`; `dev scan` judges the whole folder |
| 6 | `old-shop\dist\bundle.js` | 900.0 KB | code | 212 days ago | **Review**: build output; `dev scan` judges the whole `dist` |

## 6. By kind of file

| Kind | Files | Total size | Of which stale |
| --- | --- | --- | --- |
| code | 13 | 23.8 MB | 8 files, 14.0 MB |
| program | 1 | 11.5 MB | 1 files, 11.5 MB |
| archive | 1 | 7.4 MB | 1 files, 7.4 MB |
| other | 2 | 5.2 MB | 1 files, 40.0 KB |
| document | 1 | 200 B | 1 files, 200 B |

## 7. Skipped or unreadable

| Item | Count | Note |
| --- | --- | --- |
| Protected locations, measured for size only | 0 | Windows, installed software, tool folders |
| Links not followed | 0 | |
| Cloud-only files not read | 0 | |
| Folders that could not be read | 0 | |

## 8. Insights and what you can do next

- The largest folder is `new-site`, 15.0 MB, 31 % of the 47.9 MB seen.
- Code files take the most space: 13 files, 23.8 MB. Most of it sits in dependency folders.
- 12 of 18 files, 32.9 MB, were not written for 180 days. Stale means not written, not unused.
- Nothing was deleted or changed, and this skill will not delete anything.
- Nearly everything large here is inside a project's dependency or build folder, so a `dev scan` of this folder is the next useful step.

Shall I run `dev scan` on `C:\work\projects`, look closer at one folder, or check for duplicate files?

---

# Duplicates report example

Produced from a real run of `cleandrive duplicates <folder> --json` on a small generated tree; the folder name was replaced with a made-up one. The drive table is again left out here.

Things to notice:

- Every suggestion starts with **Review** and none names a copy to remove.
- The suggestions only point out what the paths and ages show.

# CleanDrive duplicates report: `D:\data`

Read-only scan. Nothing was deleted or changed.

## 2. Scan summary

| Item | Value |
| --- | --- |
| Scanned | `D:\data` |
| Status | complete |
| Compared | 6 files of 1.0 MB or more, 15.2 MB |
| Read in full | 5 files, 13.2 MB |
| Groups of identical files | 2 |
| Space held by extra copies | 3 copies, 8.1 MB |
| Not verified | 0 sets, 0 B |

## 3. Groups of identical files

| # | One copy | Copies | Extra space | Files, with days since last write | Suggestion |
| --- | --- | --- | --- | --- | --- |
| 1 | 3.1 MB | 3 | 6.1 MB | `backup\setup-1.2.exe` (300 days)<br>`downloads\setup-1.2 (1).exe` (419 days)<br>`downloads\setup-1.2.exe` (420 days) | **Review**: the same bytes in three places; two of them sit side by side in `downloads`. The report cannot tell which one you use |
| 2 | 2.0 MB | 2 | 2.0 MB | `phone-backup\trip.mp4` (35 days)<br>`photos\trip.mp4` (800 days) | **Review**: the same video in a backup folder and in `photos`; a backup is often a copy on purpose |

## 4. Not listed, skipped or unreadable

| Item | Count | Note |
| --- | --- | --- |
| Groups not listed above | 0 | 0 B; rerun with `--top 0` to list all |
| Sets not verified | 0 | 0 B more to read; rerun with a larger `--max-read-mb` |
| Extra names of one file (hard links) | 0 | they share their storage and waste nothing |
| Files that changed while being read | 0 | |
| Protected locations left out | 0 | Windows, installed software, tool folders |
| Links not followed | 0 | |
| Folders or files that could not be read | 0 | |

## 5. Insights and what you can do next

- 2 groups of identical files hold 8.1 MB in 3 extra copies.
- The largest group is a 3.1 MB file that exists three times.
- Nothing was deleted or changed. Which copy to keep is your decision; the report cannot see which one is in use.

Would you like the same check on another folder, or with smaller files included (`--min-size-kb`)?

---

# Projects report example

Produced from a real run of `cleandrive projects <folder> --json` on the generated tree of the first example. The drive table is left out here.

Things to notice:

- The active project gets **Keep**, whatever its leftovers.
- An idle project with tier 1 leftovers gets **Look closer** and the scan to run; the tier 1 list itself belongs to the leftovers report.
- `tools\portable-editor` is not under version control, so it gets **Review**, and nothing says it is backed up.

# CleanDrive projects report: `C:\work\projects`

Read-only scan. Nothing was deleted or changed.

## 2. Scan summary

| Item | Value |
| --- | --- |
| Scanned | `C:\work\projects` |
| Status | complete |
| Projects found | 5, 40.5 MB |
| Leftovers in them | 8 folders, 40.5 MB |
| Of which tier 1 | 4 folders, 20.8 MB |
| Leftovers outside any project | 1 folders, 7.4 MB |
| Idle period | 30 days |

## 3. Projects

| # | Project | Size | Leftovers | Share | Tier 1 part | Idle | State | Version control | Suggestion |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | `new-site` | 15.0 MB | 2 folders, 15.0 MB | 99 % | 0 B | 2 days | active | `.git` | **Keep**: written to 2 days ago |
| 2 | `ml-notebooks` | 11.5 MB | 2 folders, 11.5 MB | 99 % | 11.5 MB | 340 days | idle | `.git` | **Look closer**: a `dev scan` of it lists 11.5 MB of tier 1 leftovers |
| 3 | `old-shop` | 9.3 MB | 2 folders, 9.3 MB | 99 % | 9.3 MB | 212 days | idle | `.git` | **Look closer**: a `dev scan` of it lists 9.3 MB of tier 1 leftovers |
| 4 | `tools\portable-editor` | 4.7 MB | 1 folders, 4.7 MB | 99 % | 0 B | 400 days | idle | none | **Review**: not under version control; it may be an installed tool |
| 5 | `api` | 8.0 KB | 1 folders, 2.0 KB | 25 % | 0 B | 120 days | idle | `.git` | **Review**: its only leftover is tier 2 |

## 4. Not listed, skipped or unreadable

| Item | Count | Note |
| --- | --- | --- |
| Projects not listed above | 0 | 0 B, of which leftovers 0 B; rerun with `--top 0` to list all |
| Protected locations not searched | 0 | Windows, installed software, tool folders |
| Links not followed | 0 | |
| Folders that could not be read | 0 | |

## 5. Insights and what you can do next

- `new-site` holds the most leftovers, 15.0 MB, and is in active use.
- 4 of 5 projects have been idle for more than 30 days.
- 20.8 MB of the 40.5 MB of leftovers is tier 1, all of it in `ml-notebooks` and `old-shop`.
- One leftover folder, 7.4 MB, lies in no project.
- Nothing was deleted or changed. A repository being there does not show that the work is committed or pushed.

Shall I run `dev scan` on `ml-notebooks` or `old-shop` to list their tier 1 leftovers?

---

# Removal plan example

Produced from a real run of `cleandrive plan <folder> --json` on the generated tree of the first example, after the user asked to free space in that folder.

Things to notice:

- The `#` column is the item's own number from the plan.
- There is no Suggestion column and no label: a plan is a list to decide on.
- The reply removes nothing, offers no delete command, and ends by asking which numbers the user approves.

# Removal plan for `C:\work\projects`

## 1. Plan summary

| Item | Value |
| --- | --- |
| Scanned | `C:\work\projects` |
| Status | complete |
| Plan id | `e3f2284d3835` |
| Items | 4, 20.8 MB |
| Of which you named | 0 |
| Removed | Nothing. This version of CleanDrive cannot remove anything |

## 2. Items

| # | Folder | Size | Files | What it is | Idle | Why it is in the plan | Comes back with |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | `ml-notebooks\.venv` | 11.5 MB | 1 | Python virtualenv | 340 days | tier 1: manifest `requirements.txt`, under version control, idle | `python -m venv .venv && pip install -r requirements.txt` |
| 2 | `old-shop\node_modules` | 8.4 MB | 2 | Node.js dependencies | 212 days | tier 1: manifest `package.json`, under version control, idle | `npm/pnpm/yarn install` |
| 3 | `old-shop\dist` | 900.0 KB | 1 | Compiler/bundler output | 212 days | tier 1: manifest `package.json`, under version control, idle | `build command` |
| 4 | `ml-notebooks\__pycache__` | 40.0 KB | 1 | Python bytecode cache | 340 days | tier 1: cache, under version control, idle | `auto on next run` |

## 3. Not in the plan

| Item | Count | Note |
| --- | --- | --- |
| Tier 1 leftovers left out | 0 | 0 B; rerun with `--top 0` to plan all |
| Tier 2 leftovers | 5 | 27.1 MB; one gets into a plan only when you name it |
| Leftovers that could not be identified | 0 | |
| Folders that could not be read | 0 | |

## 4. What happens next

- Nothing was removed. This version of CleanDrive has no command that removes, and I will not remove anything myself.
- Tier 1 is a review priority, not proof. The sizes are logical sizes, and the plan describes the folders as they were when it was made.
- If you want a folder gone now, you can remove it yourself in File Explorer, which sends it to the Recycle Bin.
- I can save this plan to a file you choose, outside the scanned folder.

Which item numbers (1 to 4) do you approve, and should any tier 2 folder be added by name?

---

# Caches report example

Produced from a run of `cleandrive caches --json --top 3` on a small generated user profile; the ages were chosen for the example. The drive table is left out here.

Things to notice:

- Every cache row gets **Clear with its tool**, with the owner's own way of clearing it. The agent shows the command and does not run it.
- `.ssh` is marked sensitive and gets **Leave alone**.
- The agent folder gets **Look closer** with its largest part named, and no advice to remove anything.

# CleanDrive caches report: `C:\Users\me`

Read-only scan. Nothing was deleted or changed.

## 2. Scan summary

| Item | Value |
| --- | --- |
| User profile | `C:\Users\me` |
| Status | complete |
| Known caches found | 6 of 36 known locations, 17.6 KB |
| Tool folders | 3, 12.1 KB |
| Note | The two totals overlap and must not be added |

## 3. Known caches

| # | Cache | Size | Files | Last written | Largest parts | Its owner clears it with | Suggestion |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | Cargo registry: downloaded crates and their unpacked sources (`cargo-registry`) | 5.9 KB | 1 | 41 days ago | `cache` 5.9 KB | no command of its own; the tool fills it again when needed | **Clear with its tool**: Cargo downloads what it needs again on the next build |
| 2 | Chrome disk caches (`chrome-cache`) | 5.6 KB | 3 | 0 days ago | `Default\Cache` 3.9 KB, `Default\Code Cache` 1000 B, `Profile 1\Cache` 700 B | the browser's own 'Clear browsing data', cached images and files only | **Clear with its tool**: in Chrome, Clear browsing data, cached images and files only; it is in daily use and fills up again |
| 3 | npm download cache (`npm-cache`) | 2.9 KB | 1 | 90 days ago | `_cacache` 2.9 KB | `npm cache clean --force` | **Clear with its tool**: you can run `npm cache clean --force`; npm downloads packages again when needed |

## 4. Tool folders

| # | Folder | Size | Files | Last written | What it is | Largest parts | Suggestion |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | `.cargo` | 6.8 KB | 2 | 41 days ago | Rust: Cargo registry cache and installed programs | `registry` 5.9 KB, `bin` 1000 B | **Look closer**: most of it is the registry cache listed above; `bin` holds installed programs |
| 2 | `.codex` | 5.2 KB | 2 | 0 days ago | Codex coding agent: its data folder | `sessions` 4.9 KB, `log` 300 B | **Look closer**: `sessions` is the largest part; check in the agent itself what it keeps there before touching it |
| 3 | `.ssh` | 100 B | 1 | 0 days ago | SSH keys and known hosts | - | **Leave alone**: holds keys |

## 5. Not listed, skipped or unreadable

| Item | Count | Note |
| --- | --- | --- |
| Caches not listed above | 3 | 3.2 KB |
| Tool folders not listed above | 0 | 0 B |
| Known locations that do not exist here | 30 | the tool is not installed, or keeps its cache elsewhere |
| Known locations refused | 0 | a link, or below one |
| Known locations not measured | 0 | a limit was reached first |
| Folders that could not be read | 0 | |

## 6. Insights and what you can do next

- The largest known cache is the Cargo registry, 5.9 KB of the 17.6 KB in known caches.
- The largest tool folder is `.cargo`, 6.8 KB; most of that is the same registry cache, which is why the two totals must not be added.
- Nothing was deleted or changed. Clearing a cache is your step, with the tool that owns it.

Would you like the three caches that are not listed, or a closer look at one folder with `usage`?

---

# Changes report example

Produced from a real run of `cleandrive diff <older> <newer> --json` on two saved `usage` reports of a small generated tree, ten days apart.

# CleanDrive changes report: `C:\work`

Read-only. Two saved reports were compared; nothing was scanned, deleted or changed.

## 1. What was compared

| Item | Value |
| --- | --- |
| Reports of | usage |
| About | `C:\work` |
| Time between them | 10 days |
| Status | complete |

## 2. Totals

| Total | Before | After | Change | Direction |
| --- | --- | --- | --- | --- |
| bytes | 8.8 KB | 10.4 KB | +1.7 KB | grew |
| stale_bytes | 0 B | 0 B | 0 B | same |

## 3. What changed

| # | List | Row | Before | After | Change | Direction | Suggestion |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | by_category | other | 2.9 KB | 8.5 KB | +5.6 KB | grew | **Look closer**: `usage` lists the largest files of this kind |
| 2 | folders | `a` | 2.9 KB | 7.8 KB | +4.9 KB | grew | **Look closer**: run `usage` on `a` |
| 3 | by_category | log-or-dump | 3.9 KB | - | -3.9 KB | disappeared | - |
| 4 | folders | `c` | 3.9 KB | - | -3.9 KB | disappeared | - |
| 5 | folders | `d` | - | 700 B | +700 B | appeared | **Look closer**: run `usage` on `d` |

## 4. Insights and what you can do next

- The folder grew by 1.7 KB in 10 days, from 8.8 KB to 10.4 KB.
- `a` grew the most, by 4.9 KB, while `c` is gone.
- A row that appeared may have existed before, below the cut of the older report's list.

Shall I look closer at `a`?
