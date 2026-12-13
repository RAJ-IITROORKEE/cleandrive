# `cleandrive duplicates`

Read-only. Finds files that hold exactly the same bytes, and reports how much space the extra copies take. It never deletes, moves, links or changes anything, and it has no option that does.

```
cleandrive duplicates <folder> --json [options]
```

`<folder>` may be a folder or a drive root such as `D:\`. Write it with forward slashes (`D:/`, `"C:/work/projects"`); the reason is in [dev-scan.md](dev-scan.md).

| Option | Meaning | Default |
| --- | --- | --- |
| `--json` | Required. The report is one JSON document on stdout. | |
| `--min-size-kb N` | Ignore files smaller than N KB, 1 to 1073741824. | 1024 (1 MB) |
| `--top N` | List only the N groups that waste the most; the rest are summed in `omitted`. 0 lists all. | 30 |
| `--max-read-mb N` | Stop comparing before more than N MB would be read in full, 1 to 16777216. | 20480 (20 GB) |
| `--save FILE` | Also write the report to `FILE`, for a later [`diff`](diff.md). `FILE` must not exist. | |
| `--as-of SECONDS` | Measure ages from this moment, in seconds since 1970-01-01 UTC, instead of now. Makes a report repeatable. | now |
| `--max-entries N` | The walk stops soon after N directory entries and reports `partial`. | 5,000,000 |
| `--max-seconds N` | The command stops soon after N seconds and reports what it saw, 0 to 86400. See [below](#the-time-budget). | no limit |
| `--workers N` | Threads, 1 to 64. | One per processor, up to 8 |
| `--` | The next argument is the folder even if it starts with `-`. | |

Exit statuses and the folders that are refused are the same as for [`dev scan`](dev-scan.md#exit-status).

## How files are compared

Two files are duplicates when they have the same size and the same SHA-256.

1. **List.** The tree is walked as in [`usage`](usage.md). Every unprotected file of at least the smallest size is remembered. Nothing is opened yet.
2. **Size.** A file whose size no other file has cannot have a copy. It is never opened.
3. **Samples.** Of each remaining file, three samples of 64 KiB are read: its opening, its middle and its end. Files whose samples differ are not copies. At this step two names of one file (hard links) are recognised by their file identity and counted once, because they share their storage and waste nothing.
4. **Whole file.** Files that still match are read from start to end and their SHA-256 is compared. Sets are read in the order of the space they could waste, largest first, until the next set would exceed `--max-read-mb`. A set that does not fit is counted in `skipped.unverified_sets`, and a smaller one after it is still tried.

This is the only CleanDrive command that reads file contents. It only reads them. Nothing about the contents leaves the program except the SHA-256 of each group.

Left out on purpose:

- files in protected locations (`Windows`, `Program Files`, `ProgramData`, `AppData`, dot-folders in a user profile) and files Windows marks as its own. Installed software ships many identical files, and none of them is the user's to tidy;
- links, junctions and files that are not stored on the local disk;
- files smaller than `--min-size-kb`, and empty files.

## Report

```json
{"schema":1,"command":"duplicates","status":"complete",
"root":"D:\\data","min_size":1048576,"min_size_text":"1.0 MB","top":30,"max_read_bytes":21474836480,"as_of_unix":1797170014,"max_entries":5000000,"max_seconds":null,
"totals":{"groups":2,"extra_copies":3,"wasted_bytes":8500000,"wasted_text":"8.1 MB"},
"groups":[
{"size":3200000,"size_text":"3.1 MB","copies":3,"wasted_bytes":6400000,"wasted_text":"6.1 MB","sha256":"92948d206767439257c53560fc84abe4823c08b6eb31afce2b25e50efd8a247c","files":[
 {"path":"D:\\data\\backup\\setup-1.2.exe","idle_days":300},
 {"path":"D:\\data\\downloads\\setup-1.2 (1).exe","idle_days":419},
 {"path":"D:\\data\\downloads\\setup-1.2.exe","idle_days":420}],"more_files":0},
{"size":2100000,"size_text":"2.0 MB","copies":2,"wasted_bytes":2100000,"wasted_text":"2.0 MB","sha256":"e0ac19852d01f25c5c886651582f6cc12826d5e7e790307274cc383110f6c668","files":[
 {"path":"D:\\data\\phone-backup\\trip.mp4","idle_days":35},
 {"path":"D:\\data\\photos\\trip.mp4","idle_days":800}],"more_files":0}
],
"omitted":{"groups":0,"wasted_bytes":0,"wasted_text":"0 B"},
"read":{"candidate_files":6,"candidate_bytes":15900000,"candidate_text":"15.2 MB","hashed_files":5,"hashed_bytes":13800000,"hashed_text":"13.2 MB"},
"skipped":{"hard_links":0,"changed_files":0,"unverified_sets":0,"unverified_bytes":0,"unverified_text":"0 B","out_of_time_files":0},
"visited":{"directories":5,"entries":10},
"pruned":{"links":0,"not_local":0,"protected":0},
"errors":{"access_denied":0,"disappeared":0,"other":0,"unrepresentable_paths":0,"unvisited_directories":0},
"error_samples":[],
"read_limit_reached":false,"candidate_limit_reached":false,"entry_limit_reached":false,"time_limit_reached":false,
"caution":"Files in a group have the same size and the same SHA-256, ..."}
```

| Member | Meaning |
| --- | --- |
| `status` | `complete`, or `partial` when something in `errors` is not zero, a file changed while it was read, or one of the four limits at the end was reached. With `partial`, more duplicates may exist than are reported. A group that is reported is always verified. |
| `root`, `min_size`, `min_size_text`, `top`, `max_read_bytes`, `as_of_unix`, `max_entries`, `max_seconds` | The folder and the settings that were used. `max_seconds` is `null` when no time budget was set. |
| `totals` | Over all groups, listed or not: `groups`, `extra_copies` (every copy beyond the first of its group), `wasted_bytes`, `wasted_text`. |
| `groups[]` | At most `top` groups, the one with the most wasted space first. `size` is one copy; `copies` is how many files hold it; `wasted_bytes` is `size` times the copies beyond the first; `sha256` identifies the content. |
| `groups[].files[]` | Up to 20 files of the group in path order, each with `path` and `idle_days` (whole days since its last write). `more_files` counts the rest. |
| `omitted` | The groups that `top` left out: `groups`, `wasted_bytes`, `wasted_text`. |
| `read` | `candidate_files` and `candidate_bytes`: files of at least the smallest size. `hashed_files` and `hashed_bytes`: files read from start to end. |
| `skipped.hard_links` | Extra names of a file that was already counted under another name. |
| `skipped.changed_files` | Files whose size changed between being listed and being read. They are in no group. |
| `skipped.unverified_sets`, `unverified_bytes`, `unverified_text` | Sets of files that matched in size and samples but were not read in full, and the bytes reading them would take. Raise `--max-read-mb` by at least that much to settle them. |
| `skipped.out_of_time_files` | Files that were not compared because the time budget ran out. |
| `visited`, `pruned` | As in [`usage`](usage.md#report); `pruned.protected` counts the protected locations whose files were left out. |
| `errors`, `error_samples[]` | Folders that could not be listed and files that could not be opened or read. |
| `read_limit_reached` | True when `--max-read-mb` left at least one set unverified. |
| `candidate_limit_reached` | True when more than 500,000 files qualified; the files beyond that were not compared. Raise `--min-size-kb`. |
| `entry_limit_reached` | True when `--max-entries` stopped the walk early. |
| `time_limit_reached` | True when `--max-seconds` stopped the walk or left files uncompared. |

## What the report cannot show

- **Which copy is the one in use.** The report gives every copy's path and age and stops there.
- **Whether a copy is unneeded.** Two projects may each need their own copy of a library, and a backup is a duplicate on purpose. A copy on another drive is not seen at all, because one run covers one folder or drive.
- **The space that removing a copy would free.** `wasted_bytes` is a logical size. On a volume with compression or block cloning the real saving can be smaller.
- **Similar files.** Two encodings of one film, or a photo and its edited version, are different bytes and are not reported.

## What reading the files touches

Reading a file changes none of its content, size or write time; the tests compare the tree before and after. Windows may update a file's last-access time when it is read, depending on a system setting. CleanDrive does not use that time for anything.

Reading takes as long as the disk takes to deliver the bytes. Measurements are in the [field test](field-test-2026-12-13.md#second-round-usage-and-duplicates).

## The time budget

A scan that is still running when the caller gives up is lost entirely. `--max-seconds N` makes the command stop by itself: it finishes the folder it is listing, reads nothing further, and writes a normal report with `"status":"partial"` and `"time_limit_reached":true`. Whatever was not read is counted in `errors.unvisited_directories`. Set N a little below the time limit of whatever started the command; an agent's tool call often has one of 60 or 120 seconds.

For `duplicates` the budget also covers reading: no file is opened after it has passed, and a file that is being read is given up. Those files are counted in `skipped.out_of_time_files`, and every group that is reported is still verified.
