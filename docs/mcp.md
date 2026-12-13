# `cleandrive mcp`

Serves the CleanDrive commands as tools of a [Model Context Protocol](https://modelcontextprotocol.io) server, for agents that call tools instead of running a shell.

```
cleandrive mcp
```

It speaks JSON-RPC 2.0 over stdin and stdout, one message per line, and runs until stdin closes. It takes no arguments, opens no network connection, and keeps no state between calls.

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

## Tools

Every tool returns one text item: the same JSON report the command of the same name writes. The members are described in the documentation of each command.

| Tool | Runs | Arguments |
| --- | --- | --- |
| `volumes` | [`volumes`](volumes.md) | none |
| `usage` | [`usage`](usage.md) | `folder`*, `top`, `stale_days`, `folder_depth`, `max_seconds` |
| `dev_scan` | [`dev scan`](dev-scan.md) | `folder`*, `top`, `inactive_days`, `depth`, `max_seconds` |
| `projects` | [`projects`](projects.md) | `folder`*, `top`, `inactive_days`, `depth`, `max_seconds` |
| `caches` | [`caches`](caches.md) | `top`, `max_seconds` |
| `duplicates` | [`duplicates`](duplicates.md) | `folder`*, `min_size_kb`, `top`, `max_read_mb`, `max_seconds` |
| `diff` | [`diff`](diff.md) | `older`*, `newer`*, `top` |
| `save_report` | one of the five scans with `--save` | `report`*, `file`*, `folder`, `max_seconds` |

\* required. `folder` and the file arguments are absolute paths; forward slashes are accepted.

- **Seven tools only read** and are marked `readOnlyHint: true`.
- **`save_report` writes one new file**, the report, and never replaces an existing one. It is marked `readOnlyHint: false`, `destructiveHint: false`. Its `report` argument is `usage`, `dev_scan`, `projects`, `caches` or `duplicates`; the scan runs with its default options.
- **No tool deletes, moves or changes a file.** There is nothing to switch on.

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
- The official [MCP Inspector](https://github.com/modelcontextprotocol/inspector) in command-line mode connected to the server, listed the eight tools and called one of them.
- It has not yet been run inside Claude Code, Codex or OpenCode.
