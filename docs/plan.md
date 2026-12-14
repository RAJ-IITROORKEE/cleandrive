# `cleandrive plan`

Read-only. Lists the exact leftover folders that could be removed, numbered, for a person to decide on. **It removes nothing, and this version of CleanDrive has no command that removes anything.** A plan is the step before removal, kept separate on purpose.

```
cleandrive plan <folder> --json [options]
```

`<folder>` may be a folder or a drive root such as `D:\`. Write it with forward slashes (`D:/`, `"C:/work/projects"`); the reason is in [dev-scan.md](dev-scan.md).

| Option | Meaning | Default |
| --- | --- | --- |
| `--json` | Required. The plan is one JSON document on stdout. | |
| `--top N` | Plan only the N largest tier 1 leftovers; the rest are counted in `not_planned`. 0 plans all. | 50 |
| `--include FOLDER` | Also plan this tier 2 leftover, because the person named it. May be given more than once. | |
| `--inactive-days N` | Days without a file write before a project counts as idle, 1 to 36500. | 30 |
| `--depth N` | Folder levels searched below `<folder>`, 0 to 64. | 64 |
| `--save FILE` | Also write the report to `FILE`, as the record of what was planned. `FILE` must not exist. | |
| `--as-of SECONDS` | Measure ages from this moment, in seconds since 1970-01-01 UTC, instead of now. Makes a report repeatable. | now |
| `--max-entries N` | The walk stops soon after N directory entries and reports `partial`. | 5,000,000 |
| `--max-seconds N` | The command stops soon after N seconds and reports what it saw, 0 to 86400. | no limit |
| `--workers N` | Threads, 1 to 64. | One per processor, up to 8 |

| Status | Meaning |
| --- | --- |
| 0 | A plan was written. Read its `status`. |
| 1 | The plan could not be written or saved. |
| 2 | The arguments are not valid. stdout is empty. |
| 3 | The folder was refused, or a folder named with `--include` cannot be planned. stdout is empty. |

## What gets into a plan

The scan is the one [`dev scan`](dev-scan.md) does, with the same protected locations, the same rules and the same tiers. From its result, exactly two kinds of folder become items:

1. **Every tier 1 leftover**: regenerable by evidence, in a version-controlled project, idle, and fully read.
2. **A tier 2 leftover that the person named** with `--include`. Its item says `"source":"named"` and keeps its `why`, so the reason it was tier 2 stays visible.

Nothing else can get in. A path given with `--include` is only compared with the leftovers the scan found; it is never opened by its own name. It is refused, and no plan is made, when it:

- is not a leftover folder of this scan: a source folder, a whole project, a folder inside a leftover, a protected location, a link, something outside `<folder>`, or a path that does not exist;
- could not be read completely, so its size is unknown;
- could not be identified on disk.

A tier 1 leftover that cannot be identified on disk is left out and counted in `not_planned.unidentified`, and the plan is `partial`.

## What an item records

Each item carries what is needed to recognise the same folder again later, so that nothing else is ever taken for it:

| Member | Meaning |
| --- | --- |
| `number` | The item's number, from 1, largest folder first. People approve items by this number. |
| `path`, `kind` | The absolute path; `kind` is always `folder` in this version. |
| `rule`, `description`, `regenerate` | Which rule matched, what the folder is, and how it usually comes back. |
| `source` | `tier-1`, or `named` when the person named it. |
| `tier`, `why`, `manifest`, `idle_days` | As in [`dev scan`](dev-scan.md#tiers). |
| `size`, `size_text`, `files` | Logical bytes and number of files seen in the folder. |
| `newest_write` | The newest last-write time of a file in the folder, as a Windows file time (100-nanosecond steps since 1601). |
| `volume_serial`, `file_id` | Which folder on disk the path referred to: the volume's serial number and the folder's file index. `file_id` is text because it can be larger than a floating-point number holds exactly. A folder that is removed and made again under the same name has another `file_id`. |

**`plan_id`** is the SHA-256 over every item's number, path, size, number of files, newest write, volume serial and file id, in order. Two plans with the same id list the same folders in the same state. If any planned folder changes, the id changes.

## Report

```json
{"schema":1,"command":"plan","status":"complete",
"root":"C:\\work","max_depth":64,"max_entries":5000000,"max_seconds":null,"inactive_days":30,"as_of_unix":1797250000,"top":50,
"plan_id":"3f0c2b6e9a1d47c58e2f6b0a9d4c7e1f5a8b3c6d9e0f1a2b4c5d6e7f8091a2b3",
"totals":{"items":2,"bytes":5800,"bytes_text":"5.7 KB","files":2,"tier1_items":2,"named_items":0},
"items":[
{"number":1,"path":"C:\\work\\shop\\node_modules","kind":"folder","rule":"node_modules","source":"tier-1","tier":1,"why":["regenerable","version-controlled","idle"],"size":5000,"size_text":"4.9 KB","files":1,"newest_write":134085000000000000,"idle_days":100,"manifest":"package.json","description":"Node.js dependencies","regenerate":"npm/pnpm/yarn install","volume_serial":1247345133,"file_id":"281474977105489"},
{"number":2,"path":"C:\\work\\shop\\dist","kind":"folder","rule":"dist","source":"tier-1","tier":1,"why":["regenerable","version-controlled","idle"],"size":800,"size_text":"800 B","files":1,"newest_write":134085000000000000,"idle_days":100,"manifest":"package.json","description":"Compiler/bundler output","regenerate":"build command","volume_serial":1247345133,"file_id":"281474977105502"}
],
"not_planned":{"tier1_targets":0,"tier1_bytes":0,"tier1_text":"0 B","tier2_targets":2,"tier2_bytes":3700,"tier2_text":"3.6 KB","unidentified":0},
"visited":{"directories":9,"entries":17},
"pruned":{"links":0,"not_local":0,"version_control":2,"protected":0,"beyond_depth":0},
"errors":{"access_denied":0,"disappeared":0,"other":0,"unrepresentable_paths":0,"unvisited_directories":0},
"error_samples":[],
"entry_limit_reached":false,"time_limit_reached":false,
"next":"Nothing was removed, and this version has no command that removes. ...",
"caution":"An item is a leftover folder that is tier 1 by evidence, or one that the person named. ..."}
```

The example is shortened and its `plan_id`, write times and file ids are made up.

| Member | Meaning |
| --- | --- |
| `status` | `complete`, or `partial` when something in `errors` is not zero, a tier 1 leftover could not be identified, or a limit was reached. A partial plan is still exact for the items it lists; it may list fewer than exist. |
| `root` and the settings | As in `dev scan`. |
| `plan_id` | See above. |
| `totals` | `items`, `bytes`, `bytes_text`, `files`, and how the items split: `tier1_items`, `named_items`. |
| `items[]` | See above. |
| `not_planned` | `tier1_targets`, `tier1_bytes`, `tier1_text`: tier 1 leftovers that `top` left out. `tier2_targets`, `tier2_bytes`, `tier2_text`: tier 2 leftovers that were not named. `unidentified`: tier 1 leftovers that could not be identified on disk. |
| `visited`, `pruned`, `errors`, `error_samples[]`, `entry_limit_reached`, `time_limit_reached` | As in [`dev scan`](dev-scan.md#report). |
| `next`, `caution` | What a plan is for, and what it does not promise. |

## What a plan is not

- **Not permission.** Tier 1 is a review priority from evidence. Whether a folder may go is the person's decision, item by item.
- **Not a promise of freed space.** Sizes are logical sizes.
- **Not lasting.** A plan describes folders at one moment. A folder that is written to, replaced or moved afterwards no longer matches its item.

## The step after a plan

It does not exist yet. The intended design, for when it is built:

1. An agent shows the plan as a table, and the person approves specific items by number.
2. A separate command acts only on approved items, and is a dry run unless it is told otherwise.
3. Each item is checked against the plan just before acting: same path, same folder on disk, same size, same number of files, same newest write. Anything that changed is skipped.
4. Items go to the Recycle Bin, so they can be restored.
5. Every action is appended to a log with time, path, size and result.
6. Protected locations and links are refused, a tier 2 item only counts when the person named it, and administrator rights are never asked for.
