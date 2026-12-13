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

## What this test does not show

- It is one machine, one user account, NTFS only, with a warm or partly warm cache.
- The tiers were reviewed by where the targets sit, not target by target by someone who knows each project.
- Network drives, optical drives and cloud-synced folders were not present.
- After the fixes, tier 1 is small next to tier 2 here (about 1 GiB against 25 GiB on two of the volumes), mostly because the projects were written to within the last 30 days or are not under version control. That is the cautious direction, and `--inactive-days` changes the first part, but whether 30 days is the right default is not settled by this test.
- Tools installed by cloning a repository are under version control, so their idle caches can still reach tier 1.
