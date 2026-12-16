# `cleandrive apply` and `cleandrive restore`

The only commands that change anything on disk. `apply` moves the folders of a saved [plan](plan.md) that a person approved, by item number, out of the way. `restore` puts one back. **Nothing is ever deleted**: a folder is renamed into the Recycle Bin of its own volume, or into a holding folder the person chose, and a rename on one volume never copies and either happens whole or not at all.

```
cleandrive plan <folder> --json --save <plan file>
cleandrive apply <plan file> --plan-id ID --items LIST --json            # dry run
cleandrive apply <plan file> --plan-id ID --items LIST --json --confirm  # moves
cleandrive restore --entry N --json [--confirm]
```

## `apply`

| Option | Meaning | Default |
| --- | --- | --- |
| `<plan file>` | A plan saved with `plan --save`. | required |
| `--plan-id ID` | The plan id the person saw: the whole id or at least its first 12 characters. | required |
| `--items LIST` | The approved item numbers, such as `1,3,5-7`. | required |
| `--json` | Required. | |
| `--confirm` | Really move them. Without it, nothing changes and the answer says what would happen. | dry run |
| `--holding FOLDER` | Move them into this folder, on the same drive, instead of the Recycle Bin. | Recycle Bin |
| `--log FILE` | Append to this log. | `%LOCALAPPDATA%\CleanDrive\removals.jsonl` |
| `--within FOLDER` | Skip every item outside this folder. May be repeated. | no limit |

| Status | Meaning |
| --- | --- |
| 0 | An answer was written. Each item says what happened to it. |
| 2 | The arguments are not valid. |
| 3 | Nothing was moved: the plan file is not a CleanDrive plan, was changed after it was made, does not match `--plan-id`, or an item number is not in it. |

### What is checked

Before anything else, the plan file must still match its own `plan_id`. An edited plan, such as one with a changed size or path, is refused as a whole.

Then, for each approved item, just before it moves:

1. **Allowed:** it lies inside a `--within` folder, when any were given; it is not in a protected location; neither it nor a folder above it is a link; it is on a local drive.
2. **The same folder:** the path refers to the same folder on disk as when the plan was made (same volume serial and file id). A folder that was deleted and made again under the same name is skipped as `replaced`.
3. **Unchanged:** its size, number of files and newest write are exactly those in the plan, counted as `dev scan` counts them. Anything written to it since is `changed`.
4. **Fully readable:** every folder inside could be listed.
5. **Not in use:** no running program holds one of its files open, according to the Windows Restart Manager. The programs are named in `in_use_by`. A folder of more than 250,000 files is not checked and not moved.

An item that fails a check is skipped and nothing about it changes. The others still move.

### Where folders go

**Recycle Bin (default).** The folder is renamed into `<drive>:\$Recycle.Bin\<your user id>\$R…`, and a `$I…` record beside it holds its original path, size and the time, in the layout Windows 10 and 11 use. Explorer shows it in the Recycle Bin with its original location and can restore it; emptying the Recycle Bin deletes it for good, as for anything else. If the volume has no Recycle Bin folder for the current user yet, the item is skipped as `no-recycle-bin`; deleting any file on that drive once in Explorer creates it, or use `--holding`.

**Holding folder.** The folder is renamed into the holding folder as `<number>-<name>`. The holding folder must be on the same drive, and must not be protected or a link.

### Answer

```json
{"schema":1,"command":"apply","status":"partial","mode":"holding","confirmed":true,
"plan_id":"3f0c2b6e…","destination":"C:\\cleandrive-holding","log":"C:\\Users\\me\\AppData\\Local\\CleanDrive\\removals.jsonl",
"totals":{"selected":2,"moved":1,"skipped":1,"bytes":5700,"bytes_text":"5.6 KB"},
"items":[
{"number":1,"path":"C:\\work\\shop\\node_modules","size":5700,"size_text":"5.6 KB","result":"moved","reason":null,"detail":null,"in_use_by":[],"inside":{"links":0,"not_local":0,"protected":0},"moved_to":"C:\\cleandrive-holding\\1-node_modules","log_entry":1,"log_error":false},
{"number":2,"path":"C:\\work\\shop\\dist","size":800,"size_text":"800 B","result":"skipped","reason":"in-use","detail":"a running program has files in it open","in_use_by":[{"process_id":4120,"name":"Node.js JavaScript Runtime"}],"inside":{"links":0,"not_local":0,"protected":0},"moved_to":null,"log_entry":null,"log_error":false}
],
"next":"Moved folders can be put back with `cleandrive restore --entry N` ..."}
```

| Member | Meaning |
| --- | --- |
| `status` | `complete` when every selected item moved (or would move, in a dry run); `partial` when any was skipped. |
| `mode` | `dry-run`, `recycle-bin` or `holding`. |
| `totals` | `selected`, `moved` (or `would_move` in a dry run), `skipped`, and the bytes that moved. |
| `items[].result` | `moved`, `would-move` or `skipped`. |
| `items[].reason` | Why it was skipped: `outside-allowed`, `refused`, `not-found`, `replaced`, `changed`, `incomplete`, `in-use`, `in-use-unchecked`, `no-recycle-bin`, `move-failed`. `detail` says it in words. |
| `items[].inside` | Links, cloud placeholders and folders marked hidden and system inside it. They move with the folder and are not counted in its size. |
| `items[].moved_to`, `log_entry` | Where it went and the number of its log entry, for `restore`. |
| `items[].log_error` | True when the folder moved but the log could not be written. It is still in the Recycle Bin or the holding folder. |

### The log

One JSON object per line, appended and never rewritten: `{"action":"moved","time_unix":…,"plan_id":…,"number":…,"path":…,"size":…,"files":…,"moved_to":…,"recycle_info":…}`, and `{"action":"restored","entry":N,…}` after a restore. An entry's number is its line number, from 1. Dry runs are not logged.

## `restore`

| Option | Meaning |
| --- | --- |
| `--entry N` | The log entry of the move. Required. |
| `--json` | Required. |
| `--confirm` | Really move it back. Without it the answer only says whether it can. |
| `--log FILE` | The log to read, if not the default. |

It is skipped, with `detail` saying why, when the moved folder is no longer where it was put (for example the Recycle Bin was emptied, or it was restored from Explorer), when something already exists at the original path, or when the folder above the original path is gone. An entry that was already restored is refused. After a restore from the Recycle Bin, its `$I` record is removed too.

## What this does not protect against

- **Emptying the Recycle Bin.** After that the folder is gone, as with anything deleted in Explorer.
- **A change in the moment between the last check and the move.** The window is milliseconds, and the move is a rename, so the folder stays complete wherever it ends up.
- **A program that does not keep its files open.** A dev server that reads files only when it needs them is not seen by the Restart Manager.
- **Judgement.** Tier 1 is a review priority. Which items go is the person's decision.

## Through MCP

The `apply` and `restore` tools exist only on a server started with `cleandrive mcp --allow-removal`. They are marked `destructiveHint: true`, so a client asks before each call. With `--allow`, the plan file, the holding folder and every item must lie in an allowed folder. See [mcp.md](mcp.md).
