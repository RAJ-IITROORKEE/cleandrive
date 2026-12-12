# `cleandrive dev scan`

Read-only. Finds development leftovers below one folder by folder name and reports each one's logical size as JSON. It never deletes, moves or changes anything, and it has no option that does.

```
cleandrive dev scan <folder> --json [--depth N] [--max-entries N] [--workers N]
```

| Option | Meaning | Default |
| --- | --- | --- |
| `--json` | Required. The report is one JSON document on stdout. | |
| `--depth N` | Folder levels searched below `<folder>`, 0 to 64. With 0 only the folders directly inside `<folder>` are looked at. | 8 |
| `--max-entries N` | The scan stops soon after N directory entries and reports `partial`. | 5,000,000 |
| `--workers N` | Scanning threads, 1 to 64. | One per processor, up to 8 |
| `--` | The next argument is the folder even if it starts with `-`. | |

## Exit status

| Status | Meaning |
| --- | --- |
| 0 | A report was written. Read its `status`: `complete` or `partial`. |
| 1 | The report could not be written to stdout. |
| 2 | The arguments are not valid. stdout is empty. |
| 3 | The folder was refused. stdout is empty. |

A folder is refused when it is missing, is not a folder, is a link or junction or lies below one, is not stored on the local disk, or is not on a lettered drive (network shares, device paths, `\\?\` paths, drive-relative `C:name` and alternate data streams). Diagnostics go to stderr and never repeat the argument.

## What is scanned

- Every folder is listed once. Sizes and attributes come from the listing; no file is opened.
- Links, junctions and every other reparse point are counted in `pruned.links` and never followed, including one whose name matches a rule.
- Files and folders that are not stored locally, such as cloud placeholders, are counted in `pruned.not_local` and neither entered nor sized.
- `.git`, `.svn` and `.hg` folders are counted in `pruned.version_control` and never entered.
- A folder whose name matches a rule becomes a target. Everything below it is added up, to any depth, and nothing inside it is matched again.
- Exact rule names are case-sensitive. A file with a rule's name is not a target.

## Report

One top-level member per line, one target per line.

| Member | Meaning |
| --- | --- |
| `schema` | 1 |
| `status` | `complete`: every folder within the depth limit was read and every target fully measured. `partial`: something in `errors` is not zero, a target is incomplete, or the entry limit was reached. Totals then describe only what was seen. |
| `root`, `max_depth`, `max_entries` | The absolute folder and the limits used. |
| `totals` | `targets`, `logical_bytes`, `files` over the reported targets. |
| `targets[]` | `path` (absolute), `size` (logical bytes of the files seen), `files`, `rule`, `complete`. Largest first; equal sizes in path order. |
| `rules` | Legend for the rules that matched: `category` (`dependencies`, `build-output`, `cache`, `review`), `description`, `regenerate`. |
| `visited` | `directories` listed and `entries` seen. |
| `pruned` | Deliberately not entered: `links`, `not_local`, `version_control`, `beyond_depth`. These do not make a report partial. |
| `errors` | `access_denied`, `disappeared`, `other`, `unrepresentable_paths` (a target path that is not valid Unicode is left out and counted here), `unvisited_directories` (left unread after the entry limit). |
| `entry_limit_reached` | True when `--max-entries` stopped the scan. |
| `caution` | A reminder that a name match is a candidate for review, not permission to delete. |

`size` is a logical size: a hard-linked file counts once per name, and compressed or sparse files count at full length. It is not the space that removing the target would free.

## Differences from the legacy Node `dev scan`

The target paths and sizes are identical on the benchmark fixtures. These behaviours changed on purpose:

1. `--json` is required; there is no Markdown report and no suggested cleanup command.
2. The report has no `groups`, `tier`, `id`, `desc`, `regen` or `removeSelf`. Rule details appear once in `rules` instead of in every target.
3. `--depth 0` means 0. The legacy CLI silently treated 0 as 8.
4. A folder is reported once. The legacy CLI listed it twice when two patterns matched its name.
5. Links and placeholders are never followed or sized, and are counted.
6. A folder that cannot be read makes the report `partial`. The legacy CLI reported such a folder as 0 bytes.
7. A refused folder exits 3, and network, device and drive-relative paths are refused.
8. Targets of equal size are ordered by path.
