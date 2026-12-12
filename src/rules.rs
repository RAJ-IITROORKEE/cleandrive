//! Policy: which folder names mark development leftovers.
//!
//! A name match makes a folder a candidate for review. It is never proof that
//! the folder can be removed: an installed tool may need its `node_modules`,
//! and a folder called `bin` may hold hand-written scripts.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    /// Packages fetched by a package manager.
    Dependencies,
    /// Files produced by a compiler or bundler.
    BuildOutput,
    /// Tool caches and generated reports.
    Cache,
    /// Often a leftover, but the name alone says little.
    Review,
}

impl Category {
    pub fn as_str(self) -> &'static str {
        match self {
            Category::Dependencies => "dependencies",
            Category::BuildOutput => "build-output",
            Category::Cache => "cache",
            Category::Review => "review",
        }
    }
}

#[derive(Debug)]
pub struct Rule {
    /// Stable identifier used in reports. For exact rules it is the folder name.
    pub id: &'static str,
    pub category: Category,
    pub description: &'static str,
    /// How the folder usually comes back if it is removed.
    pub regenerate: &'static str,
}

const fn rule(
    id: &'static str,
    category: Category,
    description: &'static str,
    regenerate: &'static str,
) -> Rule {
    Rule {
        id,
        category,
        description,
        regenerate,
    }
}

use Category::{BuildOutput, Cache, Dependencies, Review};

/// Folder names matched exactly and case-sensitively.
static EXACT: [Rule; 37] = [
    rule(
        "node_modules",
        Dependencies,
        "Node.js dependencies",
        "npm/pnpm/yarn install",
    ),
    rule(
        "bower_components",
        Dependencies,
        "Bower dependencies",
        "bower install",
    ),
    rule(
        "vendor",
        Dependencies,
        "Vendored dependencies (Go/PHP/Ruby)",
        "go mod / composer / bundle install",
    ),
    rule(
        "Pods",
        Dependencies,
        "CocoaPods dependencies",
        "pod install",
    ),
    rule(
        ".venv",
        Dependencies,
        "Python virtualenv",
        "python -m venv .venv && pip install -r requirements.txt",
    ),
    rule(
        "venv",
        Dependencies,
        "Python virtualenv",
        "python -m venv venv",
    ),
    rule(
        "dist",
        BuildOutput,
        "Compiler/bundler output",
        "build command",
    ),
    rule("build", BuildOutput, "Build output", "build command"),
    rule("out", BuildOutput, "Build/export output", "build command"),
    rule("output", BuildOutput, "Build output", "build command"),
    rule(".next", BuildOutput, "Next.js build output", "next build"),
    rule(".nuxt", BuildOutput, "Nuxt build output", "nuxt build"),
    rule(".svelte-kit", BuildOutput, "SvelteKit output", "vite build"),
    rule(".output", BuildOutput, "Nuxt/Nitro output", "build command"),
    rule(".angular", BuildOutput, "Angular build cache", "ng build"),
    rule(
        "target",
        BuildOutput,
        "Rust/JVM build output",
        "cargo build / mvn package",
    ),
    rule(
        "obj",
        BuildOutput,
        ".NET intermediate output",
        "dotnet build",
    ),
    rule(
        "DerivedData",
        BuildOutput,
        "Xcode build products",
        "xcodebuild",
    ),
    rule(".turbo", Cache, "Turborepo cache", "auto on next run"),
    rule(".parcel-cache", Cache, "Parcel cache", "auto on next run"),
    rule(".vite", Cache, "Vite cache", "auto on next run"),
    rule(
        ".eslintcache",
        Cache,
        "ESLint cache dir",
        "auto on next run",
    ),
    rule(
        "coverage",
        Cache,
        "Test coverage reports",
        "test with coverage",
    ),
    rule(
        ".nyc_output",
        Cache,
        "nyc coverage data",
        "test with coverage",
    ),
    rule(
        "__pycache__",
        Cache,
        "Python bytecode cache",
        "auto on next run",
    ),
    rule(".pytest_cache", Cache, "pytest cache", "auto on next run"),
    rule(".mypy_cache", Cache, "mypy cache", "auto on next run"),
    rule(".ruff_cache", Cache, "Ruff cache", "auto on next run"),
    rule(".gradle", Cache, "Gradle build cache", "auto on next build"),
    rule(
        "bin",
        Review,
        ".NET output OR hand-written scripts - verify first",
        "dotnet build (if build output)",
    ),
    rule(
        ".cache",
        Review,
        "Tool cache dir (webpack/babel/...)",
        "auto on next run",
    ),
    rule(
        ".vercel",
        Review,
        "Vercel CLI link/deploy metadata",
        "vercel link",
    ),
    rule(
        ".serverless",
        Review,
        "Serverless Framework packaging state",
        "serverless deploy",
    ),
    rule(
        "artifacts",
        Review,
        "Build artifacts store (project-specific)",
        "project build pipeline",
    ),
    rule(
        "tmp",
        Review,
        "Project temp dir (check it is not in use)",
        "auto",
    ),
    rule(
        "temp",
        Review,
        "Project temp dir (check it is not in use)",
        "auto",
    ),
    rule(
        "logs",
        Review,
        "Project log dir (usually safe to trim)",
        "auto",
    ),
];

