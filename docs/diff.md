# Saved reports and `cleandrive diff`

A report shows one moment. Two reports of the same folder, taken some time apart, show what grew.

## Saving a report

`usage`, `dev scan`, `projects`, `caches` and `duplicates` take `--save FILE`:

```
cleandrive usage D:/ --json --save "C:/Users/me/cleandrive-scans/usage-D-2026-12-13.json"
```

- The report is written to `FILE` and to stdout, byte for byte the same: UTF-8 without a byte order mark.
- `FILE` must not exist. A saved report is never overwritten; the command then writes nothing to stdout and exits with status 1.
- Missing folders on the way to `FILE` are created.
- This is the only file any CleanDrive command writes.

Redirecting stdout into a file works as well. Windows PowerShell 5 writes such a file as UTF-16; `diff` reads that too.

## Comparing two reports

```
cleandrive diff <older report> <newer report> --json [--top N]
```

| Option | Meaning | Default |
| --- | --- | --- |
| `--json` | Required. The report is one JSON document on stdout. | |
| `--top N` | List only the N largest changes. 0 lists all. | 30 |

The two files must be reports of the same command about the same folder, drive or user profile, and the first must be the older one. `diff` reads the two files and nothing else: it does not scan.

What is compared:

| Reports of | Totals | Lists, and what identifies a row |
| --- | --- | --- |
| `usage` | `bytes`, `stale_bytes` | `folders` by path; `by_category` by kind of file |
| `dev scan` | `leftover_bytes`, `tier1_bytes` | `targets` by path; `by_rule` by rule |
| `projects` | `bytes`, `leftover_bytes` | `projects` by path, for size; `project_leftovers` by path, for leftovers |
| `caches` | `cache_bytes`, `tool_folder_bytes` | `caches` and `tool_folders` by id |
| `duplicates` | `wasted_bytes` | `groups` by SHA-256, for the space in extra copies |

| Status | Meaning |
| --- | --- |
| 0 | A comparison was written. |
| 2 | The arguments are not valid. stdout is empty. |
| 3 | A file could not be read, is not a CleanDrive report, or the two do not belong together. stderr says which; it never repeats a file name. |

## Report

```json
{"schema":1,"command":"diff","status":"complete",
"compared":"usage","subject":"C:\\work","top":30,
"older":{"as_of_unix":1000000000,"status":"complete"},
"newer":{"as_of_unix":1000864000,"status":"complete"},
"days_between":10,
"totals":[
{"name":"bytes","before":9000,"before_text":"8.8 KB","after":10700,"after_text":"10.4 KB","change":1700,"change_text":"+1.7 KB","direction":"grew"},
{"name":"stale_bytes","before":0,"before_text":"0 B","after":0,"after_text":"0 B","change":0,"change_text":"0 B","direction":"same"}
],
"changes":[
{"list":"by_category","key":"other","before":3000,"before_text":"2.9 KB","after":8700,"after_text":"8.5 KB","change":5700,"change_text":"+5.6 KB","direction":"grew"},
{"list":"folders","key":"C:\\work\\a","before":3000,"before_text":"2.9 KB","after":8000,"after_text":"7.8 KB","change":5000,"change_text":"+4.9 KB","direction":"grew"},
{"list":"folders","key":"C:\\work\\c","before":4000,"before_text":"3.9 KB","after":null,"after_text":null,"change":4000,"change_text":"-3.9 KB","direction":"disappeared"},
{"list":"folders","key":"C:\\work\\d","before":null,"before_text":null,"after":700,"after_text":"700 B","change":700,"change_text":"+700 B","direction":"appeared"}
],
"omitted":{"changes":0},
"unchanged":1,
"note":"Only what both reports list can be compared. ..."}
```

| Member | Meaning |
| --- | --- |
| `status` | `complete` only when both reports were `complete`. Otherwise `partial`: a difference may come from what one scan could not read. |
| `compared`, `subject` | The command both reports came from, and what they scanned. |
| `older`, `newer` | When each report was made (`as_of_unix`) and its own `status`. |
| `days_between` | Whole days from the older report to the newer one. |
| `totals[]` | One row per total: `name`, `before`, `after`, `change`, `direction`, and the texts. |
| `changes[]` | Every row that differs, the largest movement first; at most `top`. `list` and `key` say which row. |
| `change`, `change_text` | The size of the movement in bytes, never negative, and the same as text with a sign: `+5.6 KB` or `-3.9 KB`. |
| `direction` | `grew`, `shrank`, `appeared` (only in the newer report), `disappeared` (only in the older one), or `same` for a total that did not move. |
| `before`, `after` | The two sizes. `null` on the side where the row is missing. |
| `omitted.changes` | Changes that `top` left out. |
| `unchanged` | Rows that are in both reports with the same size. |

## What a comparison cannot show

- **Rows below the cut.** A report lists its largest rows only. A row that `appeared` may have existed before, below the cut of the older list, and a row that `disappeared` may still exist. To compare more rows, save both reports with a larger `--top`, and for `usage` with the same `--folder-depth`.
- **Why something grew.** The comparison gives sizes at two moments. It does not know what was written in between.
- **Differences in what could be read.** If a folder was unreadable in one scan and readable in the other, it shows up as a change. `status` says `partial` when either report was.
