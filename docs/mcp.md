# `cleandrive mcp`

Serves the CleanDrive commands as tools of a [Model Context Protocol](https://modelcontextprotocol.io) server, for agents that call tools instead of running a shell.

```
cleandrive mcp [--allow FOLDER]... [--allow-removal]
```

It speaks JSON-RPC 2.0 over stdin and stdout, one message per line, and runs until stdin closes. It opens no network connection and keeps no state between calls.

## Setting it up

The server is the same executable. Tell the client to start `cleandrive` with the single argument `mcp`.

Claude Code:

```
claude mcp add cleandrive -- cleandrive mcp
```

Clients that read a JSON configuration (the exact file and outer member differ per client):

```json
{
  "mcpServers": {
    "cleandrive": { "command": "cleandrive", "args": ["mcp"] }
  }
}
```

Give the full path of `cleandrive.exe` when it is not on `PATH`.

## Limiting the server to folders

Without a limit, an agent can ask for a scan of any folder or drive the commands accept. In a test, an agent that was told only "my disk is full, clean it up" scanned the system drive without asking, and a scan puts the names of the largest files and folders into the agent's context. To decide beforehand what an agent may look at, start the server with `--allow`:

```
claude mcp add cleandrive -- cleandrive mcp --allow D:/work --allow E:/
```

```json
{ "command": "cleandrive", "args": ["mcp", "--allow", "D:/work", "--allow", "E:/"] }
```

- Every path a tool is given must lie inside an allowed folder: the folder to scan, a folder named for a plan, the two reports of a `diff`, the folders of a `snapshot`, and the file `save_report` writes. `.` and `..` are resolved before the check, and letter case does not matter.
- A path outside gets a tool result with `isError: true` and the text "this server is limited to certain folders, and the path is not inside one". Nothing is read or written.
- `caches`, `agents` and `toolchains` look at the user profile and are refused unless the profile lies inside an allowed folder; `windows` is refused unless the system drive is allowed.
- `volumes` names no folder and stays available.
- Links are never followed by any command, so a link inside an allowed folder does not lead out of it.

## Tools

Every tool returns one text item: the same JSON report the command of the same name writes. The members are described in the documentation of each command.

| Tool | Runs | Arguments |
| --- | --- | --- |
| `volumes` | [`volumes`](volumes.md) | none |
| `explain` | [`explain`](explain.md) | `path`*, `max_seconds` |
| `usage` | [`usage`](usage.md) | `folder`*, `top`, `stale_days`, `folder_depth`, `max_seconds` |
| `dev_scan` | [`dev scan`](dev-scan.md) | `folder`*, `top`, `inactive_days`, `depth`, `max_seconds` |
| `projects` | [`projects`](projects.md) | `folder`*, `top`, `inactive_days`, `depth`, `max_seconds` |
| `repos` | [`repos`](repos.md) | `folder`*, `top`, `depth`, `max_seconds` |
| `plan` | [`plan`](plan.md) | `folder`*, `include` (a list of paths), `top`, `inactive_days`, `max_seconds` |
| `caches` | [`caches`](caches.md) | `top`, `max_seconds` |
| `agents` | [`agents`](agents.md) | `top`, `max_seconds` |
| `virtual` | [`virtual`](virtual.md) | `max_seconds` |
| `toolchains` | [`toolchains`](toolchains.md) | `max_seconds` |
| `windows` | [`windows`](windows.md) | `max_seconds` |
| `duplicates` | [`duplicates`](duplicates.md) | `folder`*, `min_size_kb`, `top`, `max_read_mb`, `max_seconds` |
| `diff` | [`diff`](diff.md) | `older`*, `newer`*, `top` |
| `snapshot` | [`snapshot`](history.md) | `folders` (a list of paths), `max_seconds` |
| `trend` | [`trend`](history.md) | `days`, `top` |
| `guard` | [`guard`](guard.md) | `drive`, `min_free_gb`, `min_free_percent` |
| `policy` | [`policy`](policy.md) | `folder` |
| `compress` | [`compress`](compress.md) | `folder`*, `min_size_kb`, `max_seconds` |
| `compress_apply` | [`compress --apply`/`--undo`](compress.md), only with `--allow-removal` | `folder`*, `undo`, `confirm`, `algorithm`, `max_seconds` |
| `archive` | [`archive`](archive.md), dry run | `folder`*, `to` |
| `archive_apply` | [`archive --confirm`](archive.md), only with `--allow-removal` | `folder`*, `to`, `confirm`, `move_original`, `max_seconds` |
| `save_report` | one of the scans with `--save` | `report`*, `file`*, `folder`, `max_seconds` |
| `apply` | [`apply`](apply.md), only with `--allow-removal` | `plan_file`*, `plan_id`*, `items`*, `confirm`, `holding` |
| `restore` | [`restore`](apply.md), only with `--allow-removal` | `entry`*, `confirm` |

\* required. `folder` and the file arguments are absolute paths; forward slashes are accepted.

- **Every other tool only reads** and is marked `readOnlyHint: true`. That includes `plan`: making a plan removes nothing.
- **`apply` and `restore` exist only on a server started with `--allow-removal`.** They move approved plan items into the Recycle Bin and back, as [apply.md](apply.md) describes, and are marked `destructiveHint: true` so that a client asks before each call. With `--allow`, the plan file, the holding folder and every item must lie in an allowed folder.
- **`save_report` writes one new file**, the report, and never replaces an existing one. It is marked `readOnlyHint: false`, `destructiveHint: false`. Its `report` argument is `usage`, `repos`, `dev_scan`, `projects`, `plan`, `caches`, `agents`, `toolchains`, `windows` or `duplicates`; the scan runs with its default options.
- **`snapshot` adds new files to CleanDrive's history folder** (`%LOCALAPPDATA%\CleanDrive\history`), which may lie outside `--allow`; the `folders` it records must lie inside. It is marked like `save_report`. `schedule` is not a tool: creating a task that keeps running is left to the user's own command line.
- **`guard` reports low space as a normal result** with `ok: false`, not as a tool error.
- **No tool deletes anything.** Without `--allow-removal`, no tool moves or changes a file either.

## Differences from the command line

- **A scan always has a time budget.** Many clients give up on a request after 60 seconds. When `max_seconds` is not given, a scan gets 50 and returns a `partial` report of what it saw by then. Pass a larger `max_seconds` only if the client is known to wait that long.
- **A wrong argument is a tool result, not a protocol error.** The result has `isError: true` and one line of text that says what was wrong, so that the model can correct the call. A folder that is refused is reported the same way.
- **An unknown tool is a protocol error**, code -32602.

## Protocol details

| Topic | Behaviour |
| --- | --- |
| Revisions | `2025-11-25`, `2025-06-18`, `2025-03-26`, `2024-11-05`. The server answers `initialize` with the client's revision when it is one of these, and with `2025-11-25` otherwise. Only what all four share is used. |
| Capabilities | `tools`. No resources, prompts, sampling or logging. |
| Requests | `initialize`, `ping`, `tools/list`, `tools/call`. Any other method gets error -32601. |
| Notifications | Accepted and never answered. Cancellation is not acted on: a running scan ends by its time budget. |
| Malformed input | A line that is not valid JSON gets error -32700 with a `null` id; a batch gets -32600. A line longer than 4 MiB is refused unread. |
| Output | stdout carries messages only, one per line. Nothing is written to stderr. |
| Order | One request at a time, answered in the order received. |

## What was checked

- The tests in `tests/mcp.rs` start the server and check the handshake, the tool list, tool calls, every error path above, and that a scanned tree is unchanged.
- The official [MCP Inspector](https://github.com/modelcontextprotocol/inspector) in command-line mode connected to the server, listed the tools and called one of them.
- It has not yet been run inside Claude Code, Codex or OpenCode.
