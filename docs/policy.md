# Policy files: `.cleandrive.toml`

A policy says what you know and CleanDrive cannot: that a `dist` folder is published by hand, that an archive should never be searched, that a project counts as idle only after two months, how big a cache folder may get. A policy can only make CleanDrive more careful or quieter. Nothing in it can make a folder a removal candidate.

## Where

| File | Applies to |
| --- | --- |
| `%USERPROFILE%\.cleandrive.toml` | Everything. `CLEANDRIVE_USER_POLICY` names another file instead, or none when it is empty. |
| `.cleandrive.toml` in a folder | The scans of that folder and the folders below it. |

For the periods, the ignore list and the budgets, a scan reads the user's file and the nearest `.cleandrive.toml` at or above the folder it scans; the folder's file wins for the periods, and the lists add up. For keeping, every `.cleandrive.toml` between a leftover and the drive root counts, so a project can keep its own folders wherever it is scanned from.

## What a file may say

```toml
# D:\work\.cleandrive.toml
inactive_days = 60            # a project is idle after 60 days without a write (default 30)
stale_days = 365              # usage: a file is stale after a year (default 180)

keep = [
  "client-a",                 # D:\work\client-a and everything inside it
  "**/.opencode/node_modules",
  "D:/models",                # a full path
]

ignore = [
  "archive",                  # dev scan, projects, plan and repos do not search it
]

[budgets]
"D:/work" = "200 GB"
"~/AppData/Local/npm-cache" = "5 GB"
```

| Key | Meaning |
| --- | --- |
| `inactive_days` | The idle period of `dev scan`, `projects` and `plan`, 1 to 36500. `--inactive-days` still wins. |
| `stale_days` | The stale period of `usage`, 1 to 36500. `--stale-days` still wins. |
| `keep` | Folders that are never tier 1 (their `why` says `kept-by-policy`), never in a plan, refused by `plan --include`, and skipped by `apply` even when a plan made earlier lists them. |
| `ignore` | Folders that `dev scan`, `projects`, `plan` and `repos` do not enter. They are counted in `pruned.ignored_by_policy`. `usage` and `duplicates` still measure them, because they show where all the space is. |
| `[budgets]` | A size per folder: `"50 GB"`, `"500 MB"`, `"1.5 TB"` (1024-based, as Explorer counts) or a whole number of bytes. Checked by `cleandrive policy --check-budgets`. |

**Patterns.** A full path (`D:/models`) or a path relative to the policy file's folder (`client-a`, `*/models`); in the user's file a relative pattern matches anywhere. `*` and `?` match inside one name, `**` any number of folders, `~` is the user profile, and `/` and `\` are the same. A pattern matches a folder and everything inside it. Letter case does not matter. `..` is refused.

**The format** is a small part of TOML: comments, `key = value` with whole numbers, `true`/`false`, strings in `"double"` or `'single'` quotes (write Windows paths with `/` or in single quotes, since `\` starts an escape in double quotes), lists of strings over several lines, and the `[budgets]` table. Unknown keys and tables are reported as warnings and ignored.

## When a file cannot be read

- The user's file, or the nearest file at or above the scanned folder: the scan stops with exit status 2 and names the file and the line. A keep or ignore list is never silently skipped.
- A file inside a project that a scan reaches: every leftover below it is kept, with `why` `policy-unreadable`.
- At `apply`: the item is skipped.

## `cleandrive policy`

```
cleandrive policy --json [<folder>] [--check-budgets] [--max-seconds N]
```

Shows the policy in force for the folder (default: the current folder): the files read, `inactive_days` and `stale_days` with whether each comes from the policy or the default, every keep and ignore pattern with its file, the budgets, and warnings. With `--check-budgets` each budgeted folder is measured: `bytes`, `over`, `over_by_text` and `used_percent`; exit status 4 when one is over. A file that cannot be read gives `valid: false`, the error, and exit status 3.

Reports of `dev scan`, `projects`, `plan`, `repos` and `usage` carry a `policy` member (the files read, how many keep and ignore patterns, warnings) whenever a policy file was used, and are unchanged otherwise.

Over MCP, the `policy` tool shows the policy; budgets are checked only on the command line.

## Checked

Tested with fixtures: a project's own keep list, the user's keep list matching anywhere, a root file's idle period and ignore list, an option winning over the policy, a scan of a subfolder finding the policy above it, `usage`'s stale period, a broken project file keeping everything below it, a broken root file stopping the scan with its line, budgets over and under, a missing budget folder, and `apply` skipping a folder that a policy written after the plan keeps.
