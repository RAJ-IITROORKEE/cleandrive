# The report an agent must produce

This is a complete example of the format required by [SKILL.md](../SKILL.md). It was produced from a real run of `cleandrive volumes --json` and `cleandrive dev scan <folder> --json` on a small generated tree; only the drive table and the folder name were replaced with made-up ones.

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
