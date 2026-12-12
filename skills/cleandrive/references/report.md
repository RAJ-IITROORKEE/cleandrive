# The `dev scan` report

One JSON document on stdout. One top-level member per line, one target per line.

| Member | Meaning |
| --- | --- |
| `schema` | 1 |
| `status` | `complete`: every folder within the depth limit was read and every target fully measured. `partial`: something in `errors` is not zero, a target is incomplete, or the entry limit was reached. With `partial`, totals describe only what was seen. |
| `root` | The absolute folder that was scanned. |
| `max_depth`, `max_entries` | The limits that were used. |
| `totals` | `targets`, `logical_bytes` and `files` over the reported targets. |
| `targets[]` | `path` (absolute), `size` (logical bytes of the files seen), `files`, `rule`, `complete`. Largest first. |
| `rules` | Legend for the rules that matched: `category`, `description`, `regenerate`. |
| `visited` | `directories` listed and `entries` seen. |
| `pruned` | Deliberately not entered: `links`, `not_local`, `version_control`, `beyond_depth`. These do not make a report partial. |
| `errors` | `access_denied`, `disappeared`, `other`, `unrepresentable_paths`, `unvisited_directories`. Any non-zero value makes the report partial. |
| `entry_limit_reached` | True when `--max-entries` stopped the scan early. |
| `caution` | A reminder that a match is a candidate for review. |

## Categories

| Category | Meaning |
| --- | --- |
| `dependencies` | Packages fetched by a package manager, such as `node_modules` or `.venv`. |
| `build-output` | Files produced by a compiler or bundler, such as `dist` or `target`. |
| `cache` | Tool caches and generated reports, such as `.turbo` or `__pycache__`. |
| `review` | Often a leftover, but the name alone says little: `bin`, `tmp`, `logs`, `artifacts`, backup-looking copies. |

## Reading a target

- `complete: false` means part of the target could not be read, so `size` is a lower bound.
- `size` counts a hard-linked file once per name and counts compressed or sparse files at full length. It is not the space that removal would free.
- A target is never searched for further matches, so a `dist` folder inside `node_modules` is part of `node_modules`.
