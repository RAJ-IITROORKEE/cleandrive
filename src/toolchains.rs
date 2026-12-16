//! Installed versions of compilers, runtimes, SDKs and editor extensions,
//! which pile up because installing a new one rarely removes the old.
//!
//! For each family the default locations are listed, each version is
//! measured, and the version in use is marked where the tool's own settings
//! say which one that is. A version counts as older when a newer one of the
//! same family is installed and nothing says it is in use. Nothing is run
//! and nothing is changed; each family names its owner's way to uninstall.

use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};

use crate::budget::Deadline;
use crate::entry::{self, EntryKind};

#[derive(Clone, Copy)]
enum Base {
    Profile,
    Local,
    Roaming,
    ProgramFiles,
}

/// How the versions of a family are laid out.
#[derive(Clone, Copy)]
enum Layout {
    /// Every folder inside the location is one version.
    Folders,
    /// Folders named `<id>-<version>`: several ids side by side.
    Extensions,
    /// Folders inside every folder of the location: `<kind>\<version>`.
    Nested,
}

struct Family {
    id: &'static str,
    name: &'static str,
    base: Base,
    relative: &'static str,
    layout: Layout,
    uninstall: &'static str,
}

const fn family(
    id: &'static str,
    name: &'static str,
    base: Base,
    relative: &'static str,
    layout: Layout,
    uninstall: &'static str,
) -> Family {
    Family {
        id,
        name,
        base,
        relative,
        layout,
        uninstall,
    }
}

static FAMILIES: [Family; 19] = [
    family(
        "rustup",
        "Rust toolchains (rustup)",
        Base::Profile,
        ".rustup\\toolchains",
        Layout::Folders,
        "rustup toolchain uninstall <name>",
    ),
    family(
        "nvm",
        "Node.js versions (nvm-windows)",
        Base::Roaming,
        "nvm",
        Layout::Folders,
        "nvm uninstall <version>",
    ),
    family(
        "fnm",
        "Node.js versions (fnm)",
        Base::Roaming,
        "fnm\\node-versions",
        Layout::Folders,
        "fnm uninstall <version>",
    ),
    family(
        "volta",
        "Node.js versions (Volta)",
        Base::Local,
        "Volta\\tools\\image\\node",
        Layout::Folders,
        "remove it from Volta's tools folder after `volta list` shows it unused",
    ),
    family(
        "pyenv",
        "Python versions (pyenv-win)",
        Base::Profile,
        ".pyenv\\pyenv-win\\versions",
        Layout::Folders,
        "pyenv uninstall <version>",
    ),
    family(
        "uv-python",
        "Python versions (uv)",
        Base::Roaming,
        "uv\\python",
        Layout::Folders,
        "uv python uninstall <version>",
    ),
    family(
        "python-org",
        "Python versions (python.org installer)",
        Base::Local,
        "Programs\\Python",
        Layout::Folders,
        "Windows Settings > Apps > Installed apps",
    ),
    family(
        "jdks",
        "Java JDKs (IDE downloads)",
        Base::Profile,
        ".jdks",
        Layout::Folders,
        "the IDE's Project Structure > SDKs, or remove the folder",
    ),
    family(
        "java",
        "Java JDKs (installed)",
        Base::ProgramFiles,
        "Java",
        Layout::Folders,
        "Windows Settings > Apps > Installed apps",
    ),
    family(
        "adoptium",
        "Java JDKs (Eclipse Adoptium)",
        Base::ProgramFiles,
        "Eclipse Adoptium",
        Layout::Folders,
        "Windows Settings > Apps > Installed apps",
    ),
    family(
        "go-sdks",
        "Go SDKs (golang.org/dl)",
        Base::Profile,
        "sdk",
        Layout::Folders,
        "remove the folder; `go` downloads it again when needed",
    ),
    family(
        "gradle",
        "Gradle distributions",
        Base::Profile,
        ".gradle\\wrapper\\dists",
        Layout::Folders,
        "stop Gradle (`gradle --stop`); a project's wrapper downloads its version again",
    ),
    family(
        "android-images",
        "Android system images",
        Base::Local,
        "Android\\Sdk\\system-images",
        Layout::Nested,
        "sdkmanager --uninstall \"system-images;<api>;<tag>;<abi>\"",
    ),
    family(
        "android-build-tools",
        "Android build tools",
        Base::Local,
        "Android\\Sdk\\build-tools",
        Layout::Folders,
        "sdkmanager --uninstall \"build-tools;<version>\"",
    ),
    family(
        "android-ndk",
        "Android NDKs",
        Base::Local,
        "Android\\Sdk\\ndk",
        Layout::Folders,
        "sdkmanager --uninstall \"ndk;<version>\"",
    ),
    family(
        "dotnet-sdk",
        ".NET SDKs",
        Base::ProgramFiles,
        "dotnet\\sdk",
        Layout::Folders,
        "the .NET uninstall tool (dotnet-core-uninstall), or Installed apps",
    ),
    family(
        "vscode-extensions",
        "VS Code extensions",
        Base::Profile,
        ".vscode\\extensions",
        Layout::Extensions,
        "VS Code removes versions it marked obsolete on its next start; otherwise uninstall in the Extensions view",
    ),
    family(
        "cursor-extensions",
        "Cursor extensions",
        Base::Profile,
        ".cursor\\extensions",
        Layout::Extensions,
        "uninstall in Cursor's Extensions view",
    ),
    family(
        "windsurf-extensions",
        "Windsurf extensions",
        Base::Profile,
        ".windsurf\\extensions",
        Layout::Extensions,
        "uninstall in Windsurf's Extensions view",
    ),
];

