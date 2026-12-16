# `cleandrive guard`

A long agent session can fill a small SSD halfway through `npm install`, a model download or a release build, and then everything fails at once. `guard` checks free space before that happens, fast enough to run before every command, and answers with an exit status that agent hooks understand.

```
cleandrive guard --json [--drive D]... [--min-free-gb N] [--min-free-percent P] [--warn-days N] [--history FOLDER]
cleandrive guard --hook warn|block [the same options]
```

It reads the free space of the drives and the snapshot files of [history.md](history.md). It runs no other command and changes nothing.

## Threshold

- `--drive` takes `C`, `C:`, `C:\` or any path on the drive, and may be repeated. Without it, the drive of the current folder is checked: the agent's working folder when a hook runs it.
- `--min-free-gb N` and `--min-free-percent P` set what must stay free; with both, the larger applies. A GB is 1024³ bytes, as Windows Explorer counts.
- With neither, the threshold is the point below which `volumes` reports low space: 5 GB, or a twentieth of the drive if that is more.
- `--warn-days N` (default 7): when the snapshots say a drive will cross the threshold within N days at its recent rate, there is a warning. A warning never blocks.

## Modes

| Mode | Enough space | Low space | A mistake in the arguments |
| --- | --- | --- | --- |
| `--json` | report, exit 0 | report, exit 4 | message, exit 2 |
| `--hook warn` | nothing (a warning line if one applies), exit 0 | one line on stdout, exit 0 | message, exit 1 |
| `--hook block` | nothing, exit 0 | one line on stderr, exit 2 | message, exit 1 |

Exit 2 is what Claude Code and Codex treat as "refuse this tool call", with stderr as the reason the model reads. In hook mode a mistake exits 1 instead, which both show without blocking, so a typo in the hook never stops every tool.

The line names each drive, what is free and what is required, the rate when the snapshots give one, and asks the agent to involve the user instead of deleting anything:

```
Low disk space: C:\ has 3.1 GB free, below the 16.1 GB this guard requires and is filling at 1.2 GB a day. Ask the user before writing anything large there. cleandrive caches --json and cleandrive dev scan <folder> --json show what could be freed; never delete anything without the user.
```

## Report

`ok`, `status` (`partial` when a named drive is not a fixed drive with known space), `rule`, `history`, `message`, `warning`, and per drive in `drives[]`: `root`, `total_bytes`, `available_bytes`, `available_text`, `required_bytes`, `required_text`, `ok`, `short_by_bytes`, `short_by_text`, `snapshots_used`, `per_day_text`, `outlook`, `days_until_low` and `days_until_full`. The rate is the least-squares fit of the snapshots of the last 90 days plus this reading, as in `trend`; with no snapshots it is unknown.

## Hooks

### Claude Code

In `~/.claude/settings.json` (all projects) or `.claude/settings.json` (one project):

```json
{
  "hooks": {
    "SessionStart": [
      { "hooks": [{ "type": "command", "command": "cleandrive guard --hook warn" }] }
    ],
    "PreToolUse": [
      {
        "matcher": "Bash",
        "hooks": [{ "type": "command", "command": "cleandrive guard --hook block --min-free-gb 2" }]
      }
    ]
  }
}
```

The session starts with a warning in the model's context when space is low or about to be. Before each shell command, the guard refuses it when less than 2 GB is left, and the model reads why.

### Codex

In `~/.codex/hooks.json` (or `.codex/hooks.json` in a project):

```json
{
  "hooks": {
    "SessionStart": [
      { "matcher": "startup", "hooks": [{ "type": "command", "command": "cleandrive guard --hook warn" }] }
    ],
    "PreToolUse": [
      { "matcher": "Bash", "hooks": [{ "type": "command", "command": "cleandrive guard --hook block --min-free-gb 2" }] }
    ]
  }
}
```

### Other agents and scripts

Any harness that runs a command and looks at its exit status can use `cleandrive guard --json` (exit 4 when low). Over MCP, the `guard` tool returns the report, with `ok: false` when space is low; low space is a result there, not a tool error.

Keep the blocking threshold lower than the warning one. A guard that blocks at the same point it warns leaves the agent no room to tell the user, and a blocked agent cannot free space itself: that stays the user's decision.

## Speed

One call reads the free space of each fixed drive and the small `volumes-*.json` files of the history folder; it opens no other file. On the first machine a call took about 40 ms including process start (median of 20, release build, no history).

## Checked

Tested with fixtures: both thresholds and the default, the drive of the current folder, unused letters, every mode's output and exit status, argument mistakes in hook mode, and a generated history whose rate gives a warning about three days ahead that never blocks.

In a real Claude Code 2.1 session with both hooks above and an impossible threshold, the SessionStart line reached the model's context word for word, and the PreToolUse hook refused the shell command with the guard's reason. The model reported the block, named the threshold as the cause, and did not try another way to run the command.
