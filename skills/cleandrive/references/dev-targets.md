# Folder names matched by `dev scan`

A folder with one of these names becomes a target. Exact names are case-sensitive. A file with the same name is ignored. `.git`, `.svn` and `.hg` are never matched and never entered.

A match is a candidate for review. It is not proof that the folder can be removed.

## `dependencies`

| Folder | What it usually is | Comes back with |
| --- | --- | --- |
| `node_modules` | Node.js dependencies | `npm/pnpm/yarn install` |
| `bower_components` | Bower dependencies | `bower install` |
| `vendor` | Vendored dependencies (Go/PHP/Ruby) | `go mod` / `composer` / `bundle install` |
| `Pods` | CocoaPods dependencies | `pod install` |
| `.venv`, `venv` | Python virtualenv | `python -m venv`, then `pip install` |

## `build-output`

| Folder | What it usually is | Comes back with |
| --- | --- | --- |
| `dist`, `build`, `out`, `output` | Compiler or bundler output | The project's build command |
| `.next` | Next.js build output | `next build` |
| `.nuxt`, `.output` | Nuxt/Nitro output | `nuxt build` |
| `.svelte-kit` | SvelteKit output | `vite build` |
| `.angular` | Angular build cache | `ng build` |
| `target` | Rust or JVM build output | `cargo build` / `mvn package` |
| `obj` | .NET intermediate output | `dotnet build` |
| `DerivedData` | Xcode build products | `xcodebuild` |

## `cache`

| Folder | What it usually is | Comes back with |
| --- | --- | --- |
| `.turbo`, `.parcel-cache`, `.vite`, `.eslintcache` | Bundler and linter caches | The next run |
| `coverage`, `.nyc_output` | Test coverage reports | A test run with coverage |
| `__pycache__`, `.pytest_cache`, `.mypy_cache`, `.ruff_cache` | Python tool caches | The next run |
| `.gradle` | Gradle build cache | The next build |

## `review`

The name alone says little here. Look before drawing a conclusion.

| Folder or pattern | Why it needs a look |
| --- | --- |
| `bin` | .NET build output, or hand-written scripts |
| `.cache` | Usually a tool cache, but some tools keep state there |
| `.vercel`, `.serverless` | Deploy metadata; removing it means linking the project again |
| `artifacts` | A project-specific build store; may hold the only copy of a release |
| `tmp`, `temp`, `logs` | Something running may be writing there |
| `.next-…`, `.next_…` (rule `next-variant`) | A Next.js build folder other than the live `.next` |
| `…-deploy`, `…-backup`, `…-old`, `…-copy`, also followed by `-`, `_` or `.` and more text (rule `stale-clone`) | Possibly a stale copy of a project, possibly the only copy of something |