/// `.next-local`, `.next_build-check`: a Next.js build folder that is not the
/// live `.next` itself.
static NEXT_VARIANT: Rule = rule(
    "next-variant",
    Review,
    "Orphaned Next.js build variant",
    "next build",
);

/// `site-backup`, `api-deploy-2024`, `app-old`: a folder that looks like a
/// stale copy of a project.
static STALE_CLONE: Rule = rule(
    "stale-clone",
    Review,
    "Possible stale deploy/backup clone - verify first",
    "re-clone / re-deploy",
);

/// Version-control folders are protected: never matched and never entered.
pub fn is_version_control(name: &str) -> bool {
    matches!(name, ".git" | ".svn" | ".hg")
}

/// The first rule that matches a folder name: exact names, then patterns.
pub fn match_directory(name: &str) -> Option<&'static Rule> {
    if let Some(exact) = EXACT.iter().find(|rule| rule.id == name) {
        return Some(exact);
    }
    if is_next_variant(name) {
        return Some(&NEXT_VARIANT);
    }
    if is_stale_clone(name) {
        return Some(&STALE_CLONE);
    }
    None
}

/// Every rule, in a fixed order, for the legend of a report.
pub fn all() -> impl Iterator<Item = &'static Rule> {
    EXACT.iter().chain([&NEXT_VARIANT, &STALE_CLONE])
}

/// `.next`, any letter case, then `-` or `_`, then at least one more character.
fn is_next_variant(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() > 6 && bytes[..5].eq_ignore_ascii_case(b".next") && matches!(bytes[5], b'-' | b'_')
}

/// A `-deploy`, `-backup`, `-old` or `-copy` suffix, any letter case, either
/// at the very end or followed by `-`, `_` or `.` and at least one character.
fn is_stale_clone(name: &str) -> bool {
    const WORDS: [&[u8]; 4] = [b"deploy", b"backup", b"old", b"copy"];

    let bytes = name.as_bytes();
    bytes
        .iter()
        .enumerate()
        .filter(|(_, byte)| **byte == b'-')
        .any(|(dash, _)| {
            let rest = &bytes[dash + 1..];
            WORDS.iter().any(|word| {
                if rest.len() < word.len() || !rest[..word.len()].eq_ignore_ascii_case(word) {
                    return false;
                }
                let tail = &rest[word.len()..];
                tail.is_empty() || (matches!(tail[0], b'-' | b'_' | b'.') && tail.len() > 1)
            })
        })
}
