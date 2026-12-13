# `cleandrive volumes`

Read-only. Lists every drive letter and, for fixed drives, how full it is.

```
cleandrive volumes --json
```

`--json` is required and is the only option.

## Exit status

| Status | Meaning |
| --- | --- |
| 0 | A report was written. Read its `status`. |
| 1 | The report could not be written to stdout. |
| 2 | The arguments are not valid. stdout is empty. |

## Report

```json
{"schema":1,"command":"volumes","status":"complete",
"volumes":[
{"root":"C:\\","kind":"fixed","label":"OS","file_system":"NTFS","total_bytes":256000000000,"total_text":"238.4 GB","free_bytes":9000000000,"available_bytes":9000000000,"available_text":"8.4 GB","used_percent":96,"low_space":true},
{"root":"E:\\","kind":"removable"}
],
"unreadable_volumes":0,
"note":"Only fixed drives are asked for space. ..."}
```

| Member | Meaning |
| --- | --- |
| `status` | `complete`, or `partial` when a fixed drive did not answer. |
| `volumes[].root` | The drive root, such as `C:\`. |
| `volumes[].kind` | `fixed`, `removable`, `network`, `optical`, `ramdisk` or `unknown`. |
| `label`, `file_system` | The volume label and file system name, or `null` when empty or unknown. |
| `total_bytes`, `total_text` | Size of the volume as this user sees it, in bytes and as text such as `931.5 GB` (1024-based units, as Windows Explorer shows them). |
| `free_bytes` | Free bytes on the volume. |
| `available_bytes`, `available_text` | Free bytes this user may use, in bytes and as text. Smaller than `free_bytes` under a quota. |
| `used_percent` | `total_bytes - free_bytes` as a whole percentage of `total_bytes`, rounded down. |
| `low_space` | True when `available_bytes` is under 5 percent of `total_bytes` or under 5 GiB. |
| `unreadable_volumes` | Fixed drives that did not answer. Their space members are `null`. |

Only fixed drives are asked for their label, file system and space, so only they carry those members. A network drive can stall for a long time, and an empty card reader has nothing to report. An external USB disk normally counts as fixed; a USB stick as removable.

The numbers are a moment's reading. Free space changes while other programs run.