pub struct Version {
    pub name: String,
    /// The id of an extension, or the kind of a nested version.
    pub group: String,
    pub path: PathBuf,
    pub bytes: u64,
    pub files: u64,
    pub newest_write: u64,
    /// `Some(true)` when the tool's settings say it is in use,
    /// `Some(false)` when they say it is not (VS Code's obsolete list).
    pub in_use: Option<bool>,
    pub older: bool,
}

pub struct Found {
    pub id: &'static str,
    pub name: &'static str,
    pub location: PathBuf,
    pub uninstall: &'static str,
    pub versions: Vec<Version>,
}

pub struct Outcome {
    pub families: Vec<Found>,
    pub known: usize,
    pub time_limit_reached: bool,
}

fn base(kind: Base) -> Option<PathBuf> {
    let name = match kind {
        Base::Profile => "USERPROFILE",
        Base::Local => "LOCALAPPDATA",
        Base::Roaming => "APPDATA",
        Base::ProgramFiles => "ProgramFiles",
    };
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

fn folders(path: &Path) -> Vec<(String, PathBuf)> {
    let Ok(reader) = fs::read_dir(path) else {
        return Vec::new();
    };
    let mut found: Vec<(String, PathBuf)> = reader
        .flatten()
        .filter(|entry| {
            entry.metadata().is_ok_and(|metadata| {
                entry::classify_with(&metadata, || entry.path()) == EntryKind::Directory
            })
        })
        .filter_map(|entry| Some((entry.file_name().to_str()?.to_string(), entry.path())))
        .filter(|(name, _)| !name.starts_with('.'))
        .collect();
    found.sort();
    found
}

/// Compares version names part by part, numbers as numbers.
pub fn compare_versions(left: &str, right: &str) -> Ordering {
    let parts = |text: &str| -> Vec<(u64, String)> {
        let mut parts = Vec::new();
        let mut number = String::new();
        let mut word = String::new();
        for character in text.chars() {
            if character.is_ascii_digit() {
                if !word.is_empty() {
                    parts.push((0, std::mem::take(&mut word)));
                }
                number.push(character);
            } else {
                if !number.is_empty() {
                    parts.push((number.parse().unwrap_or(0), String::new()));
                    number.clear();
                }
                if character.is_alphanumeric() {
                    word.push(character.to_ascii_lowercase());
                }
            }
        }
        if !number.is_empty() {
            parts.push((number.parse().unwrap_or(0), String::new()));
        }
        if !word.is_empty() {
            parts.push((0, word));
        }
        parts
    };
    parts(left).cmp(&parts(right))
}

/// Splits `publisher.name-1.2.3` or `publisher.name-1.2.3-win32-x64` into
/// the extension id and its version.
fn split_extension(folder: &str) -> (String, String) {
    let bytes = folder.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b'-' && bytes.get(index + 1).is_some_and(u8::is_ascii_digit) {
            return (
                folder[..index].to_ascii_lowercase(),
                folder[index + 1..].to_string(),
            );
        }
    }
    (folder.to_ascii_lowercase(), String::new())
}

