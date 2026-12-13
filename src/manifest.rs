//! Policy: which files show that a project can rebuild its dependencies or
//! build output.
//!
//! A manifest beside a target is evidence, not proof. It says the folder was
//! probably produced from something that is still there.

/// Groups of tools that share a kind of manifest. One bit each.
pub mod ecosystem {
    pub const NODE: u16 = 1 << 0;
    pub const BOWER: u16 = 1 << 1;
    pub const PYTHON: u16 = 1 << 2;
    pub const RUST: u16 = 1 << 3;
    pub const JVM: u16 = 1 << 4;
    pub const GO: u16 = 1 << 5;
    pub const PHP: u16 = 1 << 6;
    pub const RUBY: u16 = 1 << 7;
    pub const DOTNET: u16 = 1 << 8;
    pub const COCOAPODS: u16 = 1 << 9;
    pub const SWIFT: u16 = 1 << 10;
    pub const NATIVE: u16 = 1 << 11;

    /// No manifest is needed to regenerate the folder.
    pub const NONE: u16 = 0;
    /// Any known manifest will do.
    pub const ANY: u16 = u16::MAX;
}

struct Known {
    /// A whole file name, or `*.suffix`.
    pattern: &'static str,
    ecosystem: u16,
}

/// At most 32 entries: each one is a bit in `ManifestSet`.
static KNOWN: [Known; 21] = [
    known("package.json", ecosystem::NODE),
    known("bower.json", ecosystem::BOWER),
    known("pyproject.toml", ecosystem::PYTHON),
    known("requirements.txt", ecosystem::PYTHON),
    known("Pipfile", ecosystem::PYTHON),
    known("setup.py", ecosystem::PYTHON),
    known("Cargo.toml", ecosystem::RUST),
    known("pom.xml", ecosystem::JVM),
    known("build.gradle", ecosystem::JVM),
    known("build.gradle.kts", ecosystem::JVM),
    known("go.mod", ecosystem::GO),
    known("composer.json", ecosystem::PHP),
    known("Gemfile", ecosystem::RUBY),
    known("Podfile", ecosystem::COCOAPODS),
    known("Package.swift", ecosystem::SWIFT),
    known("*.csproj", ecosystem::DOTNET),
    known("*.fsproj", ecosystem::DOTNET),
    known("*.vbproj", ecosystem::DOTNET),
    known("*.sln", ecosystem::DOTNET),
    known("CMakeLists.txt", ecosystem::NATIVE),
    known("Makefile", ecosystem::NATIVE),
];

const fn known(pattern: &'static str, ecosystem: u16) -> Known {
    Known { pattern, ecosystem }
}

/// The manifests seen directly inside one folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ManifestSet(u32);

impl ManifestSet {
    /// Remembers `file_name` if it is a known manifest. Windows file names
    /// are case-insensitive, so the comparison ignores ASCII case.
    pub fn note(&mut self, file_name: &str) {
        for (index, entry) in KNOWN.iter().enumerate() {
            let matches = match entry.pattern.strip_prefix('*') {
                Some(suffix) => ends_with_ignore_case(file_name, suffix),
                None => file_name.eq_ignore_ascii_case(entry.pattern),
            };
            if matches {
                self.0 |= 1 << index;
            }
        }
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The manifests that were seen, in the order of the table above.
    pub fn names(self) -> impl Iterator<Item = &'static str> {
        KNOWN
            .iter()
            .enumerate()
            .filter(move |(index, _)| self.0 & (1 << index) != 0)
            .map(|(_, entry)| entry.pattern)
    }

    /// The first manifest seen that belongs to one of the wanted ecosystems.
    pub fn first_for(self, ecosystems: u16) -> Option<&'static str> {
        KNOWN
            .iter()
            .enumerate()
            .find(|(index, entry)| self.0 & (1 << index) != 0 && entry.ecosystem & ecosystems != 0)
            .map(|(_, entry)| entry.pattern)
    }
}

fn ends_with_ignore_case(text: &str, suffix: &str) -> bool {
    let text = text.as_bytes();
    let suffix = suffix.as_bytes();
    text.len() > suffix.len() && text[text.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
}
