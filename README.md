# 🧹 CleanDrive

**Diagnose a full disk and reclaim space safely — as an Agent Skill, a CLI, or both.**

CleanDrive scans OS-specific cache/temp locations, finds recently created heavy files, ranks junk into **safety tiers** with sizes, and deletes **only what you explicitly approve**. It never touches software, system files, or your documents.

Works on **Windows, macOS, and Linux**.

## The two parts

| Part | What it is | Who uses it |
|------|-----------|-------------|
| [`skills/cleandrive/`](skills/cleandrive/) | An [Agent Skills](https://agentskills.io) standard skill (`SKILL.md` + references) | AI agent harnesses: Claude Code, Codex, OpenCode, Cursor, Gemini CLI, Copilot, Amp, goose… |
| [`cli/`](cli/) | A zero-dependency Node.js CLI (`npx cleandrive`) | Humans in a terminal — and agents can shell out to it too |

## How it works

1. **Scan (read-only)** — measures known cache/temp targets + recent large files (>100 MB, 45 days).
2. **Ranked report** — useless → review → protected, with sizes:
   - 🔴 **Tier 1** — pure caches (npm/pip/browser/AI-tool caches, update leftovers) → always safe, regenerates
   - 🟠 **Tier 2** — stale temp/session leftovers (>48 h) → safe
   - 🟡 **Tier 3** — recent large downloads → review per item, never auto-cleaned
   - 🟢 **Protected** — software, system, documents → never offered
3. **You choose** — nothing is deleted until you name the tiers/paths.
4. **Clean** — deletes *contents* of approved paths only, skips locked files, reports freed space.

## Use the CLI

```bash
# Diagnose (deletes nothing)
npx cleandrive scan

# Machine-readable
npx cleandrive scan --json

# Clean only tier 1 caches
npx cleandrive clean --tier 1

# Clean tiers 1+2, skip the prompt
npx cleandrive clean --tier 1,2 --yes

# Clean one specific directory's contents
npx cleandrive clean --path ~/Downloads/some-folder

# ── Dev workspace mode (any projects folder, any ecosystem) ──
# Scan a workspace for node_modules, build output, caches — fast, tiered
npx cleandrive dev scan /path/to/workspace

# Machine-readable / bounded depth
npx cleandrive dev scan /path/to/workspace --json --depth 6

# Clean approved tiers (1 = deps+builds, 2 = stale leftovers)
npx cleandrive dev clean /path/to/workspace --tier 1 --yes
```

Requires Node.js ≥ 18. No dependencies — it's a single portable package.
Uses native OS tools for speed: `robocopy`/`rmdir` on Windows, `du`/`rm` on
macOS/Linux (10–50× faster than walking huge trees in pure JS/shell loops).

## Use the Agent Skill

The skill lives at [`skills/cleandrive/SKILL.md`](skills/cleandrive/SKILL.md) and follows the open [Agent Skills](https://agentskills.io) standard.

### Install with the skills CLI (recommended)

```bash
npx skills add rajra/cleandrive
```

It auto-detects your agents and installs to the right directories.

### Manual install

Copy `skills/cleandrive/` into any of these standard locations (agents scan them automatically):

| Agent | Project path | Global path |
|-------|-------------|-------------|
| Codex, Cursor, Gemini CLI, OpenCode, goose, Amp, Copilot, VS Code | `.agents/skills/` | `~/.agents/skills/` |
| Claude Code | `.claude/skills/` | `~/.claude/skills/` |
| OpenCode (also) | `.opencode/skills/` | `~/.config/opencode/skills/` |

Then ask your agent things like:

- *"My disk is almost full — diagnose it."*
- *"Find recently created heavy files and rank junk by priority."*
- *"Clean only the tier 1 caches I approve."*

The agent will run the read-only diagnosis, show you the tiered report, wait for your approval, and clean only what you name.

## Safety contract

- ✅ Diagnosis is **always read-only** — the report says so at the top.
- ✅ Deletion happens **only after explicit user approval** of specific tiers/paths.
- ✅ **Tier 0 (protected)** paths are hard-denied in the CLI and forbidden in the skill: `Program Files`, `C:\Windows` (except named cache/log paths), `/usr`, `/etc`, `/Applications`, app data stores, `Documents`, projects, `.git`…
- ✅ Deletes **contents** of cache folders, keeps the folders.
- ✅ Locked/in-use files are skipped silently and reported.
- ✅ No `sudo`/elevation tricks — blocked items get an OS-native suggestion (`cleanmgr`, `apt clean`, Finder).

## Repo layout

```
cleandrive/
├── skills/cleandrive/        # Agent Skill (agentskills.io standard)
│   ├── SKILL.md
│   └── references/           # per-OS target lists, tier & safety rules
├── cli/                      # Zero-dep Node CLI (npm: cleandrive)
│   ├── bin/cleandrive.js
│   └── src/
├── package.json              # workspace root
└── LICENSE                   # GPL-3.0
```

## Publishing

The CLI publishes from `cli/`:

```bash
cd cli
npm publish --access public
```

## License

Copyright (c) 2026 rajra

CleanDrive is free software: you can redistribute it and/or modify it under the terms of the
GNU General Public License, version 3, as published by the Free Software Foundation. It is
distributed without any warranty. See [LICENSE](LICENSE).

The frozen legacy Node package under `cli/` keeps its original MIT notice until the Rust CLI replaces it.
