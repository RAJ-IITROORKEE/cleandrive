//! Policy: which folder names mark development leftovers, and which
//! locations belong to Windows or to installed software.
//!
//! A name match makes a folder a candidate for review. It is never proof that
//! the folder can be removed: an installed tool may need its `node_modules`,
//! and a folder called `bin` may hold hand-written scripts.

use std::path::{Component, Path};

use crate::manifest::ecosystem::{
    ANY, BOWER, COCOAPODS, DOTNET, GO, JVM, NODE, NONE, PHP, PYTHON, RUBY, RUST, SWIFT,
};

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
    /// Ecosystems whose manifest, found beside the folder, shows it can be
    /// produced again. See `manifest::ecosystem`.
    pub needs: u16,
}

const fn rule(
    id: &'static str,
    category: Category,
    needs: u16,
    description: &'static str,
    regenerate: &'static str,
) -> Rule {
    Rule {
        id,
        category,
        description,
        regenerate,
        needs,
    }
}

use Category::{BuildOutput, Cache, Dependencies, Review};

/// Folder names matched exactly and case-sensitively.
#[rustfmt::skip]
static EXACT: [Rule; 37] = [
    rule("node_modules", Dependencies, NODE, "Node.js dependencies", "npm/pnpm/yarn install"),
    rule("bower_components", Dependencies, BOWER, "Bower dependencies", "bower install"),
    rule("vendor", Dependencies, GO | PHP | RUBY, "Vendored dependencies (Go/PHP/Ruby)", "go mod / composer / bundle install"),
    rule("Pods", Dependencies, COCOAPODS, "CocoaPods dependencies", "pod install"),
    rule(".venv", Dependencies, PYTHON, "Python virtualenv", "python -m venv .venv && pip install -r requirements.txt"),
    rule("venv", Dependencies, PYTHON, "Python virtualenv", "python -m venv venv"),
    rule("dist", BuildOutput, ANY, "Compiler/bundler output", "build command"),
    rule("build", BuildOutput, ANY, "Build output", "build command"),
    rule("out", BuildOutput, ANY, "Build/export output", "build command"),
    rule("output", BuildOutput, ANY, "Build output", "build command"),
    rule(".next", BuildOutput, NODE, "Next.js build output", "next build"),
    rule(".nuxt", BuildOutput, NODE, "Nuxt build output", "nuxt build"),
    rule(".svelte-kit", BuildOutput, NODE, "SvelteKit output", "vite build"),
    rule(".output", BuildOutput, NODE, "Nuxt/Nitro output", "build command"),
    rule(".angular", BuildOutput, NODE, "Angular build cache", "ng build"),
    rule("target", BuildOutput, RUST | JVM, "Rust/JVM build output", "cargo build / mvn package"),
    rule("obj", BuildOutput, DOTNET, ".NET intermediate output", "dotnet build"),
    rule("DerivedData", BuildOutput, SWIFT | COCOAPODS, "Xcode build products", "xcodebuild"),
    rule(".turbo", Cache, NONE, "Turborepo cache", "auto on next run"),
    rule(".parcel-cache", Cache, NONE, "Parcel cache", "auto on next run"),
    rule(".vite", Cache, NONE, "Vite cache", "auto on next run"),
    rule(".eslintcache", Cache, NONE, "ESLint cache dir", "auto on next run"),
    rule("coverage", Cache, NONE, "Test coverage reports", "test with coverage"),
    rule(".nyc_output", Cache, NONE, "nyc coverage data", "test with coverage"),
    rule("__pycache__", Cache, NONE, "Python bytecode cache", "auto on next run"),
    rule(".pytest_cache", Cache, NONE, "pytest cache", "auto on next run"),
    rule(".mypy_cache", Cache, NONE, "mypy cache", "auto on next run"),
    rule(".ruff_cache", Cache, NONE, "Ruff cache", "auto on next run"),
    rule(".gradle", Cache, NONE, "Gradle build cache", "auto on next build"),
    rule("bin", Review, NONE, ".NET output OR hand-written scripts - verify first", "dotnet build (if build output)"),
    rule(".cache", Review, NONE, "Tool cache dir (webpack/babel/...)", "auto on next run"),
    rule(".vercel", Review, NONE, "Vercel CLI link/deploy metadata", "vercel link"),
    rule(".serverless", Review, NONE, "Serverless Framework packaging state", "serverless deploy"),
    rule("artifacts", Review, NONE, "Build artifacts store (project-specific)", "project build pipeline"),
    rule("tmp", Review, NONE, "Project temp dir (check it is not in use)", "auto"),
    rule("temp", Review, NONE, "Project temp dir (check it is not in use)", "auto"),
    rule("logs", Review, NONE, "Project log dir (usually safe to trim)", "auto"),
];

