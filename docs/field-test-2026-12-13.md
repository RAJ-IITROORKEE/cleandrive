# Field test on real drives, 2026-12-13

The first run of CleanDrive on real drives instead of generated test trees: three NTFS volumes on the author's development machine, scanned from the drive root, read-only. This note records what was measured, what the test found wrong, and what was changed. It holds aggregate numbers only. The reports themselves contain folder names and stay on the machine.

## Setup

- Windows 11, 16 logical processors. The machine was in normal use during the test.
- `cleandrive dev scan <drive>:\ --json` with defaults: depth 64, 8 workers, the 50 largest targets per tier listed.
- Each scan was started by a small script that records wall time, CPU time and peak working set of the process, and saves the report.
- The file cache was not controlled. "Run 1" and "run 2" are two consecutive runs of the final build; both followed earlier scans, so neither is a cold start.

## Results with the final build (0.3.0)

| Volume | Entries read | Folders listed | Run 1 | Run 2 | Peak memory | Targets | Bytes in targets | Tier 1 | Report size |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | ---: |
| System drive, 323 GiB, 91% used | 174,866 | 17,373 | 1.27 s | 0.58 s | 5.1 MiB | 1,099 | 2.60 GiB | 7 targets, under 0.01 GiB | 16.6 KiB |
| External SSD, 932 GiB, 9% used | 808,131 | 104,093 | 7.72 s | 3.32 s | 6.3 MiB | 2,889 | 25.21 GiB | 115 targets, 0.95 GiB | 31.6 KiB |
| Second internal volume, 152 GiB, 78% used | 1,533,578 | 172,753 | 10.19 s | 2.95 s | 7.3 MiB | 5,698 | 28.14 GiB | 352 targets, 1.23 GiB | 29.0 KiB |

What was skipped on purpose and what failed:

| Volume | Links not followed | Version-control folders not entered | Protected folders not entered | Folders that could not be read | Status |
| --- | ---: | ---: | ---: | ---: | --- |
| System drive | 57 | 9 | 88 | 1 | `partial` |
| External SSD | 0 | 97 | 2 | 84 | `partial` |
| Second internal volume | 18,565 | 87 | 3 | 0 | `complete` |

No cloud placeholder was met on any volume, so that path is still untested on real data.

Earlier runs, for the timing picture only (build 0.2.0, before the fixes below):

- Second internal volume, first scan of the day: 20.7 s for 1.53 million entries (about 74,000 entries per second), then 1.7 s on the repeat (about 908,000 per second).
- External SSD, first scan of the day at the old default depth of 8: 7.9 s for 416,000 entries, then 1.6 s on the repeat.
- The first scan of the system drive was interrupted and its timing was lost.

The spread between runs is large. It comes from the state of the file cache and from other work on the machine, so these numbers describe this machine on this day and nothing more general.

## Checks on correctness

- **Sizes.** For 27 real targets, nine per volume and from 181 kB to 10.3 GB, a separate, plain Python walk added up the file sizes. All 27 matched the report exactly, in bytes and in file count.
- **Errors.** On the external SSD the report counted 84 folders it could not read. A separate walk found the same 84, all temporary folders of one package installer with a restrictive permission. The report said `partial` and named them.
- **Tests.** The 36 automated tests and the parity check against the legacy tool's results passed on the final build.
- **Speed.** Timed alternately against the previous build on the benchmark trees, the final build is within 3 percent on every workload.

## What the test found, and what changed

1. **Tier 1 was not trustworthy on a system drive.** Two thirds of the tier 1 bytes there belonged to installed tools: editor extensions, tool environments, a language runtime, agent data. Each has a manifest beside its `node_modules` and had not been written for a month, so the evidence rule accepted it.
   - Tier 1 now also requires the project to be under version control: a `.git`, `.svn` or `.hg` in the project folder or above it.
   - Dot-folders directly inside a user profile, such as `.vscode` or `.cargo`, are now protected like `AppData`: never searched, and refused as a scan root.
   - Result on the system drive: tier 1 went from 2,371 targets and 3.22 GiB to 7 targets, all in two project folders.
2. **The default depth of 8 was too shallow for a drive.** From a drive root it missed 1,248 deeper targets on the external SSD and left the evidence for 358 others incomplete, because their project was not fully read. The default is now 64; the entry budget is the real bound.
3. **Reports were too large for an agent.** One report listed 5,698 targets and was 1.3 MiB. A report now lists the 50 largest targets of each tier, gives the totals of what it left out, and sums every rule in `by_rule`. The same scan now produces 29 KiB.
4. **Errors had no location.** A count of 84 said nothing about where. Reports now name up to ten failed folders.

## Second round: `usage` and `duplicates`

The two commands added in 0.5.0 were run on the same three volumes later the same day, read-only, with the machine in normal use. Again only aggregate numbers are recorded here.

### `usage`, whole drives, defaults

