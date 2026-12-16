# `cleandrive archive`

For a project you are done with but want to keep. It packs the project into one ZIP file without what can be rebuilt (dependency folders, build output, caches), checks the archive by reading every entry back, and only then, if you ask, moves the original into the Recycle Bin.

```
cleandrive archive <project> --json [--to FOLDER] [--include-leftovers] [--max-seconds N]
cleandrive archive <project> --json --confirm [--move-original] [--to FOLDER] [--log FILE]
```

## What goes in

- Every file of the project, including `.git`: the history is often the part that exists nowhere else.
- Empty folders, so the layout comes back as it was.
- **Left out:** the leftovers that `dev scan` finds in the project and that regenerate (`node_modules`, `target`, `.venv`, `dist`, caches). The report lists them with their sizes. `--include-leftovers` packs them too.
- **Not packed:** links and junctions (never followed), cloud-only files (never downloaded), and anything unreadable. They are counted in `not_packed`.

The archive is named `<project>-<YYYY-MM-DD>.zip` after the local date, in `--to` or next to the project. An existing file is never replaced; a second archive the same day gets `-2`. It cannot be written inside the project.

## How it is written and checked

- Text and code are compressed with DEFLATE, several files at a time on separate cores. Formats that are compressed already (images, video, archives, installers) are stored as they are. Large files and archives use ZIP64.
- Names are UTF-8. Each entry carries its local time for every ZIP reader, and the exact NTFS times for readers that keep them.
- It is written as `<name>.zip.partial`. A file that changes while it is packed stops the run.
- When it is finished, the archive is read back: the central directory, then every entry inflated again, with its CRC-32 and size compared to what was written. Only then is it renamed to `.zip`. If anything fails, the partial file is removed and nothing else happens.

Explorer, `tar` and every common ZIP tool open it. The left-out leftovers come back with the project's own install or build command, such as `npm install` or `cargo build`.

## Moving the original

`--move-original` (with `--confirm`) moves the project into the Recycle Bin of its drive after the archive has been checked, with the same steps as [`apply`](apply.md):

- The folder is recorded before the archive is written, and moved only if it is still the same folder, with the same size, number of files and newest write.
- It is refused while a program holds one of its files open.
- The move is logged, so `cleandrive restore --entry N --confirm --json` puts it back, and so does Explorer.

It is refused, and the archive kept, when the archive lacks part of the project (links, cloud-only or unreadable files), or when a [policy](policy.md) keeps the project.

The report also gives the repository's branch, whether its commits reached a remote, changed and untracked files, and stashes. Uncommitted work is in the archive, but it is worth knowing before the original goes.

## Report

`packs` (files, empty folders, bytes), `left_out` (the leftovers with path, rule and size), `not_packed`, `repository`, `archive` (the path), `result` (`written`, `archive_bytes`, `remaining_percent`, `verified`, `verified_entries`) and `original` (`moved`, `moved_to`, `log_entry`, or `reason`).

Over MCP, `archive` gives the dry run. `archive_apply` exists only on a server started with `--allow-removal`.

## Checked

Tested with generated projects: what is packed and left out, nothing written by a dry run, the archive extracted by Windows' own `tar` giving every file byte for byte with times within two seconds, non-ASCII names, an empty folder, leftovers packed on request, a second archive getting a new name, the original kept when a junction or a policy is in the way, and moved to the Recycle Bin and restored otherwise. A unit test writes 70,001 entries to force the ZIP64 records and reads them back; another checks the compressor against two separate inflaters. On the first machine, a generated project with a real Git repository was extracted identically by both `tar` and PowerShell's `Expand-Archive`, and `git log` worked in the copy. A real build folder of 1,363 files and 703 MB became a 187 MB archive in 12 seconds, check included, with the compression spread over the processor's cores; Windows' `tar` extracted all 1,363 files byte for byte.
