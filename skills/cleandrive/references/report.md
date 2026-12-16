# CleanDrive reports

Every command writes one JSON document to stdout.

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

## `usage`

| Member | Meaning |
| --- | --- |
| `status` | `complete`, or `partial` when something in `errors` is not zero or the entry limit was reached. With `partial`, every number describes only what was seen. |
| `root`, `stale_days`, `as_of_unix`, `top`, `folder_depth`, `max_entries` | The folder and the settings that were used. |
| `totals` | Every file seen: `files`, `bytes`, `bytes_text`. |
| `folders[]` | `path`, `size`, `size_text`, `files`, `depth`, `idle_days`, `share_percent`, `protected`. The `top` largest folders down to `folder_depth` levels below the root, largest first. A folder's numbers cover everything below it, so a folder and the folder above it overlap. |
| `largest_files[]` | `path`, `size`, `size_text`, `category`, `idle_days`, `protected`. The `top` largest files anywhere. |
| `stale_files[]` | `path`, `size`, `size_text`, `category`, `idle_days`. The `top` largest unprotected files not written for `stale_days`. |
| `stale_totals` | All stale, unprotected files, listed or not: `files`, `bytes`, `bytes_text`. |
| `by_category` | Per kind of file: `files`, `bytes`, `bytes_text`, `stale_files`, `stale_bytes`, `stale_text`. |
| `visited`, `errors`, `error_samples[]`, `entry_limit_reached` | As in `dev scan`. |
| `pruned` | `links` not followed, `not_local` entries not sized. |
| `protected_locations` | How many protected locations were met and measured. |

- `protected: true` marks Windows, installed software, `AppData`, the dot-folders in a user profile, and files Windows marks as its own. They are shown for size only and never appear in `stale_files`.
- `idle_days` is whole days since the file's last write; `null` when unknown.
- `category` comes from the file extension alone: `video`, `audio`, `image`, `archive`, `installer`, `disk-image`, `model`, `database`, `log-or-dump`, `document`, `code`, `program`, `other`. An `.exe` is `program`, whether it is a downloaded setup file or an installed one.
- Stale means not written. Films, photos and documents are written once and stay useful; never present a stale file as unneeded.

## `duplicates`

| Member | Meaning |
| --- | --- |
| `status` | `complete`, or `partial` when something in `errors` is not zero, a file changed while it was read, or a limit was reached. With `partial`, more duplicates may exist. A group that is reported is always verified. |
| `root`, `min_size`, `min_size_text`, `top`, `max_read_bytes`, `as_of_unix`, `max_entries` | The folder and the settings that were used. |
| `totals` | Over all groups, listed or not: `groups`, `extra_copies`, `wasted_bytes`, `wasted_text`. |
| `groups[]` | `size`, `size_text` (one copy), `copies`, `wasted_bytes`, `wasted_text` (the copies beyond the first), `sha256`, `files[]`, `more_files`. Most wasted space first; at most `top`. |
| `groups[].files[]` | `path` and `idle_days` of up to 20 files of the group, in path order. `more_files` counts the rest. |
| `omitted` | Groups that `top` left out: `groups`, `wasted_bytes`, `wasted_text`. |
| `read` | `candidate_files`, `candidate_bytes`, `candidate_text`: files of at least `min_size`. `hashed_files`, `hashed_bytes`, `hashed_text`: files read from start to end. |
| `skipped` | `hard_links`: extra names of one file, not counted. `changed_files`: changed while being read. `unverified_sets`, `unverified_bytes`, `unverified_text`: sets that look alike but were not read in full because of `--max-read-mb`. `out_of_time_files`: files not compared because the time budget ran out. |
| `pruned` | `links`, `not_local`, and `protected`: locations whose files were left out. |
| `errors`, `error_samples[]` | Folders that could not be listed and files that could not be read. |
| `read_limit_reached`, `candidate_limit_reached`, `entry_limit_reached` | Which limit, if any, cut the search short. |

- Files in one group have the same size and the same SHA-256. They hold the same bytes.
- The report does not know which copy is in use, or whether each copy is needed where it is. A backup is a duplicate on purpose.
- Copies on another drive are not seen: one run covers one folder or drive.
- When `unverified_sets` is not 0, rerunning with `--max-read-mb` raised by `unverified_bytes` settles them.

## `projects`

| Member | Meaning |
| --- | --- |
| `status` | `complete`, or `partial` when something in `errors` is not zero, a project is incomplete, or a limit was reached. |
| `totals` | Over all projects, listed or not: `projects`, `bytes`, `bytes_text`, `leftover_targets`, `leftover_bytes`, `leftover_text`, `tier1_targets`, `tier1_bytes`, `tier1_text`. |
| `projects[]` | `path`, `size`, `size_text`, `files`, `leftover_targets`, `leftover_bytes`, `leftover_text`, `leftover_percent`, `tier1_targets`, `tier1_bytes`, `tier1_text`, `idle_days`, `state`, `version_control`, `manifests`, `complete`. Most leftovers first; at most `top`. |
| `omitted` | What `top` left out: `projects`, `bytes`, `bytes_text`, `leftover_bytes`, `leftover_text`. |
| `outside_projects` | Leftovers that lie in no project: `leftover_targets`, `leftover_bytes`, `leftover_text`. |

