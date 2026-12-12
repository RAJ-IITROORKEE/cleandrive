# Dev-Workspace Junk Targets (any OS, any project)

Regenerable folders that accumulate inside development workspaces. The
`cleandrive dev scan <folder>` command finds and measures all of these
automatically (native-fast). Tier 1 regenerates on demand; tier 2 is
review-first. `.git` / `.svn` / `.hg` are NEVER matched or entered.

## Tier 1 — safe, regenerates on demand

| Folder | Ecosystem | What it is | Regenerates with |
|---|---|---|---|
| `node_modules` | Node.js | dependencies | `npm/pnpm/yarn install` |
| `bower_components` | legacy web | dependencies | `bower install` |
| `vendor` | Go/PHP/Ruby | dependencies | `go mod tidy` / `composer install` / `bundle install` |
| `Pods` | iOS | CocoaPods deps | `pod install` |
| `.venv`, `venv` | Python | virtualenv | `python -m venv` + `pip install -r requirements.txt` |
| `dist`, `build`, `out`, `output` | any | compiler/bundler output | project build command |
| `.next` | Next.js | build output | `next build` |
| `.nuxt`, `.output` | Nuxt/Nitro | build output | `nuxt build` |
| `.svelte-kit` | SvelteKit | build output | `vite build` |
| `.angular` | Angular | build cache | `ng build` |
| `target` | Rust/JVM | build output | `cargo build` / `mvn package` |
| `obj` | .NET | intermediate output | `dotnet build` |
| `DerivedData` | Xcode | build products | `xcodebuild` |
| `.turbo` | Turborepo | task cache | auto on next run |
| `.parcel-cache`, `.vite`, `.eslintcache` | bundlers/linters | caches | auto on next run |
| `coverage`, `.nyc_output` | testing | coverage reports | test run with coverage |
| `__pycache__`, `.pytest_cache`, `.mypy_cache`, `.ruff_cache` | Python | tool caches | auto on next run |
| `.gradle` | Gradle | build cache | auto on next build |

## Tier 2 — review first

| Folder / pattern | Why review |
|---|---|
| `bin` | .NET build output **or** hand-written CLI scripts — verify which |
| `.cache` | usually tool cache (webpack/babel), but some tools store state |
| `.vercel`, `.serverless` | deploy metadata; deleting means re-linking the project |
| `artifacts` | project-specific build store; may hold the only copy of a release |
| `tmp`, `temp`, `logs` | check nothing running is writing there |
| `.next-*` / `.next_*` | orphaned Next.js build variants (`.next-local`, `.next-validation`…) |
| `*-deploy*`, `*-backup*`, `*-old`, `*-copy*` | possible stale deploy/backup clone — may be the only copy of something |

## Agent workflow for cleaning a workspace

```bash
# 1. Read-only diagnosis (fast: native robocopy/du measuring)
cleandrive dev scan <workspace-folder>            # human report
cleandrive dev scan <workspace-folder> --json     # machine-readable

# 2. Present tiers to the user, wait for explicit approval (Golden Rule).

# 3. Clean only approved tiers (concurrent, native-fast deletion)
cleandrive dev clean <workspace-folder> --tier 1 --yes
cleandrive dev clean <workspace-folder> --tier 1,2 --yes
```

Safety contract (same as the OS scan): nothing is deleted until the user
names the tiers; locked files are skipped silently; source, VCS folders,
documents and anything not on the list above are never offered.
