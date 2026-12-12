# Linux Targets

`~` = user home. Measure with `du -sk`; skip missing paths.

## Tier 1 — Pure cache/junk (regenerates, safe)

| Path | Notes |
|---|---|
| `~/.cache` (per-subfolder, list top 15 by size) | The big one — pip, npm, browsers, thumbnails, AI tools all live here |
| `~/.npm/_cacache`, `~/.npm/_npx` | npm caches |
| `~/.cache/pip` | pip cache |
| `~/.cache/uv` | uv cache |
| `~/.cache/mozilla`, `~/.cache/google-chrome`, `~/.cache/chromium` | Browser caches |
| `~/.cache/thumbnails` | Desktop thumbnails |
| `~/.config/Code/Cache`, `CachedData`, `logs` | VS Code |
| `~/.local/share/Trash` | User trash (suggest emptying; safe to clear contents with approval) |
| `~/.cache/yay`, `~/.cache/paru` (Arch) | AUR helper caches |
| `/tmp` items older than 48 h owned by the user | Temp |
| `~/.cache/huggingface`, `~/.cache/opencode`, `~/.cache/codex*` | AI/tool caches |

## Tier 2 — Temp/session leftovers

`/tmp` and `~/.cache` session dirs older than 48 h: orphaned venvs, `pip-unpack-*`, `playwright*`, extracted archives, build leftovers. List size + mtime.

## Tier 3 — Downloads / review

`~/Downloads`: `*.AppImage`, `*.deb`/`*.rpm` already installed, duplicates, old videos, extracted archives. Pick-list only.

## Tier 0 — PROTECTED

`/`, `/usr`, `/etc`, `/var` (system package caches like `/var/cache/apt` need root — suggest `sudo apt clean` instead of deleting), `~/.local/share` (other than Trash), `~/.config` (other than named Cache subpaths), `~/Documents`, `~/Desktop`, `~/Pictures`, project folders, `.git`, `~/snap`, `~/.local/lib`. Never use `sudo rm` for this skill; for system-level space (journald, apt), **suggest** the package-manager command (`sudo journalctl --vacuum-size=200M`, `sudo apt clean`) rather than executing it.

## Also measure (informational)

- Journald size: `journalctl --disk-usage` — informational.
- Docker: `docker system df` — suggest `docker system prune` only on explicit request.
- Trash size — suggest emptying.
