# `cleandrive agents`

Read-only. Measures what coding agents keep in the user profile: their session records, logs, caches, databases, installed parts, and the working copies (worktrees) they make of projects. For every worktree it also reads the Git state, as [`repos`](repos.md) does, because a worktree can hold work that exists nowhere else.

```
cleandrive agents --json [--top N] [--max-seconds N] [--as-of S] [--max-entries N] [--workers N] [--save FILE]
```

It takes no folder: it looks at the default locations for the user who runs it, through `USERPROFILE` and `APPDATA`. `--top` lists the N largest agents (default 30, 0 for all). Reading worktrees takes time; on the first machine it ran on, 31 worktrees took about two minutes, so give it a `--max-seconds`.

## Known agents

| Agent | Folders |
| --- | --- |
| Codex | `~\.codex` |
| Claude Code | `~\.claude` |
| Cursor | `~\.cursor`, `%APPDATA%\Cursor` |
| Gemini CLI | `~\.gemini` |
| OpenCode | `~\.opencode`, `~\.local\share\opencode`, `~\.local\state\opencode`, `~\.config\opencode`, `~\.cache\opencode` |
| GitHub Copilot CLI | `~\.copilot` |
| Windsurf and Codeium | `~\.codeium`, `%APPDATA%\Windsurf` |
| Continue | `~\.continue` |
| Cline | `%APPDATA%\Code\User\globalStorage\saoudrizwan.claude-dev` |
| Roo Code | `~\.roo`, `%APPDATA%\Code\User\globalStorage\rooveterinaryinc.roo-cline` |
| Qwen Code | `~\.qwen` |
| Trae | `~\.trae`, `%APPDATA%\Trae` |
| Kiro | `~\.kiro`, `%APPDATA%\Kiro` |
| Augment | `~\.augment` |

Only default locations are known, and paths of agents that were not installed on the test machine are unverified. A folder that is a link, or lies below one, is refused and counted.

## Report

Per agent: `id`, `name`, `folders`, `size`, `size_text`, `files`, `idle_days`, `own_cleanup`, `complete`, and:

| Member | Meaning |
| --- | --- |
| `parts[]` | Up to eight largest folders directly inside its folders: `path`, `kind`, `size`, `size_text`, `files`, `idle_days`. |
| `parts[].kind` | What the name suggests: `worktrees`, `sessions` (session, history, transcript, conversation, thread, chat, projects, rollout), `logs`, `cache`, `installed` (extensions, plugins, bin, packages, runtime), `data` (storage, data, db, state) or `other`. An agent may use a name differently. |
| `largest_files[]` | Its five largest files with `category`, such as a session database. |
| `worktrees[]` | Every working copy found inside its folders (three levels deep): `path`, `summary` (as in `repos`), `branch`, `main_repository` and whether that folder still exists, `staged_files`, `changed_files`, `untracked_files`, `size` without `.git`, `idle_days`. |
| `own_cleanup` | How the agent itself trims what it keeps, when that is documented; otherwise `null`. |

`totals` gives `agents`, `bytes`, `worktrees`, and `worktrees_with_work`: worktrees whose summary is `uncommitted-work`, `stashed-work`, `unpushed` or `local-only`.

## What it cannot show

- **What an agent still needs.** Session records may be how an agent resumes work; a database may hold settings and history together. The report names the parts and their size, and stops there.
- **Whether a worktree's branch was merged.** A `clean-and-pushed` worktree has its commits on the remote, but whether the branch was merged is not read.
- Vector, the host this project was developed in, is deliberately not in the list.
