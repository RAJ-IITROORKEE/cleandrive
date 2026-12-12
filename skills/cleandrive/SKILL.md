---
name: cleandrive
description: "Diagnose a nearly-full disk or a bloated dev workspace and reclaim space safely. Scans OS-specific cache/temp locations AND project folders (node_modules, build output, caches), finds recently created large files, ranks junk into safety tiers with sizes, and deletes ONLY what the user explicitly approves. Use when the user says the disk is full, asks to find/clean junk files, caches, old builds, heavy recent files, or free up space on Windows, macOS, or Linux. Never deletes software, system files, source code, or user documents."
license: GPL-3.0-only
compatibility: "Works with Claude Code, Codex, OpenCode, Cursor, Gemini CLI, Copilot, Amp, goose and any Agent-Skills-compatible harness. Requires a shell (PowerShell on Windows, bash/zsh on macOS/Linux) and filesystem read access. Optional: the cleandrive CLI (npx cleandrive) for fast standalone scans."
metadata:
  author: rajra
  version: 1.1.0
---

# CleanDrive — Safe Disk Diagnosis & Cleanup

Reclaim disk space without ever touching software, system files, or user data.

## Golden Rules (non-negotiable)

1. **Diagnose first. Delete never — until the user approves a specific list.**
2. **NEVER delete Tier 0 (protected)** paths: installed programs, app data stores, OS files, user documents/photos/projects, version-control folders, or anything you cannot confidently classify as regenerable junk.
3. **Only delete what regenerates**: caches, temp files, logs, old update leftovers.
4. Show sizes and let the user pick tiers/targets. Confirm before every deletion pass.
5. Prefer deleting the **contents** of a cache folder, not the folder itself.
6. If a path needs elevated rights and you don't have them, report it — do not force it.

## Workflow

Copy this checklist and track progress:

```
Task Progress:
- [ ] Step 1: Report disk free space
- [ ] Step 2: Scan tiered junk targets for the detected OS
        (or, if the user names a workspace/projects folder → use the
         DEV-WORKSPACE FAST PATH below instead of OS targets)
- [ ] Step 3: Find recently created large files (top ~15, >100 MB, last 45 days)
- [ ] Step 4: Present ranked report (useless → review → protected) with sizes
- [ ] Step 5: Ask the user which tiers/targets to clean — wait for explicit answer
- [ ] Step 6: Delete approved items only; skip locked files silently
- [ ] Step 7: Report freed space and remaining blockers
```

## ⚡ DEV-WORKSPACE FAST PATH (project folders: node_modules, builds…)

Use this whenever the user wants to clean a **workspace / projects folder**
rather than OS caches. It is 10–50× faster than walking folders with shell
loops, and it is generalized across ecosystems (Node, Python, Rust, JVM,
.NET, Go, Ruby, PHP, mobile).

**With the CLI (preferred — do NOT hand-write PowerShell `Get-ChildItem
-Recurse` size loops; they take minutes and time out):**

```bash
cleandrive dev scan <folder>          # read-only, tiered, grouped by project
cleandrive dev scan <folder> --json   # machine-readable
# → present tiers, WAIT for the user to name tiers
cleandrive dev clean <folder> --tier 1 --yes
cleandrive dev clean <folder> --tier 1,2 --yes
```

**Manual fallback (only if the CLI is unavailable):**

- Find junk dirs (Windows):
  `Get-ChildItem <folder> -Directory -Recurse -Depth 4 -Force -EA SilentlyContinue -Filter <name>`
  for each name in [references/dev-targets.md](references/dev-targets.md).
- Measure FAST with robocopy list-only (not recursive Measure-Object):
  `robocopy <dir> %TEMP%\cd-null /L /S /BYTES /NJH /NFL /NDL /NP /XJ /R:0 /W:0` → parse `Bytes : <n>`.
  macOS/Linux: `du -sb <dir>` (or `du -sk` × 1024).
- Delete FAST: `cmd /c rmdir /s /q "<dir>"` (Windows) or `rm -rf <dir>` (POSIX).
  Never use `Remove-Item -Recurse` on `node_modules`-scale trees — it is many
  times slower. In cmd, quote paths as `"..."` — never `\"...\"` (syntax error).

The full target table + agent workflow: [references/dev-targets.md](references/dev-targets.md)

