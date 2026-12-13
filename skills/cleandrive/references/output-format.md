# The reports an agent must produce

Complete examples of the formats required by [SKILL.md](../SKILL.md): first a leftovers report, then a [usage report](#usage-report-example) and a [duplicates report](#duplicates-report-example).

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

| # | Folder | Size | Share | Files | Level | Suggestion |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | `new-site` | 15.0 MB | 31 % | 4 | 1 | **Look closer**: holds a project; run `dev scan` on it |
| 2 | `ml-notebooks` | 11.5 MB | 24 % | 4 | 1 | **Look closer**: holds a project; run `dev scan` on it |
| 3 | `old-shop` | 9.3 MB | 19 % | 5 | 1 | **Look closer**: holds a project; run `dev scan` on it |
| 4 | `old-shop-backup` | 7.4 MB | 15 % | 1 | 1 | **Look closer**: one archive; see the stale files below |
| 5 | `tools` | 4.7 MB | 9 % | 2 | 1 | **Look closer**: run `usage` on it for more detail |
| 6 | `api` | 8.0 KB | 0 % | 2 | 1 | **Look closer**: holds a project; run `dev scan` on it |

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
