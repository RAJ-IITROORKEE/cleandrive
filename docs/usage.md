# `cleandrive usage`

Read-only. Shows where the space in a folder or on a drive is: the largest folders, the largest files, large files that have not been written for a long time, and totals by kind of file. It never deletes, moves or changes anything, and it has no option that does.

```
cleandrive usage <folder> --json [options]
```

`<folder>` may be a folder or a drive root such as `D:\`. Write it with forward slashes (`D:/`, `"C:/work/projects"`); the reason is in [dev-scan.md](dev-scan.md).

| Option | Meaning | Default |
| --- | --- | --- |
| `--json` | Required. The report is one JSON document on stdout. | |
| `--top N` | Rows in each of the three lists, 1 to 1000. | 30 |
| `--stale-days N` | Days without a write before a file counts as stale, 1 to 36500. | 180 |
| `--folder-depth N` | Folder levels below `<folder>` that get their own total, 0 to 16. Deeper folders are still counted, in the folder above them. | 3 |
| `--save FILE` | Also write the report to `FILE`, for a later [`diff`](diff.md). `FILE` must not exist. | |
| `--as-of SECONDS` | Measure ages from this moment, in seconds since 1970-01-01 UTC, instead of now. Makes a report repeatable. | now |
| `--max-entries N` | The walk stops soon after N directory entries and reports `partial`. | 5,000,000 |
| `--max-seconds N` | The command stops soon after N seconds and reports what it saw, 0 to 86400. See [below](#the-time-budget). | no limit |
| `--workers N` | Threads, 1 to 64. | One per processor, up to 8 |
| `--` | The next argument is the folder even if it starts with `-`. | |

Exit statuses and the folders that are refused are the same as for [`dev scan`](dev-scan.md#exit-status).

## How it differs from `dev scan`

`dev scan` looks for folders with known names and judges them. `usage` judges nothing: it measures everything it is allowed to read and ranks it.

- It **does** walk `Windows`, `Program Files`, `ProgramData`, `AppData` and the dot-folders in a user profile, because that is often where the space went. Their folders and files are marked `"protected": true`. They are shown for size only and are never listed as stale files.
- It **does** enter `.git`, `.svn` and `.hg`, so a repository's history is part of its folder's size.
- A file that Windows marks as its own (hidden and system, such as `pagefile.sys`) is also `protected`.
- A protected location can be measured from above, but it is refused as `<folder>` itself. To see inside one, scan the drive with a larger `--folder-depth`.

What stays the same: every folder is listed once, no file is opened, links and junctions are counted and never followed, and files that are not stored on the local disk are counted and not sized.

## Report

```json
{"schema":1,"command":"usage","status":"complete",
"root":"C:\\work\\projects","stale_days":180,"as_of_unix":1797170001,"top":3,"folder_depth":1,"max_entries":5000000,"max_seconds":null,
"totals":{"files":18,"bytes":50194384,"bytes_text":"47.9 MB"},
"folders":[
{"path":"C:\\work\\projects\\new-site","size":15708860,"size_text":"15.0 MB","files":4,"depth":1,"idle_days":2,"share_percent":31,"protected":false},
{"path":"C:\\work\\projects\\ml-notebooks","size":12092616,"size_text":"11.5 MB","files":4,"depth":1,"idle_days":340,"share_percent":24,"protected":false},
{"path":"C:\\work\\projects\\old-shop","size":9723480,"size_text":"9.3 MB","files":5,"depth":1,"idle_days":212,"share_percent":19,"protected":false}
],
"largest_files":[
{"path":"C:\\work\\projects\\ml-notebooks\\.venv\\Lib\\site-packages\\numpy\\core.pyd","size":12046336,"size_text":"11.5 MB","category":"program","idle_days":340,"protected":false},
{"path":"C:\\work\\projects\\new-site\\node_modules\\next\\dist\\server.js","size":10256384,"size_text":"9.8 MB","category":"code","idle_days":2,"protected":false},
{"path":"C:\\work\\projects\\old-shop-backup\\site.zip","size":7749632,"size_text":"7.4 MB","category":"archive","idle_days":500,"protected":false}
],
"stale_files":[
{"path":"C:\\work\\projects\\ml-notebooks\\.venv\\Lib\\site-packages\\numpy\\core.pyd","size":12046336,"size_text":"11.5 MB","category":"program","idle_days":340},
{"path":"C:\\work\\projects\\old-shop-backup\\site.zip","size":7749632,"size_text":"7.4 MB","category":"archive","idle_days":500},
{"path":"C:\\work\\projects\\old-shop\\node_modules\\react\\index.js","size":6598656,"size_text":"6.3 MB","category":"code","idle_days":212}
],
"stale_totals":{"files":12,"bytes":34477332,"bytes_text":"32.9 MB"},
"by_category":{
"archive":{"files":1,"bytes":7749632,"bytes_text":"7.4 MB","stale_files":1,"stale_bytes":7749632,"stale_text":"7.4 MB"},
"code":{"files":13,"bytes":24909576,"bytes_text":"23.8 MB","stale_files":8,"stale_bytes":14640204,"stale_text":"14.0 MB"},
"program":{"files":1,"bytes":12046336,"bytes_text":"11.5 MB","stale_files":1,"stale_bytes":12046336,"stale_text":"11.5 MB"}
},
"visited":{"directories":31,"entries":48},
"pruned":{"links":0,"not_local":0},
"protected_locations":0,
"errors":{"access_denied":0,"disappeared":0,"other":0,"unrepresentable_paths":0,"unvisited_directories":0},
"error_samples":[],
"entry_limit_reached":false,"time_limit_reached":false,
"caution":"Sizes are logical bytes of the files seen. ..."}
```

| Member | Meaning |
| --- | --- |
| `status` | `complete`, or `partial` when something in `errors` is not zero or a limit was reached. With `partial`, every number describes only what was seen. |
| `root`, `stale_days`, `as_of_unix`, `top`, `folder_depth`, `max_entries`, `max_seconds` | The folder and the settings that were used. `max_seconds` is `null` when no time budget was set. |
| `totals` | Every file seen below `root`: `files`, `bytes`, `bytes_text`. |
| `folders[]` | The `top` largest folders down to `folder_depth` levels, largest first. `size` and `files` cover everything below the folder. `depth` is its level below `root`. `idle_days` is whole days since the newest write anywhere below it, or `null` for a folder without files. `share_percent` is its whole-number share of `totals.bytes`. A folder and the folder above it are both listed, so the rows do not add up to the total. |
| `largest_files[]` | The `top` largest files anywhere: `path`, `size`, `size_text`, `category`, `idle_days`, `protected`. |
| `stale_files[]` | The `top` largest unprotected files that were not written for `stale_days`. Same members without `protected`. |
| `stale_totals` | All stale, unprotected files, listed or not: `files`, `bytes`, `bytes_text`. |
| `by_category` | For each kind of file that occurred: `files`, `bytes`, `bytes_text`, and the stale part: `stale_files`, `stale_bytes`, `stale_text`. |
| `visited` | `directories` listed and `entries` seen. |
| `pruned` | `links` not followed and `not_local` entries not sized. These do not make a report partial. |
| `protected_locations` | How many protected locations were met. They were measured, and their content is flagged. |
| `errors`, `error_samples[]` | As in [`dev scan`](dev-scan.md#report). |
| `entry_limit_reached`, `time_limit_reached` | Which budget, if any, stopped the walk early. |

`idle_days` is whole days since the file's last write, or `null` when the file has no usable write time. Equal sizes are listed in path order, so a report does not depend on how the work was spread over threads.

## Categories

A category comes from the file extension alone, ignoring letter case. It helps to see where space went. It says nothing about whether a file is needed.

| Category | Extensions |
| --- | --- |
| `video` | mp4, mkv, avi, mov, wmv, webm, m4v, flv, mpg, mpeg |
| `audio` | mp3, wav, flac, aac, ogg, m4a, wma |
| `image` | jpg, jpeg, png, gif, bmp, tif, tiff, webp, heic, psd, svg, ico, raw |
| `archive` | zip, 7z, rar, tar, gz, tgz, bz2, xz, zst, cab |
| `installer` | msi, msix, msixbundle, appx, appxbundle, msu, dmg, pkg, deb, rpm, apk |
| `disk-image` | iso, img, vhd, vhdx, vmdk, vdi, qcow2, wim, esd |
| `model` | safetensors, gguf, ggml, ckpt, pt, pth, onnx, h5, tflite, pb |
| `database` | db, sqlite, sqlite3, mdf, ldf, mdb, accdb |
| `log-or-dump` | log, dmp, mdmp, hprof, etl |
| `document` | pdf, doc, docx, xls, xlsx, ppt, pptx, txt, md, odt, csv, rtf |
| `code` | rs, js, ts, tsx, jsx, mjs, py, java, c, cc, cpp, h, hpp, cs, go, rb, php, swift, kt, html, css, scss, json, yaml, yml, toml, xml, sh, ps1, bat, cmd, sql, ipynb |
| `program` | exe, dll, sys, pyd, so, lib, obj, pdb, o, a, jar, class, wasm, node, rlib |
| `other` | everything else, and names without an extension |

`.exe` is `program`, not `installer`: the extension cannot tell a downloaded setup program from an installed one.

## What the report cannot show

- **Stale means not written, nothing more.** A film, a photo or a reference document is written once and read for years. A stale file may be the most valuable one on the disk.
- **A copied or unpacked file keeps its old date**, so a file that arrived yesterday can look years old.
- **Sizes are logical sizes.** A hard-linked file counts once per name, and a compressed or sparse file counts at full length. A total can therefore be larger than the space the drive reports as used.
- **Stale files overlap with `dev scan`.** Files inside an old `node_modules` are stale files too. For development leftovers, `dev scan` gives the better answer, because it judges the folder as a whole.
- **Unreadable folders are missing from every number.** Without administrator rights some folders cannot be listed; the report says `partial` and names up to ten of them.

## The time budget

A scan that is still running when the caller gives up is lost entirely. `--max-seconds N` makes the command stop by itself: it finishes the folder it is listing, reads nothing further, and writes a normal report with `"status":"partial"` and `"time_limit_reached":true`. Whatever was not read is counted in `errors.unvisited_directories`. Set N a little below the time limit of whatever started the command; an agent's tool call often has one of 60 or 120 seconds.

## Speed

A walk has to list every folder, including the several hundred thousand that Windows itself keeps, so a system drive takes far longer than with `dev scan`, which skips them. Measurements are in the [field test](field-test-2026-12-13.md#second-round-usage-and-duplicates).