### Step 1 — Disk free space

- **Windows (PowerShell)**: `Get-PSDrive C` (or the drive the user names) → report Used/Free/Total GB and % full. Flag **CRITICAL** if free < 5% or < 5 GB.
- **macOS/Linux**: `df -h /` (and the user's home mount). Same critical rule.

### Step 2 — Scan tiered targets

Read the target list for the detected OS, then measure each existing path (recursive file-size sum; tolerate locked files with error suppression):

- [references/windows-targets.md](references/windows-targets.md)
- [references/macos-targets.md](references/macos-targets.md)
- [references/linux-targets.md](references/linux-targets.md)
- [references/cleanup-tiers.md](references/cleanup-tiers.md) — tier definitions, protected list, deletion safety rules

Measure with the OS shell:
- Windows: `Get-ChildItem <path> -Recurse -File -Force -ErrorAction SilentlyContinue | Measure-Object Length -Sum`
- macOS/Linux: `du -sk <path> 2>/dev/null` (report in MB/GB)

**Fast path**: if the `cleandrive` CLI is available (`npx cleandrive scan --json`), use it and skip manual measuring — it implements these same targets and uses native-fast measuring (`robocopy`/`du`) instead of slow shell walks.

### Step 3 — Recently created large files

Scan user-writable locations only (Downloads, Desktop, temp dirs — never system dirs):

- **Windows**: `Downloads`, `Desktop`, `Documents`, `Videos`, `%TEMP%`
- **macOS**: `~/Downloads`, `~/Desktop`, `~/Movies`, `$TMPDIR`
- **Linux**: `~/Downloads`, `~/Desktop`, `/tmp`, `~/.cache`

Filter: files > 100 MB created in the last 45 days. Show top 15 by size with creation date.

### Step 4 — Ranked report format

Present exactly this structure (adapt paths to the OS):

```markdown
# 🔍 DRIVE DIAGNOSTIC — READ ONLY, NOTHING DELETED

## 📊 STATUS
| Used | Free | Total | % Full |

## 🗑️ RANKED: USELESS → USEFUL
### 🔴 TIER 1 — PURE CACHE/JUNK (safe, regenerates)   → subtotal X GB
| # | Size | Location | What it is |
### 🟠 TIER 2 — TEMP / SESSION LEFTOVERS (safe)        → subtotal X GB
### 🟡 TIER 3 — DOWNLOADS / REVIEW (ask per item)      → subtotal X GB
### 🟢 PROTECTED — DO NOT TOUCH (software/system/data) → listed for transparency

## 💾 FREE-UP SUMMARY
| Tier | Potential | Risk |

✅ Recommendation order + one-line ask: "Reply with which tiers to clean."
```

### Step 5 — Wait for explicit approval

Do not delete anything until the user names tiers or paths. Map their answer to exact target paths. If they say "all", that still means **tiers 1–2 only**; tier 3 items are confirmed one by one unless the user explicitly includes them.

### Step 6 — Delete approved items

- Delete **contents** of each approved cache/temp folder (`Remove-Item <path>\* -Recurse -Force -ErrorAction SilentlyContinue` on Windows; `rm -rf <path>/* ` on macOS/Linux — contents only, and only the pre-approved paths).
- Locked/in-use files will fail — that is expected; skip them silently.
- Windows system paths (`C:\Windows\...`) may need elevation. If deletion yields 0 bytes freed due to permissions, report it and suggest the OS built-in tool (`cleanmgr` on Windows) run as admin.
- Never run broad wildcard deletions outside the approved list. Never touch Tier 0.

### Step 7 — Verify & report

Re-measure each path, re-check free space, and report:

```markdown
## ✅ CLEANUP COMPLETE
| Item | Freed | Status |
## 💾 Disk space: Before → After (gain)
## ⚠️ Blocked items needing elevation + suggested next step
```

## Additional resources

- Tier definitions, protected paths, and deletion safety: [references/cleanup-tiers.md](references/cleanup-tiers.md)
- Dev-workspace junk table (node_modules, builds, caches) + fast agent workflow: [references/dev-targets.md](references/dev-targets.md)
- Per-OS target paths: [windows](references/windows-targets.md) · [macOS](references/macos-targets.md) · [linux](references/linux-targets.md)
