# `cleandrive setup`

Connects CleanDrive to Claude Code, Codex and OpenCode in one command: the MCP server, the Agent Skill, and the free-space guard as hooks.

```
cleandrive setup <claude|codex|opencode|all>... --json [--project FOLDER] [--allow FOLDER]... [--allow-removal]
                 [--no-mcp] [--no-skill] [--no-hooks] [--min-free-gb N] [--remove] [--confirm]
```

Without `--confirm` it only shows what it would change. Run it once without, look at the changes, then again with `--confirm`.

## What goes where

| | Claude Code | Codex | OpenCode |
| --- | --- | --- | --- |
| MCP server | `~\.claude.json` → `mcpServers.cleandrive` | `~\.codex\config.toml` → `[mcp_servers.cleandrive]` | `~\.config\opencode\opencode.json` → `mcp` |
| Skill | `~\.claude\skills\cleandrive` | `~\.agents\skills\cleandrive` | `~\.config\opencode\skills\cleandrive` |
| Guard hooks | `~\.claude\settings.json` | `~\.codex\hooks.json` | none: OpenCode runs no command hooks |

With `--project FOLDER` the same parts go into the project: `.mcp.json`, `.claude\skills`, `.claude\settings.json`, `.codex\config.toml`, `.agents\skills`, `.codex\hooks.json`, `opencode.json` and `.opencode\skills`. `CODEX_HOME` and `XDG_CONFIG_HOME` are honoured.

- **The server** runs this very executable by its full path, so it works without `PATH`. `--allow` limits it to folders, and `--allow-removal` adds the tools that move or compress (`apply`, `restore`, `compress_apply`).
- **The skill** is the one in this repository, built into the executable, so it always matches the version you run. A different skill already installed under the name `cleandrive` is left alone.
- **The hooks** are those of [guard.md](guard.md): a warning when a session starts with little space, and a block on shell commands below `--min-free-gb` (default 2). Hooks of your own stay where they are.
- **OpenCode**: entries follow the layout the file already uses: servers directly under `mcp` in older files, under `mcp.servers` in newer ones.

## How files are changed

- Every change is worked out first. Settings that are already right are reported `unchanged`, so running it again is harmless.
- A file is copied next to itself as `<name>.cleandrive-backup-<time>` before it is changed, then replaced in one step. If it changed between being read and being written (an agent saving its settings at that moment), it is left alone and reported.
- A JSON file that is not plain JSON (comments, trailing commas, a `.jsonc` file) is never rewritten. The report gives the lines to add by hand.
- Only the entries `setup` adds are touched: the server named `cleandrive`, and hook groups that run `cleandrive ... guard --hook`.

`--remove --confirm` takes those entries out again, with backups, and moves the installed skill folders into the Recycle Bin. Your own servers, hooks and settings stay.

Each run reports `on_path`: whether the executable's folder is on `PATH`. The skill also tells agents to run `cleandrive` in a shell, which needs it on `PATH`; the MCP tools do not.

## Checked

Tested with a generated profile that already held other servers, hooks and settings: the dry run writes nothing; a confirmed run adds the server, skill and hooks and keeps everything else; backups hold the old contents; a second run changes nothing; removal leaves exactly the user's own entries; a commented file and a foreign skill are left alone; project scope writes only into the project.

On the first machine, with a scratch profile: `claude mcp list` reported the server `cleandrive` as connected, and so did `opencode mcp list` (OpenCode 2.2.6) for both file layouts. OpenCode loads its servers in the background, so the first `opencode mcp list` after it starts can show none. Codex was not installed, so its settings were checked only against its documented format.
