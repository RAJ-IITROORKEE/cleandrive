# `cleandrive snapshot`, `trend` and `schedule`

How fast is each drive filling, and what is growing? One scan cannot say. `snapshot` records the free space of every fixed drive (and, if asked, where the space in some folders is) as small files in a history folder; `trend` reads them back and fits a rate; `schedule` makes Windows take a snapshot every day or week.

```
cleandrive snapshot --json [--folder FOLDER]... [--history FOLDER] [--as-of S] [--max-seconds N]
cleandrive trend --json [--history FOLDER] [--days N] [--top N]
cleandrive schedule --json [--every day|week] [--day MON..SUN] [--at HH:MM] [--folder FOLDER]... [--history FOLDER] [--name NAME] [--remove] [--confirm]
```

The history folder is `%LOCALAPPDATA%\CleanDrive\history` unless `--history` names another.

## snapshot

Writes new files and never replaces one:

| File | Holds |
| --- | --- |
| `volumes-<unix>.json` | Root, label, total, free and available bytes of every fixed drive. About 0.5 KB. |
| `usage-<folder>-<hash>-<unix>.json` | A normal `usage` report of a folder named with `--folder`, with `--top 100 --folder-depth 2`. Tens of KB. |

If a name is taken (two snapshots in one second) the new file gets `-2`, `-3` and so on. A folder that is refused is listed in `failed` with the reason, the report's `status` becomes `partial`, and the drives are still recorded. `--max-seconds` is one budget for all the usage reports together.

The answer lists `written` (kind, root, file, status), `failed` and the `drives` as they are now.

Snapshots accumulate; CleanDrive never prunes them. A year of daily snapshots of the drives alone is about 200 KB; each followed folder adds roughly 10 to 60 KB a day. Delete old files from the history folder yourself if it ever matters.

## trend

Reads `volumes-*.json` and `usage-*.json` in the history folder. Only snapshots from the `--days` (default 90) before the newest one are used. Files that are not CleanDrive snapshots are counted in `snapshots.unreadable` and make the status `partial`; other files are ignored.

Per drive, in `drives[]`:

| Member | Meaning |
| --- | --- |
| `snapshots`, `first_as_of_unix`, `last_as_of_unix`, `days_spanned` | The points used. |
| `total_bytes`, `available_first`, `available_last`, `available_text` | Size and free space at the first and last point. |
| `change_bytes`, `change_text` | Last minus first; negative when free space fell. |
| `per_day_bytes`, `per_day_text`, `per_week_text` | Least-squares slope of free space over time. `null` with fewer than two points or less than one day between them. |
| `outlook` | `filling` (it would run out within ten years at this rate), `freeing`, `steady`, or `too_little_history`. |
| `low_space_now`, `days_until_low` | Whether free space is already below what `volumes` calls low (5 GB, or a twentieth of the drive if that is more), and otherwise in how many days it would be at the fitted rate. |
| `days_until_full` | Days until no space is left at the fitted rate. `null` unless `filling`. |

Per followed folder, in `folders[]`: the oldest and newest usage report in the window, their totals and `change_text`, and up to `--top` (default 10) folder rows that moved most between them, with `direction` (`grew`, `shrank`, `appeared`, `disappeared`). This is `diff` of those two reports; see [diff.md](diff.md) for what such a comparison cannot see.

With no snapshots yet, the report says how to start.

## schedule

Without `--confirm` it only says what it would do. With `--confirm` it registers a task in Task Scheduler from a task definition (written to a temporary file, passed to `schtasks /Create /XML` and removed again):

- runs `cleandrive snapshot --json` with the given `--folder` and `--history`, as the signed-in user, without elevation, only while that user is signed in;
- starts through `%SystemRoot%\System32\conhost.exe --headless`, so no window opens;
- every day, or every week on `--day` (default Sunday), at `--at` (default 12:00);
- catches up after a run was missed while the computer was off or asleep, runs on battery, at below-normal priority, never twice at once, and is stopped after two hours.

The folders are checked like any scan root when the task is created. An existing task of the same name is never replaced: remove it first.

`--remove --confirm` deletes the task, but only if the task of that name runs `cleandrive snapshot` (directly or through the headless console host); any other task is left alone. The history files stay.

The default name is `CleanDrive Snapshot`. A name may hold letters, digits, spaces, `-`, `_` and `.`; task folders are not used.

## MCP

`snapshot` and `trend` are MCP tools. `snapshot` takes `folders` (each must lie inside the server's `--allow` folders) and `max_seconds`, and writes into the default history folder, which is CleanDrive's own and may lie outside `--allow`. `trend` takes `days` and `top` and only reads. `schedule` is only on the command line: creating a task that keeps running is the user's decision.

## Checked

Tested with fixtures: rates and days computed from generated snapshots, windows, a broken file, folder growth between two real snapshots, and a real task created, read back from Task Scheduler, refused when it exists, removed, and a foreign task of the same name left alone. On the first machine a scheduled snapshot of all of `D:\` ran from Task Scheduler with result 0 and no window.
