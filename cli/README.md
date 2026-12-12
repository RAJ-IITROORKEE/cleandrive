# cleandrive (CLI)

Diagnose a full disk and reclaim space safely. Ranks caches/temp/downloads into safety tiers and deletes only what you approve. Zero dependencies. Windows, macOS, Linux.

```bash
npx cleandrive scan                 # read-only diagnosis, ranked report
npx cleandrive scan --json          # machine-readable
npx cleandrive clean --tier 1       # clean only caches (prompts first)
npx cleandrive clean --tier 1,2 -y  # caches + stale temp, no prompt
npx cleandrive clean --path <dir>   # clean one approved directory
```

- 🔴 Tier 1 = pure caches (npm, pip, browser, AI tools, update leftovers) — safe, regenerate
- 🟠 Tier 2 = stale temp/session leftovers (>48h) — safe
- 🟡 Tier 3 = recent large downloads — review only, use `--path` per item
- 🟢 Protected paths (software, system, documents) are hard-denied and never offered

Requires Node.js ≥ 18. Part of the [CleanDrive](../README.md) project (Agent Skill + CLI).