| Volume | Entries read | Folders listed | Time | Peak memory | Bytes seen | Stale, unprotected | Folders that could not be read |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| System drive | 2,935,228 | 481,208 | 46.9 s | 23.2 MiB | 279.0 GB | 5.8 GB | 147 |
| External SSD | 822,373 | 106,988 | 5.9 s | 5.8 MiB | 86.7 GB | 18.7 GB | 86 |
| Second internal volume | 1,608,024 | 182,410 | 15.8 s | 5.7 MiB | 118.1 GB | 14.1 GB | 2 |

All three reports are `partial` because of the unreadable folders.

- **The system drive is slow and the time varies a lot.** `usage` lists the folders that `dev scan` skips, and Windows, installed software and the user profile hold 481,000 of them. Eight complete runs took between 16.3 s and 55.8 s, with 2 to 16 threads and no clear winner: 16.3 s and 29.1 s with 4 threads, 42.9 s and 46.9 s with 8, 55.8 s with 16. Other work on the machine moved the result more than the thread count did, so the default of 8 was left alone.
- **The very first run on the system drive was stopped after about three minutes** while it was still going. The cause was not established; a cold file cache is the likely one, since every later run finished. It is listed below as an open point.
- **Where the space is, on the system drive:** 149.2 GB of the 279.0 GB seen is in the user profile. `AppData` holds 66.3 GB, and three tool dot-folders hold 66.3 GB between them; one of them, the data folder of an AI coding agent, is 32.8 GB in 520,636 files. All of this is protected, so `dev scan` never looks at it and `usage` shows it for size only.

### `duplicates`, external SSD

Files of 1 MB or more: 8,687 candidates, 73.6 GB.

| Read budget | Files read in full | Groups | Extra copies | Space in extra copies | Left unverified | Time | Peak memory |
| --- | ---: | ---: | ---: | ---: | --- | ---: | ---: |
| 8 GB | 214, 8.0 GB | 51 | 151 | 5.0 GB | 1,133 sets, 20.5 GB | 25.8 s | - |
| 40 GB | 3,313, 28.5 GB | 1,174 | 2,103 | 17.4 GB | none | 37.8 s | 16.4 MiB |

144 extra names of hard-linked files were recognised and not counted. The 40 GB run read at about 750 MB per second; part of that came from the file cache, because 8 GB of the same files had been read minutes earlier.

### Checks on correctness

- **`usage` against a plain walk.** A separate Python walk of the whole external SSD added up the same 93,100,372,710 bytes in 715,299 files, the same totals for all ten top-level folders, and the same 30 largest files in the same order. It took 11.6 s; `usage` took 1.65 s with the cache warm.
- **`duplicates` against a separate finder.** On one 13 GB folder, a Python script grouped files by size, SHA-256 from `hashlib` and file identity. It found 422 groups; `duplicates` reported the same 422, with the same digest and the same files in every group. Python took 35.7 s, `duplicates` 10.3 s.
- **Digests.** For the 30 groups that waste the most on the drive, the SHA-256 of every listed file was computed again with `hashlib`. All 30 groups agreed.
- **Tests.** 69 automated tests passed on the final build, and the parity check against the legacy tool's `dev scan` results still passed.

### What the second round found, and what changed

1. **An unverified set had no size.** With a budget of 8 GB, 1,140 sets were left unread and the report gave no idea how much reading they stood for. It now gives `unverified_bytes`, so the next run can be given the budget it needs.
2. **One sample was a weak filter in principle, but not in practice here.** The first step compared only the opening 64 KiB. Files with a shared header would all go on to a full read. The step now also samples the middle and the end. On this drive that removed 7 of 1,140 sets: nearly every set that passes the first sample is a real copy.
3. **The default budget of 20 GB was too small for this drive**, which needed 28.5 GB. The default was kept, because reading 20 GB already takes minutes on a slow disk; the report says what is missing.

### Open points from the second round

- The first `usage` run on a system drive can take minutes, and nothing bounds it by time. A `--max-seconds` budget that ends the walk with a `partial` report would suit agents, whose tool calls have time limits.
- Tool dot-folders in the user profile are among the largest things on this machine and are invisible to `dev scan`. Knowing the cache layout of the common tools is the way to say something useful about them.
- `duplicates` was not run on the system drive or on a hard disk, and never against cloud placeholders.

## What this test does not show

- It is one machine, one user account, NTFS only, with a warm or partly warm cache.
- The tiers were reviewed by where the targets sit, not target by target by someone who knows each project.
- Network drives, optical drives and cloud-synced folders were not present.
- After the fixes, tier 1 is small next to tier 2 here (about 1 GiB against 25 GiB on two of the volumes), mostly because the projects were written to within the last 30 days or are not under version control. That is the cautious direction, and `--inactive-days` changes the first part, but whether 30 days is the right default is not settled by this test.
- Tools installed by cloning a repository are under version control, so their idle caches can still reach tier 1.
