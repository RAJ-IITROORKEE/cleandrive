# `cleandrive windows`

Read-only. What Windows itself keeps on the system drive, with the Windows tool that clears each one. Everything here except the Recycle Bin and program crash dumps belongs to Windows and is cleared with Windows' own tools, never by deleting its files.

```
cleandrive windows --json [--max-seconds N] [--as-of S] [--save FILE]
```

It takes no folder and runs no other program. It needs no administrator rights; what cannot be read without them is marked `unknown` or `not_measured` instead of guessed.

## Items

| `id` | What | How it is measured | Cleared with |
| --- | --- | --- | --- |
| `recycle_bin` | The Recycle Bin of each fixed drive | as Explorer counts it, for the current user | Explorer, or Storage Sense |
| `windows_old` | A previous Windows installation | walked; partly unreadable without administrator rights | Temporary files > Previous Windows installation(s) |
| `hibernation_file` | `hiberfil.sys` | file size | `powercfg /hibernate off` or `/h /type reduced` (administrator) |
| `page_file`, `swap_file` | `pagefile.sys`, `swapfile.sys` | file size | Windows manages them (Virtual memory settings) |
| `update_cache` | `Windows\SoftwareDistribution\Download` | walked | Temporary files > Windows Update Cleanup |
| `delivery_optimization` | Delivery Optimization cache | walked; usually unreadable | Temporary files > Delivery Optimization Files |
| `memory_dump`, `minidumps` | `Windows\MEMORY.DMP`, `Windows\Minidump` | file size; walked | Temporary files > System error memory dump files |
| `crash_dumps` | `%LOCALAPPDATA%\CrashDumps` | walked | yours: delete once nobody needs them |
| `error_reports` | `ProgramData\Microsoft\Windows\WER` | walked | Temporary files > Windows error reports |
| `user_temp` | `%TEMP%` | walked; `old_bytes` counts files not written for a week | Temporary files, or Storage Sense |
| `windows_temp` | `Windows\Temp` | walked; mostly unreadable | Disk Cleanup > Clean up system files |
| `thumbnail_cache` | Explorer's thumbnail and icon cache | walked | Disk Cleanup > Thumbnails |
| `installer_cache` | `Windows\Installer` | walked | nothing: removing files from it breaks repair and uninstall |
| `component_store` | `Windows\WinSxS` | never added up, because most of its files are hard links shared with Windows itself | `Dism /Online /Cleanup-Image /AnalyzeComponentStore` (administrator) |
| `restore_points` | System Restore shadow copies | not visible without administrator rights | `vssadmin list shadowstorage`; System Protection settings |

Each item has `present` (`null` when even that cannot be known), `bytes`, `bytes_text`, `files` (items, for a Recycle Bin), `measured` (`complete`, `partial`, `unknown` or `not_measured`), `never_by_hand`, `clear_with` and `note`. The report also says whether Storage Sense is on (`storage_sense.enabled`, from the user's settings), and gives `totals.measured_bytes` and `totals.yours_bytes` (the Recycle Bins and crash dumps only).

The locations come from `SystemDrive`, `SystemRoot`, `ProgramData`, `LOCALAPPDATA` and `TEMP`.

## Checked

Tested with a generated folder mapped as a drive letter and named as the system drive: every size, `old_bytes` of the temporary folder, absent items, the component store left unmeasured, and the fixture unchanged. On the first machine the page file read 17,651,744,768 bytes, the same as Windows lists, and the whole report took about 3 seconds.
