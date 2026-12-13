# CleanDrive reports

Both commands write one JSON document to stdout.

Every member ending in `_text` is the byte count beside it written for people, such as `364.5 MB` or `9.6 GB`, in the 1024-based units Windows Explorer shows. Copy it into a table as it is; do not recalculate it.

## `volumes`

| Member | Meaning |
| --- | --- |
| `status` | `complete`, or `partial` when a fixed drive did not answer. |
| `volumes[].root` | The drive root, such as `C:\`. |
| `volumes[].kind` | `fixed`, `removable`, `network`, `optical`, `ramdisk` or `unknown`. Only `fixed` drives carry the members below. |
| `label`, `file_system` | Volume label and file system, or `null`. |
| `total_bytes`, `total_text`, `free_bytes` | Size and free bytes of the volume. |
| `available_bytes`, `available_text` | Free bytes this user may use. |
| `used_percent` | Whole percentage in use, rounded down. |
| `low_space` | True when under 5 percent or under 5 GiB is available. |

## `dev scan`

One top-level member per line, one target per line.

| Member | Meaning |
| --- | --- |
| `schema` | 1 |
| `status` | `complete`: every folder within the depth limit was read and every target fully measured. `partial`: something in `errors` is not zero, a target is incomplete, or the entry limit was reached. With `partial`, totals describe only what was seen. |
| `root` | The absolute folder or drive root that was scanned. |
| `max_depth`, `max_entries` | The limits that were used. |
| `inactive_days`, `as_of_unix` | The idle period, and the moment ages were measured from. |
| `top` | How many targets of each tier are listed. 0 means all. |
| `totals` | `targets`, `logical_bytes`, `logical_text`, `files`, and per tier: `tier1_targets`, `tier1_bytes`, `tier1_text`, `tier2_targets`, `tier2_bytes`, `tier2_text`. |
| `targets[]` | `path`, `size`, `size_text`, `files`, `rule`, `tier`, `why`, `idle_days`, `manifest`, `complete`. Tier 1 first, then tier 2; largest first within a tier; at most `top` per tier. |
| `omitted` | What `top` left out of `targets`: `tier1_targets`, `tier1_bytes`, `tier1_text`, `tier2_targets`, `tier2_bytes`, `tier2_text`. |
| `by_rule` | For every rule that matched, over all targets whether listed or not: `targets`, `bytes`, `bytes_text`, `tier1_targets`, `tier1_bytes`, `tier1_text`, and the rule's `category`, `description` and `regenerate`. |
| `tiers` | One sentence for each tier. |
| `visited` | `directories` listed and `entries` seen. |
| `pruned` | Deliberately not entered: `links`, `not_local`, `version_control`, `protected`, `beyond_depth`. These do not make a report partial. |
| `errors` | `access_denied`, `disappeared`, `other`, `unrepresentable_paths`, `unvisited_directories`. Any non-zero value makes the report partial. |
| `error_samples[]` | Up to ten folders that failed, each with `path` and `error`. The counts in `errors` are always complete. |
| `entry_limit_reached` | True when `--max-entries` stopped the scan early. |
| `caution` | A reminder of what a tier and a size do and do not mean. |

## Tiers

A tier is a review priority. It is never permission to delete.

**Tier 1** needs all four: the target regenerates by evidence (a cache, or a matching manifest sits beside it), its project is under version control (a `.git`, `.svn` or `.hg` in the project folder or above it), no file in the project was written for `inactive_days`, and everything was fully read. `why` is `["regenerable","version-controlled","idle"]`.

**Tier 2** is everything else. `why` lists what kept it out of tier 1:

| Code | Say it as |
| --- | --- |
| `review-rule` | The folder name alone says too little; it may hold hand-written files or the only copy of something. |
| `no-manifest` | Nothing beside it shows how to produce it again. |
| `not-version-controlled` | It is not inside a version-controlled project, so it may be part of an installed tool or an extension. |
| `active` | A file in the project was written recently, so the project looks in use. |
| `unknown-age` | No file was found to judge its age. |
| `incomplete-evidence` | Part of it could not be read, so a recent file may have gone unseen. |

Per target:

- `idle_days`: whole days since the newest file write anywhere in the project (the folder that holds the target and everything below it). `null` when no file was seen.
- `manifest`: the manifest found beside the target, such as `package.json`. `null` when the rule needs none or none was found.

What the evidence does not show:

- Idle means no file was written. A project that is only run or read looks idle.
- A copied folder keeps its old write times, so a recent copy can look idle.
- A manifest shows what the folder was probably built from, not that the build still works.
- Version control shows the folder is someone's project, not that the work is committed or pushed. A tool installed by cloning its repository also counts.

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