pub fn measure(deadline: Deadline) -> Outcome {
    let mut outcome = Outcome {
        families: Vec::new(),
        known: FAMILIES.len(),
        time_limit_reached: false,
    };
    for family in &FAMILIES {
        let Some(base) = base(family.base) else {
            continue;
        };
        let location = base.join(family.relative);
        let Ok(location) = crate::scope::resolve_known_location(&location) else {
            continue;
        };
        let mut versions = Vec::new();
        let candidates: Vec<(String, String, PathBuf)> = match family.layout {
            Layout::Folders => folders(&location)
                .into_iter()
                .filter(|(name, _)| family.id != "nvm" || name.starts_with('v'))
                .map(|(name, path)| (family.id.to_string(), name, path))
                .collect(),
            Layout::Extensions => folders(&location)
                .into_iter()
                .map(|(name, path)| {
                    let (id, version) = split_extension(&name);
                    (id, if version.is_empty() { name } else { version }, path)
                })
                .collect(),
            Layout::Nested => folders(&location)
                .into_iter()
                .flat_map(|(kind, path)| {
                    folders(&path)
                        .into_iter()
                        .map(move |(name, inner)| (kind.clone(), name, inner))
                })
                .collect(),
        };
        for (group, name, path) in candidates {
            if deadline.passed() {
                outcome.time_limit_reached = true;
                break;
            }
            let (bytes, files, newest_write) = size(&path, deadline);
            versions.push(Version {
                name,
                group,
                path,
                bytes,
                files,
                newest_write,
                in_use: None,
                older: false,
            });
        }
        if versions.is_empty() {
            continue;
        }
        mark_in_use(family.id, &location, &mut versions);
        mark_older(&mut versions);
        versions.sort_by(|left, right| {
            right
                .bytes
                .cmp(&left.bytes)
                .then_with(|| left.path.cmp(&right.path))
        });
        outcome.families.push(Found {
            id: family.id,
            name: family.name,
            location,
            uninstall: family.uninstall,
            versions,
        });
    }
    outcome.families.sort_by(|left, right| {
        let total = |found: &Found| {
            found
                .versions
                .iter()
                .map(|version| version.bytes)
                .sum::<u64>()
        };
        total(right)
            .cmp(&total(left))
            .then_with(|| left.id.cmp(right.id))
    });
    outcome
}

/// Marks what the tool's own settings say is in use.
fn mark_in_use(id: &str, location: &Path, versions: &mut [Version]) {
    let read = |path: PathBuf| fs::read_to_string(path).ok();
    let mut used: Vec<String> = Vec::new();
    match id {
        "rustup" => {
            if let Some(settings) = location
                .parent()
                .and_then(|rustup| read(rustup.join("settings.toml")))
            {
                for line in settings.lines() {
                    if let Some((key, value)) = line.split_once('=') {
                        let value = value.trim().trim_matches('"').to_string();
                        if key.trim() == "default_toolchain" || key.trim().starts_with('"') {
                            used.push(value);
                        }
                    }
                }
            }
            for version in versions.iter_mut() {
                if used.iter().any(|name| {
                    version.name == *name || version.name.starts_with(&format!("{name}-"))
                }) {
                    version.in_use = Some(true);
                }
            }
        }
        "nvm" | "fnm" => {
            let link = if id == "nvm" {
                read(location.join("settings.txt")).and_then(|settings| {
                    settings.lines().find_map(|line| {
                        line.strip_prefix("path:")
                            .map(|path| PathBuf::from(path.trim()))
                    })
                })
            } else {
                location
                    .parent()
                    .map(|fnm| fnm.join("aliases").join("default"))
            };
            if let Some(target) = link.and_then(|link| fs::read_link(link).ok()) {
                let target = target.to_string_lossy().to_lowercase();
                for version in versions.iter_mut() {
                    if target.contains(&version.name.to_lowercase()) {
                        version.in_use = Some(true);
                    }
                }
            }
        }
        "pyenv" => {
            if let Some(global) = location
                .parent()
                .and_then(|pyenv| read(pyenv.join("version")))
            {
                used.extend(global.lines().map(|line| line.trim().to_string()));
            }
            for version in versions.iter_mut() {
                if used.contains(&version.name) {
                    version.in_use = Some(true);
                }
            }
        }
        "jdks" | "java" | "adoptium" => {
            if let Some(home) = std::env::var_os("JAVA_HOME") {
                let home = home.to_string_lossy().trim_end_matches('\\').to_lowercase();
                for version in versions.iter_mut() {
                    if version.path.to_string_lossy().to_lowercase() == home {
                        version.in_use = Some(true);
                    }
                }
            }
        }
        "vscode-extensions" | "cursor-extensions" | "windsurf-extensions" => {
            if let Some(obsolete) = read(location.join(".obsolete"))
                && let Ok(crate::json::Value::Object(members)) = crate::json::parse(&obsolete)
            {
                for version in versions.iter_mut() {
                    let folder = version
                        .path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("");
                    if members
                        .iter()
                        .any(|(name, _)| name.eq_ignore_ascii_case(folder))
                    {
                        version.in_use = Some(false);
                    }
                }
            }
        }
        _ => {}
    }
}

