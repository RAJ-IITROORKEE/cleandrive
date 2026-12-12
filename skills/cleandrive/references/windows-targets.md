# Windows Targets

`%USERPROFILE%` = `C:\Users\<name>`. Measure each existing path; skip missing ones.

> ⚡ **Speed rules (Windows)**
> - Measure with `robocopy <dir> %TEMP%\cd-null /L /S /BYTES /NJH /NFL /NDL /NP /XJ /R:0 /W:0` → parse `Bytes : <n>`. Never use recursive `Get-ChildItem | Measure-Object Length -Sum` on huge trees — it is minutes slower and can time out.
> - Delete with `cmd /c rmdir /s /q "<dir>"` (quote paths as `"..."`, never `\"...\"`). Avoid `Remove-Item -Recurse` on `node_modules`-scale trees.
> - For a workspace/projects folder, prefer `cleandrive dev scan <folder>` / `cleandrive dev clean <folder> --tier 1` — it does all of the above natively. See [dev-targets.md](dev-targets.md).

## Tier 1 — Pure cache/junk (regenerates, safe)

| Path | Notes |
|---|---|
| `%USERPROFILE%\AppData\Local\npm-cache\_cacache` | npm package cache |
| `%USERPROFILE%\AppData\Local\npm-cache\_npx` | npx temp installs |
| `%USERPROFILE%\AppData\Local\pip\cache` | pip download cache |
| `%USERPROFILE%\.cache` (per-subfolder: `opencode`, `codex-runtimes`, `hyperframes`, `uv`, `huggingface`…) | AI/tool caches — list subfolders with sizes, clean individually |
| `%USERPROFILE%\AppData\Local\Yarn\Cache` | Yarn cache |
| `%USERPROFILE%\AppData\Local\Google\Chrome\User Data\Default\Cache` + `Code Cache` | Browser cache (browser closed = cleaner result) |
| `%USERPROFILE%\AppData\Local\Microsoft\Edge\User Data\Default\Cache` + `Code Cache` | Browser cache |
| `%USERPROFILE%\AppData\Roaming\Code\Cache`, `CachedData`, `logs` | VS Code caches |
| `%USERPROFILE%\AppData\Local\Microsoft\Windows\Explorer` | Only `thumbcache_*.db` / `iconcache_*` files |
| `%USERPROFILE%\AppData\Local\CrashDumps` | Crash dumps |
| `%USERPROFILE%\AppData\Roaming\discord\Cache` (and Slack/Spotify equivalents if present) | App caches |
| `%LOCALAPPDATA%\Temp` (old items only — see Tier 2 note) | Temp root |
| `C:\Windows\Temp` | Needs admin for full clean |
| `C:\Windows\SoftwareDistribution\Download` | Windows Update leftovers — stop `wuauserv` first; needs admin |
| `C:\Windows\Logs` | Log files; needs admin |
| `C:\ProgramData\Microsoft\Windows\DeliveryOptimization\Cache` | Update delivery cache; needs admin |

## Tier 2 — Temp/session leftovers (safe when stale)

Inside `%LOCALAPPDATA%\Temp`: subfolders/files not written in the last 24–48 h — orphaned venvs (`*venv*`), `pip-unpack-*`, `pip-install-*`, `playwright-browsers` copies, `*.tar.gz` / `*.zip` already extracted, installer stubs (`*Setup*.exe`, `*.msi` in Temp), random-named extensionless folders from extractors, old AI-session folders (`opencode`, `codex` session dirs) from finished sessions. List each with size + last-write date.

## Tier 3 — Downloads / review (never auto-delete)

`%USERPROFILE%\Downloads`: large `*.exe`/`*.msi`/`*.dmg` installers (already installed?), duplicate files `name (1).ext`, old videos, already-extracted archives where the extracted folder also exists, `.apk` files. Always present as a pick-list.

## Tier 0 — PROTECTED (never list as deletable, never touch)

`C:\Windows` (other than the specific cache/log paths above), `C:\Windows\Installer`, `C:\Program Files*`, `%USERPROFILE%\AppData\Local\Programs`, `%USERPROFILE%\AppData\Local\Packages`, `%USERPROFILE%\AppData\Roaming\npm`, `.vscode\extensions`, `Documents`, `Desktop`, `Pictures`, source folders, `.git`, `hiberfil.sys`, `pagefile.sys`, `swapfile.sys` (report their size for info only; suggest OS settings, never delete directly).

> Note: `node_modules` inside projects is protected **during OS-cache scans**. When the user explicitly asks to clean a **workspace/projects folder**, `node_modules` becomes Tier 1 (reinstalls with `npm i`) — see [dev-targets.md](dev-targets.md).

## Also measure (informational)

- Recycle Bin (`C:\$Recycle.Bin`) — if large, suggest emptying via the OS.
- `C:\hiberfil.sys`, `C:\pagefile.sys` — informational; changing them is a system setting, not a file deletion.
