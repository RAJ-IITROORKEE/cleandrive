# `cleandrive compress`

Windows can store files compressed and still let every program read them as before. `compact /exe:lzx` does this, and Windows uses it for itself (CompactOS). It is the safest way to win space: nothing is moved or deleted, paths stay the same, and a program that writes to a compressed file simply gets it back uncompressed. The cost is a little processor time when a file is read.

`compress` estimates what that would save in a folder, and with your confirmation does it or undoes it.

```
cleandrive compress <folder> --json [--min-size-kb N] [--sample-mb N] [--max-seconds N]
cleandrive compress <folder> --json --apply [--confirm] [--algorithm lzx|xpress16k|xpress8k|xpress4k] [--log FILE]
cleandrive compress <folder> --json --undo [--confirm] [--log FILE]
```

## Estimate

Read-only. Every file below the folder is listed once (links are never followed, cloud placeholders never read, and folders a policy ignores are skipped), and left alone when it:

- is media, an archive, an installer, a disk image or another format that is compressed already (`.jar`, `.docx`, `.woff2`, `.pdf` and the like), or a database, which is written to all the time;
- is smaller than `--min-size-kb` (default 8 KB). A file takes whole 4 KB clusters, so a file of one cluster or less cannot shrink. Folders of many tiny files, such as `node_modules`, therefore gain less than their size suggests;
- is sparse, encrypted or compressed by NTFS already;
- is compressed by Windows' file compression already (it takes less space than its length).

The others are sampled: up to 256 KB of a file, 4 MB per extension and `--sample-mb` (default 64) in all, in a fixed order spread over the folder. The samples are compressed in memory in 32 KB chunks with the Windows Compression API (XPRESS with Huffman coding), which does a little worse than LZX, so the estimate errs low. Each extension's ratio is applied to all of its files, rounded to whole clusters.

The report gives `files` and `bytes` by group, `estimate.takes_now`, `estimate.would_take` and `estimate.saving` (with `_text`), the 15 extensions and 20 subfolders that would save most, and `idle_days` since the newest write. A folder still being written to keeps decompressing its files, so idle folders are the ones worth compressing.

## Apply and undo

`--apply` without `--confirm` says what it would compress and changes nothing. With `--confirm`, each candidate is compressed in place by the same Windows call `compact` uses, on several threads:

- only on NTFS;
- a file another program has open for writing is skipped (`in_use`), and so is one that would not shrink (`not_beneficial`);
- the three file times are put back, so ages, plans and `apply`'s checks see the same files as before;
- `--max-seconds` stops it; a second run carries on, because compressed files are skipped.

`result` gives how many files, `takes_before`, `takes_after` and `saved_text`, measured from what Windows reports each file takes. One line per run is appended to `%LOCALAPPDATA%\CleanDrive\compressions.jsonl` (or `--log`).

`--undo --confirm` decompresses every compressed file below the folder, after checking that the drive has room for them uncompressed plus 1 GB.

Over MCP, `compress` gives the estimate. `compress_apply` exists only on a server started with `--allow-removal`, and is a dry run unless `confirm` is true.

## Checked

Tested with a generated folder on NTFS: groups and estimate, nothing changed by the estimate or a dry run, compression of six files with one held open for writing and one random file not beneficial, a read-only file compressed, the same bytes and file times afterwards, scans still counting every file at its full length, the log, and undo leaving no file compressed. On the first machine, a probe folder compressed with it was listed by `compact /q` as 6,900,210 bytes stored in 94,388; the estimate had said 500 KB, so it erred low as intended. A read-only estimate of a 8.4 GB projects folder said 4.4 GB would be saved, in 51 seconds.
