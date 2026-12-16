# `cleandrive virtual`

Read-only. The space taken by virtual machines that run out of sight: the virtual disks of WSL distributions and of Docker Desktop, and what the Docker engine says its images, containers, volumes and build cache take.

```
cleandrive virtual --json [--max-seconds N] [--as-of S] [--save FILE]
```

It takes no folder and runs no `wsl` or `docker` command.

## Where it looks

| Source | How |
| --- | --- |
| WSL distributions | The registry key `HKCU\Software\Microsoft\Windows\CurrentVersion\Lxss`: each distribution's name, WSL version and folder, which holds its `ext4.vhdx`. |
| Docker Desktop | `%LOCALAPPDATA%\Docker\wsl\data\ext4.vhdx`, `disk\docker_data.vhdx`, `main\ext4.vhdx` and `distro\ext4.vhdx`. |
| The Docker engine | `GET /system/df` on the named pipe `\\.\pipe\docker_engine`, or `dockerDesktopLinuxEngine`, the same question `docker system df` asks. It is given `--max-seconds` (default 30, at most 120) to answer. |

## Report

| Member | Meaning |
| --- | --- |
| `disks[]` | Largest first: `owner` (`wsl` or `docker-desktop`), `name`, `path`, `size` (the file's length), `allocated` (what it really takes on disk; less for a sparse disk), `sparse`, `wsl_version`, `idle_days` (since the disk was last written), `compact_with`. |
| `docker.state` | `running`, `not-running`, `no-access` (the user may not talk to the engine) or `no-answer`. |
| `docker.images`, `containers`, `volumes`, `build_cache` | `count`, `active` (used by a container, running, referenced, in use), `bytes`, `reclaimable`, with texts, summed as `docker system df` sums them. |
| `docker.clear_with` | Docker's own way of removing unused data. |

`status` is `partial` only when the engine was found but did not answer in time.

## Why a virtual disk matters

A WSL or Docker virtual disk grows when Linux writes to it and, unless it is sparse, does not shrink when Linux deletes. A distribution that once held a large build keeps that size on Windows. `size` is what Windows sees; how much Linux still uses is not visible from Windows, and finding out would mean starting the distribution, which this command does not do.

`compact_with` names the owners' own steps: for WSL, `wsl --shutdown` and then `wsl --manage <name> --set-sparse true` or compacting the disk; for Docker Desktop, its own clean-up and compaction. CleanDrive runs none of them.

## Checked

On the first machine: one WSL 2 distribution, its disk reported at 38,977,667,072 bytes, exactly the length PowerShell gives, in 0.18 s. Docker was not installed there, so the engine path was tested with a recorded answer in a unit test only.
