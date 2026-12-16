# `cleandrive repos`

Read-only. For every Git repository and worktree below a folder: the branch, whether its last commit is known to its remote, files staged, changed, deleted or untracked, stashes, missing worktrees, and the size of `.git`. It answers the question a cleanup has to ask first: is there work here that exists nowhere else?

```
cleandrive repos <folder> --json [options]
```

Options: `--top N` (repositories listed, default 50, 0 for all), `--depth N`, `--as-of`, `--max-entries`, `--max-seconds`, `--workers`, `--save`, as for [`dev scan`](dev-scan.md). Folders that are refused, and exit statuses, are the same too.

## How it reads a repository

Everything comes from the `.git` folder, read by CleanDrive itself. **Git does not need to be installed, and nothing in the repository is written**, not even the index that `git status` sometimes rewrites. The tests check that `.git` is byte for byte unchanged afterwards.

| What | From |
| --- | --- |
| Branch and last commit | `HEAD`, loose refs and `packed-refs` |
| Upstream | `[branch "…"]` in `.git/config` |
| Known to the remote | The remote branch's last known value and its reflog in `.git/logs` |
| Staged changes | The index compared with the file tree of the last commit, read from loose objects and packs (zlib and deltas, decoded by CleanDrive) |
| Changed and deleted files | The index compared with the working tree: size and write time, and the content hash where those differ or the file is "racily clean" |
| Untracked files | Files in neither the index nor an ignore rule: `.gitignore` in every folder and `.git/info/exclude` |
| Stashes | Entries of `.git/logs/refs/stash` |
| Worktrees | `.git` files that point to `…/worktrees/<name>`, and the worktrees a repository lists, with whether each still exists |

## Report

```json
{"schema":1,"command":"repos","status":"complete","root":"C:\\work","as_of_unix":1797250000,"top":50,"max_seconds":null,
"totals":{"repositories":3,"worktrees":1,"uncommitted_work":1,"stashed_work":0,"unpushed":1,"local_only":1,"unknown":0,"clean_and_pushed":1,"stale_worktree_entries":1},
"repositories":[
{"path":"C:\\work\\feature","kind":"worktree","main_repository":"C:\\work\\app","summary":"uncommitted-work","branch":"feature","head":"3f0c2b6e9a1d","upstream":null,"remote_state":"no-upstream","changed_files":0,"deleted_files":0,"staged_files":0,"untracked_files":1,"untracked_bytes":15,"untracked_text":"15 B","stashes":0,"tracked_files":4,"git_bytes":0,"git_text":"0 B","idle_days":0,"worktrees":[],"complete":true,"problem":null},
{"path":"C:\\work\\app","kind":"repository","main_repository":null,"summary":"unpushed","branch":"main","head":"9a8b7c6d5e4f","upstream":"origin/main","remote_state":"not-known","changed_files":0,"deleted_files":0,"staged_files":0,"untracked_files":0,"untracked_bytes":0,"untracked_text":"0 B","stashes":0,"tracked_files":5,"git_bytes":48211,"git_text":"47.1 KB","idle_days":2,"worktrees":[{"path":"C:\\work\\feature","exists":true},{"path":"C:\\work\\gone","exists":false}],"complete":true,"problem":null}
],
"omitted":0, "visited":{"directories":40,"entries":120}, "errors":{…}, "error_samples":[],
"entry_limit_reached":false,"time_limit_reached":false,"note":"…"}
```

| Member | Meaning |
| --- | --- |
| `summary` | The one thing to know, in this order of priority: `uncommitted-work` (staged, changed, deleted or untracked files), `stashed-work`, `unpushed`, `local-only` (no remote at all), `unknown`, `clean-and-pushed`. Repositories are listed in that order. |
| `remote_state` | `same`: the remote branch points at the same commit. `known`: the commit appears in the remote branch's history as recorded here. `not-known`: it does not, so it is probably not pushed. `no-upstream`: the branch tracks no remote branch. `no-remote`: the repository has no remote. `unknown`: no branch, or it could not be read. |
| `staged_files` | Files that differ between the last commit and the index. `null` when the last commit could not be read (a repository that uses SHA-256 object names). |
| `changed_files`, `deleted_files`, `untracked_files`, `untracked_bytes` | As `git status` counts them. |
| `stashes` | Stashed sets of changes. |
| `idle_days` | Days since `HEAD` last moved, from its reflog. |
| `worktrees` | For a repository: the worktrees it lists, and whether each folder still exists. `totals.stale_worktree_entries` counts the missing ones. |
| `kind`, `main_repository` | `worktree` for a linked worktree, with the repository it belongs to. |
| `complete`, `problem` | False, with the reason, when part of it could not be read. A `.git` folder that holds no repository is reported with a problem. |

## How it was checked

Against `git status` and `git diff --cached`, read-only, on 105 real repositories on one machine. Staged changes matched in all of them. Working-tree counts matched in 101; the other four:

- **One worktree was being written to during the run.** Run again, it matched.
- **One repository has paths longer than 260 characters.** Git, without `core.longpaths`, cannot read them and reports them deleted. CleanDrive reads them, and they exist.
- **Two files differ from the commit only by line endings.** Their content equals the committed blob, raw or after the conversion their attributes ask for, and CleanDrive reports them unchanged; Git, depending on its line-ending settings, reports them modified. No work is missing either way.

## Limits

- **"Known to the remote" is as fresh as the last fetch**, and it is not Git's ahead/behind count, which needs the commit history.
- **Line endings:** `core.autocrlf` is read from the repository, the user's and the system's Git configuration. `.gitattributes` is not read.
- **Ignore rules:** the common pattern forms. A global excludes file (`core.excludesFile`) is not read, so a file only it ignores counts as untracked. That errs towards reporting work, not hiding it.
- Submodules are listed as their own repositories when they are checked out, and are otherwise not compared.