- A project is a folder with its own `.git`, `.svn` or `.hg`, or else the outermost folder with a manifest. A repository with many packages is one row.
- `size` covers everything seen in the project, leftovers included, but not the version-control folder itself.
- Leftovers are the folders `dev scan` reports, with the same tiers.
- `state` is `active` when `idle_days` is below `inactive_days`, otherwise `idle`; `unknown` when no file was seen.
- `version_control` is `.git`, `.svn` or `.hg` when the project folder holds one, `above` when a folder above it does, and `null` otherwise. It does not show that anything is committed or pushed.

## `plan`

| Member | Meaning |
| --- | --- |
| `status` | `complete`, or `partial` when something could not be read, a tier 1 leftover could not be identified, or a limit was reached. A partial plan is exact for the items it lists and may list fewer than exist. |
| `plan_id` | A SHA-256 over what identifies every item. The same id means the same folders in the same state. |
| `totals` | `items`, `bytes`, `bytes_text`, `files`, `tier1_items`, `named_items`. |
| `items[]` | `number`, `path`, `kind`, `rule`, `source`, `tier`, `why`, `size`, `size_text`, `files`, `newest_write`, `idle_days`, `manifest`, `description`, `regenerate`, `volume_serial`, `file_id`. Largest first. |
| `not_planned` | `tier1_targets`, `tier1_bytes`, `tier1_text` (left out by `top`); `tier2_targets`, `tier2_bytes`, `tier2_text` (not named); `unidentified`. |
| `next`, `caution` | What a plan is for, and what it does not promise. |

- `number` is how a person refers to an item. Never renumber.
- `source` is `tier-1`, or `named` for a tier 2 leftover the person named with `--include`; its `why` still says what kept it out of tier 1.
- `newest_write`, `volume_serial` and `file_id` exist so that the same folder can be recognised later. They are not for the table.
- A plan removes nothing. `apply` acts on a saved plan, only for the item numbers given, and checks every item against it first.

## `caches`

| Member | Meaning |
| --- | --- |
| `status` | `complete`, or `partial` when something could not be read, a location was left unmeasured, or a limit was reached. `partial` is common, because `Windows\Temp` is rarely readable in full. |
| `user_profile` | The profile that was looked at. |
| `totals` | `caches`, `cache_bytes`, `cache_text`, `tool_folders`, `tool_folder_bytes`, `tool_folder_text`. The two byte totals overlap and must not be added. |
| `caches[]` | Known cache locations that exist, largest first: `id`, `kind` (`cache`, `browser-cache`, `temporary`, `system`), `path`, `size`, `size_text`, `files`, `idle_days`, `complete`, `description`, `clear_with`, `largest[]`. |
| `tool_folders[]` | Every dot-folder in the user profile, largest first. Same members, with `sensitive` in place of `clear_with`; `kind` is `tool-folder`. |
| `largest[]` | Up to five parts of a row, largest first: `name`, `size`, `size_text`, `idle_days`. |
| `omitted` | What `top` left out of the two lists. |
| `known_locations` | `checked`, `not_found`, `refused` (a link, or below one), `unmeasured` (a limit was reached first). |

- `clear_with` is how the owner of a cache clears it. Show it; never run it.
- `sensitive: true` marks a folder known to hold keys or credentials.
- A tool folder can hold settings, sign-in data, history and work that exists nowhere else. The report names its largest parts and does not know what they are worth.
- Only default locations are known. A missing row can mean the tool is not installed or keeps its cache elsewhere.

## `diff`

| Member | Meaning |
| --- | --- |
| `status` | `complete` only when both compared reports were complete. |
| `compared`, `subject` | The command both reports came from, and what they scanned. |
| `older`, `newer` | `as_of_unix` and `status` of each report. |
| `days_between` | Whole days from the older report to the newer. |
| `totals[]` | `name`, `before`, `before_text`, `after`, `after_text`, `change`, `change_text`, `direction`. |
| `changes[]` | `list`, `key`, and the same members. The largest movement first; at most `top`. |
| `omitted.changes`, `unchanged` | Changes that `top` left out, and rows that are the same in both reports. |

- `change` is never negative; `change_text` carries the sign, such as `+5.6 KB` or `-3.9 KB`.
- `direction` is `grew`, `shrank`, `appeared`, `disappeared`, or `same` for a total.
- `before` or `after` is `null` on the side where a row is missing. A report lists only its largest rows, so `appeared` can mean "was below the cut before".

## Members every scan shares

| Member | Meaning |
| --- | --- |
| `max_seconds` | The time budget that was set with `--max-seconds`, or `null`. |
| `time_limit_reached` | True when the time budget stopped the scan. The report is then `partial`, and `errors.unvisited_directories` counts what was not read. |
| `entry_limit_reached` | True when `--max-entries` stopped the scan. |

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
| `kept-by-policy` | A `.cleandrive.toml` of the user or the project keeps it. |
| `policy-unreadable` | A `.cleandrive.toml` above it cannot be read, so it is kept to be safe. |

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
