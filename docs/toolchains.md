# `cleandrive toolchains`

Read-only. Installed versions of compilers, runtimes, SDKs and editor extensions. They pile up because installing a new one rarely removes the old one.

```
cleandrive toolchains --json [--max-seconds N] [--as-of S] [--save FILE]
```

It takes no folder and runs no tool.

## Families

| Family | Where | In use, according to |
| --- | --- | --- |
| Rust toolchains | `~\.rustup\toolchains` | `default_toolchain` and `[overrides]` in `~\.rustup\settings.toml` |
| Node.js (nvm-windows) | `%APPDATA%\nvm\v*` | the link that `path:` in `settings.txt` names |
| Node.js (fnm) | `%APPDATA%\fnm\node-versions` | the `default` alias link |
| Node.js (Volta) | `%LOCALAPPDATA%\Volta\tools\image\node` | not read |
| Python (pyenv-win) | `~\.pyenv\pyenv-win\versions` | the global `version` file |
| Python (uv) | `%APPDATA%\uv\python` | not read |
| Python (python.org) | `%LOCALAPPDATA%\Programs\Python` | not read |
| JDKs | `~\.jdks`, `Program Files\Java`, `Program Files\Eclipse Adoptium` | `JAVA_HOME` |
| Go SDKs | `~\sdk` | not read |
| Gradle distributions | `~\.gradle\wrapper\dists` | not read |
| Android system images, build tools, NDKs | `%LOCALAPPDATA%\Android\Sdk` | not read |
| .NET SDKs | `Program Files\dotnet\sdk` | not read |
| VS Code, Cursor and Windsurf extensions | `~\.vscode\extensions` and the like | the editor's own `.obsolete` list marks versions it no longer uses |

## Report

Per family: `id`, `name`, `location`, `versions_count`, `size`, `older_versions`, `older_bytes`, `uninstall_with` (the owner's way to remove a version), and `versions[]`:

| Member | Meaning |
| --- | --- |
| `name`, `group`, `path` | The version, what it belongs to (for an extension, its id; for an Android image, its API level), and its folder. |
| `size`, `files`, `idle_days` | Measured in the folder; `idle_days` since the newest write inside. |
| `in_use` | `true` when the tool's settings name it, `false` when the editor marked it obsolete, `null` when nothing says. |
| `older` | `true` when it is marked obsolete; or another version of its group is in use and this one is not; or, when nothing says, a newer version of its group is installed. Named channels such as `stable` or `nightly` are never older by name. |

## What it cannot show

- **A project can still need an older version.** A `rust-toolchain.toml`, an `.nvmrc`, a Gradle wrapper or a `global.json` pins a version that no global setting names. Check the projects before uninstalling.
- **Python minor versions are not interchangeable.** `Python311` beside `Python314` is flagged as older, but programs built for 3.11 may still need it.
- Only default locations are known.

## Checked

On the first machine: 78 versions in 5 families, 10.2 GB, of which 17 versions and 4.2 GB were older. Every extension version VS Code had listed as obsolete was among them.