/// A version is older when it is marked obsolete, or when it is not the
/// one in use while another of its group is, or, when nothing says which
/// is in use, when a newer one of its group is installed. Named channels
/// such as `stable` or `nightly` have no order and are never older by name.
fn mark_older(versions: &mut [Version]) {
    let groups: std::collections::BTreeSet<String> = versions
        .iter()
        .map(|version| version.group.clone())
        .collect();
    for group in groups {
        let newest = versions
            .iter()
            .filter(|version| version.group == group && version.in_use != Some(false))
            .max_by(|left, right| compare_versions(&left.name, &right.name))
            .map(|version| version.path.clone());
        let any_in_use = versions
            .iter()
            .any(|version| version.group == group && version.in_use == Some(true));
        for version in versions.iter_mut().filter(|version| version.group == group) {
            let lower = version.name.to_ascii_lowercase();
            let is_channel = !lower.contains(|character: char| character.is_ascii_digit())
                || ["stable", "beta", "nightly"]
                    .iter()
                    .any(|channel| lower.starts_with(channel));
            version.older = match version.in_use {
                Some(false) => true,
                Some(true) => false,
                None if is_channel => false,
                None if any_in_use => true,
                None => newest.as_ref() != Some(&version.path),
            };
        }
    }
}

fn size(folder: &Path, deadline: Deadline) -> (u64, u64, u64) {
    use std::os::windows::fs::MetadataExt;
    let (mut bytes, mut files, mut newest) = (0_u64, 0_u64, 0_u64);
    let mut pending = vec![folder.to_path_buf()];
    while let Some(current) = pending.pop() {
        if deadline.passed() {
            break;
        }
        let Ok(reader) = fs::read_dir(&current) else {
            continue;
        };
        for entry in reader.flatten() {
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            match entry::classify_with(&metadata, || entry.path()) {
                EntryKind::File => {
                    bytes = bytes.saturating_add(metadata.len());
                    files += 1;
                    newest = newest.max(metadata.last_write_time());
                }
                EntryKind::Directory | EntryKind::OsDirectory => pending.push(entry.path()),
                EntryKind::Link | EntryKind::NotLocal => {}
            }
        }
    }
    (bytes, files, newest)
}

/// Which family of toolchain versions a path belongs to.
pub struct Identity {
    pub id: &'static str,
    pub name: &'static str,
    pub uninstall: &'static str,
    pub location: PathBuf,
    /// The folder directly below the family's location: usually a version.
    pub version: Option<String>,
}

pub fn identify(path: &Path) -> Option<Identity> {
    FAMILIES.iter().find_map(|family| {
        let location = base(family.base)?.join(family.relative);
        if !crate::scope::within(path, &location) {
            return None;
        }
        let version = path
            .strip_prefix(&location)
            .ok()
            .and_then(|rest| rest.components().next())
            .map(|first| first.as_os_str().to_string_lossy().into_owned());
        Some(Identity {
            id: family.id,
            name: family.name,
            uninstall: family.uninstall,
            location,
            version,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::{compare_versions, split_extension};
    use std::cmp::Ordering;

    #[test]
    fn versions_compare_by_their_numbers() {
        assert_eq!(compare_versions("v20.11.0", "v9.1.0"), Ordering::Greater);
        assert_eq!(
            compare_versions(
                "1.97.1-x86_64-pc-windows-msvc",
                "1.85.0-x86_64-pc-windows-msvc"
            ),
            Ordering::Greater
        );
        assert_eq!(compare_versions("3.12.4", "3.12.10"), Ordering::Less);
        assert_eq!(
            compare_versions("gradle-8.10-bin", "gradle-8.9-bin"),
            Ordering::Greater
        );
    }

    #[test]
    fn extension_folders_split_into_id_and_version() {
        assert_eq!(
            split_extension("ms-python.python-2024.4.1"),
            ("ms-python.python".to_string(), "2024.4.1".to_string())
        );
        assert_eq!(
            split_extension("rust-lang.rust-analyzer-0.3.2-win32-x64"),
            (
                "rust-lang.rust-analyzer".to_string(),
                "0.3.2-win32-x64".to_string()
            )
        );
        assert_eq!(
            split_extension("ms-vscode.cpptools-1.20.5-win32-x64"),
            (
                "ms-vscode.cpptools".to_string(),
                "1.20.5-win32-x64".to_string()
            )
        );
    }
}
