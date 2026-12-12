# macOS Targets

`~` = user home. Measure each existing path with `du -sk`; skip missing ones.

## Tier 1 — Pure cache/junk (regenerates, safe)

| Path | Notes |
|---|---|
| `~/Library/Caches` (per-subfolder, list top 15 by size) | App caches — clean subfolders individually, never the whole `Caches` blindly |
| `~/.npm/_cacache`, `~/.npm/_npx` | npm caches |
| `~/Library/Caches/pip` or `~/.cache/pip` | pip cache |
| `~/.cache` (opencode, codex, uv, huggingface…) | Tool caches |
| `~/Library/Caches/Google/Chrome`, `~/Library/Caches/Microsoft Edge` | Browser caches |
| `~/Library/Application Support/Code/Cache`, `CachedData`, `logs` | VS Code |
| `~/Library/Logs` (old `.log`/`.crash`/`.ips` files) | User logs & crash reports |
| `~/Library/Containers/*/Data/Library/Caches` (heavy offenders only, e.g. Spotify) | Sandboxed app caches |
| `$TMPDIR` (items older than 48 h) | Per-user temp |
| `~/Library/Developer/Xcode/DerivedData` | Xcode build products (regenerates on build) |
| `~/Library/Developer/CoreSimulator/Caches` | Simulator caches |
| `~/Library/Caches/Homebrew` | Old brew downloads (`brew cleanup` equivalent) |

## Tier 2 — Temp/session leftovers

Stale items in `$TMPDIR` and `/private/tmp` older than 48 h: orphaned venvs, `pip-unpack-*`, extracted archives, installer stubs, old AI-session folders. List size + mtime.

## Tier 3 — Downloads / review

`~/Downloads`: installers (`*.dmg`, `*.pkg`), duplicates `name (1).ext`, old videos, archives already extracted. Pick-list only.

## Tier 0 — PROTECTED

`/System`, `/Library` (except user-level cache/log paths above), `/Applications`, `~/Library/Application Support` (other than the named Cache/log subpaths), `~/Documents`, `~/Desktop`, `~/Pictures`, `~/Movies` (except review-listed videos), project folders, `.git`, `~/Library/Mail`, `~/Library/Mobile Documents` (iCloud — deleting here deletes from iCloud). Never run `sudo rm` for this skill.

## Also measure (informational)

- Trash (`~/.Trash`) — suggest "Empty Trash" via Finder.
- Local Time Machine snapshots (`tmutil listlocalsnapshots /`) — informational; suggest `tmutil deletelocalsnapshots` only with explicit user request.
