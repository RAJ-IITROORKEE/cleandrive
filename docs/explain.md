# `cleandrive explain`

One question agents and people ask all the time: *what is this folder, and can it go?* `explain` answers it for one file or folder with everything CleanDrive knows, and a cautious verdict.

```
cleandrive explain <path> --json [--max-seconds N]
```

It reads only, accepts any path on a local lettered drive (protected ones included), and measures a folder within the time budget (default 60 seconds).

## What it looks at

| Source | When | Risk | Suggestion |
| --- | --- | --- | --- |
| `leftover` | The path, or a folder above it, matches a `dev scan` rule. It is judged exactly as `dev scan` judges it, from the folder that holds it: tier 1 or tier 2 and why. | low for tier 1, else medium | **Remove candidate** for tier 1, else **Review** |
| `cache` | It is, or lies in, one of the known caches of `caches`. | low | **Clear with its tool**, with the owner's command |
| `tool-folder` | It is a known dot-folder in the user profile. Folders that hold keys or credentials are high. | medium or high | **Review** or **Leave alone** |
| `agent` | A coding agent keeps it, with the kind of part (sessions, logs, caches, worktrees). Worktrees are high. | medium or high | **Review** |
| `toolchain` | It is a version of a toolchain family of `toolchains`, with the owner's uninstall command. | medium | **Review** |
| `windows` | It is something Windows keeps, as in `windows`, with the Windows tool that clears it. | high, or medium for the Recycle Bin and crash dumps | **Leave alone** |
| `protected` | It lies in Windows, Program Files, ProgramData or a tool's settings, and nothing above names it. | high | **Leave alone** |
| `git-data` | It is inside a `.git` folder. | high | **Keep** |
| `git` | Its repository holds uncommitted, unpushed or stashed work (high); or Git tracks it, so committed versions stay in the history (medium); or it is in a repository but not tracked, so Git holds no copy (medium). | | **Keep**, **Review** or **Look closer** |
| `policy` | A `.cleandrive.toml` keeps it. | high | **Keep** |
| `link` / `cloud-only` | It is a link (never followed; removing the link leaves its target) or its content is not on this disk. | medium | **Review** / **Leave alone** |
| `unknown` | Nothing above applies. | medium | **Look closer** |

The `verdict` is the most cautious fact: the highest risk, with its suggestion. It is a review priority, never permission to delete.

## Report

`path`, `kind` (`file`, `folder`, `windows-folder`, `link`, `cloud-only`), `link_target`, `size`, `size_text`, `files`, `idle_days`, `facts[]` (`source`, `id`, `location`, `detail`, `action`, `risk`, `suggestion`), `project` (the nearest folder with a manifest or version control, and its manifests), `git` (`repository`, `inside_git_data`, `tracked_files`, and for a folder the repository's `remote_state`, changed and untracked files and stashes), `policy` (`kept`, `ignored`), and `verdict` (`risk`, `suggestion`).

## Checked

Tested with a generated drive: an idle project's `node_modules` as tier 1 and an active one's as tier 2, a file inside a leftover, a known cache, an agent folder, a toolchain version, the Windows Installer cache, a file in `.git`, a folder a policy keeps, a junction, an unknown folder, and refusals. On the first machine, the page file, the installer cache, this repository's build output and `.git` data, a tracked source file, the Claude Code folder and the rustup toolchains were each placed correctly, in under a second each.
