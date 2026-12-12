# Tiers & Safety Rules

## Tier definitions

| Tier | Name | Contents | Auto-safe? |
|---|---|---|---|
| 🔴 1 | Pure cache/junk | Package-manager caches, browser caches, tool caches, thumbnail caches, crash dumps, update download leftovers, logs. **In dev workspaces:** dependency dirs (`node_modules`, `vendor`, `.venv`, `Pods`…), build output (`dist`, `build`, `out`, `.next`, `target`, `obj`…), tool caches (`.turbo`, `.vite`, `__pycache__`…), coverage reports | Yes — everything here regenerates on demand (install/build/test) |
| 🟠 2 | Temp/session leftovers | Stale temp folders, orphaned venvs, pip/npm unpack dirs, extracted archives, installer stubs in Temp, finished AI-agent session dirs. **In dev workspaces:** `bin` (scripts vs build output), `.vercel`, orphaned `.next-*` variants, `*-deploy*/​*-backup*/​*-old` clones, project `tmp`/`logs` | Yes — when older than 24–48 h and session is finished; dev items after a quick review |
| 🟡 3 | Downloads / review | Installers, duplicate downloads, large videos, archives already extracted | Never auto — present a pick-list |
| 🟢 0 | Protected | Installed software, app data stores, OS files, user documents/photos/projects, source code, VCS folders (`.git`/`.svn`/`.hg`) | NEVER delete |

## Deletion safety rules

1. Delete **contents** (`path/*`), keep the folder.
2. Suppress and tolerate lock errors; report what couldn't be freed.
3. Never widen scope beyond user-approved paths. No "while I'm here" deletions.
4. Never delete by pattern across the whole drive (`*.tmp` everywhere) — only inside approved cache/temp roots.
5. Never use `sudo`/elevation tricks to force a deletion. If rights are missing, report and hand the user the OS-native route (Windows: `cleanmgr` as admin; Linux: package-manager clean commands; macOS: Finder/About This Mac storage tools).
6. Before deleting Tier 2 session folders, sanity-check mtime is stale (> 24–48 h) and the folder is not a mounted/in-use workspace.
7. Recycle Bin / Trash: prefer the OS-native empty action; only clear contents directly if the user asked and the OS route isn't available.
8. If unsure whether something regenerates → it goes in Tier 3 (review), never Tier 1/2.

## Report wording contract

- Always state "READ ONLY, NOTHING DELETED" on the diagnostic.
- Always end the diagnostic with the exact question: which tiers/targets to clean.
- Always end cleanup with Before → After free space and blocked-item notes.