/// `.next-local`, `.next_build-check`: a Next.js build folder that is not the
/// live `.next` itself.
static NEXT_VARIANT: Rule = rule(
    "next-variant",
    Review,
    NONE,
    "Orphaned Next.js build variant",
    "next build",
);

/// `site-backup`, `api-deploy-2024`, `app-old`: a folder that looks like a
/// stale copy of a project.
static STALE_CLONE: Rule = rule(
    "stale-clone",
    Review,
    NONE,
    "Possible stale deploy/backup clone - verify first",
    "re-clone / re-deploy",
);

/// Version-control folders are protected: never matched and never entered.
///
/// Returns the entry a name stands for, as it is written in reports.
pub fn version_control_kind(name: &str) -> Option<&'static str> {
    match name {
        ".git" => Some(".git"),
        ".svn" => Some(".svn"),
        ".hg" => Some(".hg"),
        _ => None,
    }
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

// ------------------------------------------------------ protected locations

/// Folders at the top of a drive that belong to Windows or hold installed
/// software. A `node_modules` or `bin` inside them is part of a program, not
/// a leftover, so they are never searched.
const PROTECTED_AT_DRIVE_ROOT: [&str; 14] = [
    "Windows",
    "Windows.old",
    "Program Files",
    "Program Files (x86)",
    "ProgramData",
    "$Recycle.Bin",
    "System Volume Information",
    "Recovery",
    "PerfLogs",
    "MSOCache",
    "Config.Msi",
    "$WinREAgent",
    "$Windows.~BT",
    "$Windows.~WS",
];

/// Inside a user profile, `AppData` holds installed tools, their settings
/// and their data. So does every folder whose name starts with a dot:
/// `.vscode` holds editor extensions, `.cargo` and `.rustup` a toolchain,
/// `.codex` and `.claude` agent data, `.local` and `.cache` tool state.
const PROTECTED_IN_USER_PROFILE: &str = "AppData";

const USER_PROFILES: &str = "Users";

/// Where a folder sits, as far as protection is concerned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The root folder of a drive, such as `C:\`.
    DriveRoot,
    /// A user's profile folder, such as `C:\Users\name`.
    UserProfile,
    Elsewhere,
}

impl Place {
    /// Classifies an absolute folder path by its text alone.
    pub fn of(folder: &Path) -> Place {
        let Some(parent) = folder.parent() else {
            return Place::DriveRoot;
        };
        let parent_is_users = parent
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case(USER_PROFILES));
        let users_is_at_root = parent
            .parent()
            .is_some_and(|drive| drive.parent().is_none());
        if parent_is_users && users_is_at_root {
            Place::UserProfile
        } else {
            Place::Elsewhere
        }
    }
}

/// Whether a folder called `name`, found inside a folder at `place`, is
/// protected. Windows names are case-insensitive.
pub fn is_protected_child(place: Place, name: &str) -> bool {
    match place {
        Place::DriveRoot => PROTECTED_AT_DRIVE_ROOT
            .iter()
            .any(|protected| name.eq_ignore_ascii_case(protected)),
        Place::UserProfile => {
            name.eq_ignore_ascii_case(PROTECTED_IN_USER_PROFILE) || name.starts_with('.')
        }
        Place::Elsewhere => false,
    }
}

/// Whether an absolute path is a protected folder or lies inside one.
pub fn is_protected_path(absolute: &Path) -> bool {
    let names: Vec<&str> = absolute
        .components()
        .filter_map(|component| match component {
            Component::Normal(name) => Some(name.to_str().unwrap_or("")),
            _ => None,
        })
        .collect();
    match names.as_slice() {
        [first, ..] if is_protected_child(Place::DriveRoot, first) => true,
        [users, _, third, ..] => {
            users.eq_ignore_ascii_case(USER_PROFILES)
                && is_protected_child(Place::UserProfile, third)
        }
        _ => false,
    }
}
