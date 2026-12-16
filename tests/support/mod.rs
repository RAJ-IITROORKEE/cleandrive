//! Shared helpers for the process-level tests: throwaway fixture trees, a
//! runner for the built executable, and a small strict JSON parser that is
//! independent of the program's own JSON writer.

#![allow(dead_code)] // Each test file uses a different part of this module.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// ---------------------------------------------------------------- fixtures

/// A generated folder tree under Cargo's test scratch directory. It is
/// removed again when the value is dropped.
pub struct Fixture {
    root: PathBuf,
}

impl Fixture {
    pub fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", process::id()));
        if root.exists() {
            fs::remove_dir_all(&root).expect("a stale fixture should be removable");
        }
        fs::create_dir_all(&root).expect("the fixture root should be creatable");
        Fixture { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Absolute path of a `/`-separated path inside the fixture.
    pub fn path(&self, relative: &str) -> PathBuf {
        relative
            .split('/')
            .fold(self.root.clone(), |path, part| path.join(part))
    }

    pub fn dir(&self, relative: &str) {
        fs::create_dir_all(self.path(relative)).expect("a fixture folder should be creatable");
    }

    pub fn file(&self, relative: &str, bytes: usize) {
        let path = self.path(relative);
        let parent = path.parent().expect("a fixture file has a parent");
        fs::create_dir_all(parent).expect("a fixture folder should be creatable");
        fs::write(&path, vec![b'x'; bytes]).expect("a fixture file should be writable");
    }

    /// Writes a file with exactly these bytes.
    pub fn file_with(&self, relative: &str, content: &[u8]) {
        let path = self.path(relative);
        let parent = path.parent().expect("a fixture file has a parent");
        fs::create_dir_all(parent).expect("a fixture folder should be creatable");
        fs::write(&path, content).expect("a fixture file should be writable");
    }

    /// Gives an existing file a second name. Both names share one storage.
    pub fn hard_link(&self, existing: &str, new_name: &str) {
        let path = self.path(new_name);
        let parent = path.parent().expect("a fixture file has a parent");
        fs::create_dir_all(parent).expect("a fixture folder should be creatable");
        fs::hard_link(self.path(existing), path).expect("a hard link should be creatable");
    }

    /// Creates an NTFS junction, which needs no special privilege.
    pub fn junction(&self, link: &str, destination: &str) {
        let status = Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(self.path(link))
            .arg(self.path(destination))
            .output()
            .expect("cmd should start");
        assert!(status.status.success(), "mklink /J failed: {status:?}");
    }

    /// Forbids everyone from listing a folder until the returned guard is
    /// dropped. The owner keeps the right to lift the ban again.
    pub fn deny_listing(&self, relative: &str) -> DenyGuard {
        let path = self.path(relative);
        let output = Command::new("icacls")
            .arg(&path)
            .args(["/deny", "*S-1-1-0:(RD)"])
            .output()
            .expect("icacls should start");
        assert!(output.status.success(), "icacls /deny failed: {output:?}");
        DenyGuard { path }
    }

    /// Sets the last-write time of one file to `days` days ago.
    pub fn age(&self, relative: &str, days: u64) {
        set_age(&self.path(relative), days);
    }

    /// Sets the last-write time of every file in the fixture to `days` days ago.
    pub fn age_all(&self, days: u64) {
        let mut pending = vec![self.root.clone()];
        while let Some(folder) = pending.pop() {
            for entry in fs::read_dir(&folder).expect("a fixture folder should be listable") {
                let entry = entry.expect("a fixture entry should be readable");
                let kind = entry.file_type().expect("a fixture entry kind");
                if kind.is_dir() {
                    pending.push(entry.path());
                } else if kind.is_file() {
                    set_age(&entry.path(), days);
                }
            }
        }
    }

    /// Marks a folder hidden and system, as Windows marks its own folders,
    /// until the returned guard is dropped.
    pub fn mark_os_owned(&self, relative: &str) -> OsOwnedGuard {
        let path = self.path(relative);
        let output = Command::new("attrib")
            .args(["+s", "+h"])
            .arg(&path)
            .output()
            .expect("attrib should start");
        assert!(output.status.success(), "attrib +s +h failed: {output:?}");
        OsOwnedGuard { path }
    }

    /// Maps an unused drive letter onto the fixture root with `subst`, so a
    /// drive-root scan can run on a generated tree. The mapping lasts until
    /// the returned guard is dropped.
    pub fn as_drive(&self) -> MappedDrive {
        let lock = lock_drive_letters();
        let letter = unused_drive_letter();
        let output = Command::new("subst")
            .arg(format!("{letter}:"))
            .arg(&self.root)
            .output()
            .expect("subst should start");
        assert!(output.status.success(), "subst failed: {output:?}");
        MappedDrive {
            letter,
            _lock: lock,
        }
    }
    /// Removes a junction itself, leaving its destination alone.
    pub fn remove_junction(&self, link: &str) {
        fs::remove_dir(self.path(link)).expect("a junction should be removable");
    }

    /// Every entry with its kind, size and last-write time, without entering
    /// links. Two equal snapshots mean the tree was not changed.
    pub fn snapshot(&self) -> Vec<String> {
        let mut rows = Vec::new();
        let mut pending = vec![self.root.clone()];
        while let Some(folder) = pending.pop() {
            for entry in fs::read_dir(&folder).expect("a fixture folder should be listable") {
                let entry = entry.expect("a fixture entry should be readable");
                let path = entry.path();
                let metadata = fs::symlink_metadata(&path).expect("fixture metadata");
                let kind = metadata.file_type();
                let modified = metadata
                    .modified()
                    .expect("a last-write time")
                    .duration_since(UNIX_EPOCH)
                    .expect("a time after 1970")
                    .as_nanos();
                let label = if kind.is_symlink() {
                    "link"
                } else if kind.is_dir() {
                    pending.push(path.clone());
                    "dir"
                } else {
                    "file"
                };
                let relative = path
                    .strip_prefix(&self.root)
                    .expect("an entry below the root");
                rows.push(format!(
                    "{}|{label}|{}|{modified}",
                    relative.display(),
                    metadata.len()
                ));
            }
        }
        rows.sort();
        rows
    }
}

/// Lifts a listing ban when dropped, so the fixture can be removed again.
pub struct DenyGuard {
    path: PathBuf,
}

impl Drop for DenyGuard {
    fn drop(&mut self) {
        let _ = Command::new("icacls")
            .arg(&self.path)
            .args(["/remove:d", "*S-1-1-0"])
            .output();
    }
}

/// Removes the hidden and system marks when dropped.
pub struct OsOwnedGuard {
    path: PathBuf,
}

impl Drop for OsOwnedGuard {
    fn drop(&mut self) {
        let _ = Command::new("attrib")
            .args(["-s", "-h"])
            .arg(&self.path)
            .output();
    }
}

/// A drive letter mapped onto a fixture. Unmapped when dropped.
pub struct MappedDrive {
    letter: char,
    _lock: MutexGuard<'static, ()>,
}

impl MappedDrive {
    /// The drive root, such as `X:\`.
    pub fn root(&self) -> PathBuf {
        PathBuf::from(format!("{}:\\", self.letter))
    }

    /// Absolute path of a `/`-separated path on the mapped drive.
    pub fn path(&self, relative: &str) -> PathBuf {
        relative
            .split('/')
            .fold(self.root(), |path, part| path.join(part))
    }
}

impl Drop for MappedDrive {
    fn drop(&mut self) {
        let _ = Command::new("subst")
            .arg(format!("{}:", self.letter))
            .arg("/D")
            .output();
    }
}

static DRIVE_LETTERS: Mutex<()> = Mutex::new(());

/// Held while a test depends on which drive letters are in use, so that two
/// tests running side by side cannot pick the same spare letter.
pub fn lock_drive_letters() -> MutexGuard<'static, ()> {
    DRIVE_LETTERS.lock().unwrap_or_else(PoisonError::into_inner)
}
/// A drive letter that no drive is using, searched from `Z` downwards.
pub fn unused_drive_letter() -> char {
    ('G'..='Z')
        .rev()
        .find(|letter| !Path::new(&format!("{letter}:\\")).exists())
        .expect("an unused drive letter")
}

fn set_age(path: &Path, days: u64) {
    let written = SystemTime::now() - Duration::from_secs(days * 86_400);
    fs::File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(written))
        .expect("a fixture file's last-write time should be settable");
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

// ------------------------------------------------------------------ runner

pub struct Run {
    pub status: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Runs the built executable and captures everything it produced.
pub fn cleandrive<I, S>(arguments: I) -> Run
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    run(Command::new(env!("CARGO_BIN_EXE_cleandrive")).args(arguments))
}

/// Like `cleandrive`, started in a given working directory.
pub fn cleandrive_in<I, S>(directory: &Path, arguments: I) -> Run
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    run(Command::new(env!("CARGO_BIN_EXE_cleandrive"))
        .current_dir(directory)
        .args(arguments))
}

/// Like `cleandrive`, with some environment variables set to folders and
/// others removed, so that a command which looks at the user's own folders
/// sees a generated tree instead.
pub fn cleandrive_with_environment<I, S>(
    arguments: I,
    set: &[(&str, &Path)],
    remove: &[&str],
) -> Run
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut command = Command::new(env!("CARGO_BIN_EXE_cleandrive"));
    command.args(arguments);
    for (name, folder) in set {
        command.env(name, folder);
    }
    for name in remove {
        command.env_remove(name);
    }
    run(&mut command)
}

fn run(command: &mut Command) -> Run {
    // The user's own policy file must not change what a test sees; a test
    // that wants one sets this itself.
    if !command
        .get_envs()
        .any(|(name, _)| name == "CLEANDRIVE_USER_POLICY")
    {
        command.env("CLEANDRIVE_USER_POLICY", "");
    }
    let output = command
        .output()
        .expect("the cleandrive binary should start");
    Run {
        status: output.status.code(),
        stdout: String::from_utf8(output.stdout).expect("stdout should be UTF-8"),
        stderr: String::from_utf8(output.stderr).expect("stderr should be UTF-8"),
    }
}

/// Runs `dev scan <root> --json` with extra options and parses the report.
/// Fails the test unless the scan exits 0 with an empty stderr.
pub fn dev_scan(root: &Path, options: &[&str]) -> Value {
    let mut arguments = vec![
        OsStr::new("dev"),
        OsStr::new("scan"),
        root.as_os_str(),
        OsStr::new("--json"),
    ];
    arguments.extend(options.iter().map(OsStr::new));
    let run = cleandrive(arguments);
    assert_eq!(run.status, Some(0), "stderr: {}", run.stderr);
    assert_eq!(run.stderr, "");
    parse_json(&run.stdout)
}

/// Runs `<command> <root> --json` with extra options and parses the report.
/// Fails the test unless the command exits 0 with an empty stderr.
pub fn report(command: &str, root: &Path, options: &[&str]) -> Value {
    let mut arguments = vec![OsStr::new(command), root.as_os_str(), OsStr::new("--json")];
    arguments.extend(options.iter().map(OsStr::new));
    let run = cleandrive(arguments);
    assert_eq!(run.status, Some(0), "stderr: {}", run.stderr);
    assert_eq!(run.stderr, "");
    parse_json(&run.stdout)
}

/// A reported path as a `/`-separated path relative to `root`.
pub fn relative(path: &str, root: &Path) -> String {
    let root = root.to_str().expect("a Unicode fixture root");
    // A drive root such as `X:\` already ends with a separator.
    let prefix = if root.ends_with('\\') {
        root.to_string()
    } else {
        format!("{root}\\")
    };
    path.strip_prefix(&prefix)
        .unwrap_or_else(|| panic!("path outside the root: {path}"))
        .replace('\\', "/")
}

/// The report's targets as `relative/path -> size`, relative to `root`.
pub fn target_sizes(report: &Value, root: &Path) -> BTreeMap<String, u64> {
    let root = root.to_str().expect("a Unicode fixture root");
    // A drive root such as `X:\` already ends with a separator.
    let prefix = if root.ends_with('\\') {
        root.to_string()
    } else {
        format!("{root}\\")
    };
    report
        .get("targets")
        .as_list()
        .iter()
        .map(|target| {
            let path = target.get("path").as_str();
            let relative = path
                .strip_prefix(&prefix)
                .unwrap_or_else(|| panic!("target outside the root: {path}"));
            (relative.replace('\\', "/"), target.get("size").as_u64())
        })
        .collect()
}

// -------------------------------------------------------------------- JSON

/// A parsed JSON value. Numbers are whole, and non-negative everywhere but
/// in a JSON-RPC error code; anything else fails the test.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(u64),
    /// A whole number below zero, kept as its distance from zero.
    Negative(u64),
    Text(String),
    List(Vec<Value>),
    Object(Vec<(String, Value)>),
}

impl Value {
    pub fn get(&self, key: &str) -> &Value {
        self.find(key)
            .unwrap_or_else(|| panic!("missing member {key:?} in {self:?}"))
    }

    pub fn find(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(members) => members
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            other => panic!("expected an object, found {other:?}"),
        }
    }

    pub fn keys(&self) -> Vec<&str> {
        match self {
            Value::Object(members) => members.iter().map(|(name, _)| name.as_str()).collect(),
            other => panic!("expected an object, found {other:?}"),
        }
    }

    pub fn as_u64(&self) -> u64 {
        match self {
            Value::Number(number) => *number,
            other => panic!("expected a number, found {other:?}"),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            Value::Text(text) => text,
            other => panic!("expected a string, found {other:?}"),
        }
    }

    pub fn as_bool(&self) -> bool {
        match self {
            Value::Bool(flag) => *flag,
            other => panic!("expected a boolean, found {other:?}"),
        }
    }

    pub fn as_list(&self) -> &[Value] {
        match self {
            Value::List(items) => items,
            other => panic!("expected an array, found {other:?}"),
        }
    }
}

/// Parses exactly one JSON document. Panics on anything RFC 8259 forbids:
/// raw control characters in strings, trailing commas, duplicate member
/// names, or text after the document.
pub fn parse_json(text: &str) -> Value {
    let mut parser = Parser {
        bytes: text.as_bytes(),
        at: 0,
    };
    let value = parser.value();
    parser.skip_whitespace();
    assert_eq!(
        parser.at,
        parser.bytes.len(),
        "text after the JSON document"
    );
    value
}

struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    fn peek(&self) -> u8 {
        *self
            .bytes
            .get(self.at)
            .unwrap_or_else(|| panic!("JSON ended early at byte {}", self.at))
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.bytes.get(self.at), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.at += 1;
        }
    }

    fn expect(&mut self, literal: &str) {
        let end = self.at + literal.len();
        assert_eq!(
            self.bytes.get(self.at..end),
            Some(literal.as_bytes()),
            "expected {literal:?} at byte {}",
            self.at
        );
        self.at = end;
    }

    fn value(&mut self) -> Value {
        self.skip_whitespace();
        match self.peek() {
            b'{' => self.object(),
            b'[' => self.list(),
            b'"' => Value::Text(self.string()),
            b't' => {
                self.expect("true");
                Value::Bool(true)
            }
            b'f' => {
                self.expect("false");
                Value::Bool(false)
            }
            b'n' => {
                self.expect("null");
                Value::Null
            }
            b'0'..=b'9' => self.number(),
            b'-' => {
                self.at += 1;
                match self.number() {
                    Value::Number(distance) if distance > 0 => Value::Negative(distance),
                    other => panic!("expected digits after a minus sign, found {other:?}"),
                }
            }
            other => panic!("unexpected byte {other:#04x} at {}", self.at),
        }
    }

    fn number(&mut self) -> Value {
        let start = self.at;
        while matches!(self.bytes.get(self.at), Some(b'0'..=b'9')) {
            self.at += 1;
        }
        let digits = std::str::from_utf8(&self.bytes[start..self.at]).expect("ASCII digits");
        assert!(
            digits == "0" || !digits.starts_with('0'),
            "leading zero in {digits}"
        );
        assert!(
            !matches!(self.bytes.get(self.at), Some(b'.' | b'e' | b'E')),
            "only whole numbers are expected"
        );
        Value::Number(digits.parse().expect("a number that fits in 64 bits"))
    }

    fn string(&mut self) -> String {
        self.expect("\"");
        let mut decoded = Vec::new();
        loop {
            let byte = self.peek();
            self.at += 1;
            match byte {
                b'"' => break,
                b'\\' => {
                    let escape = self.peek();
                    self.at += 1;
                    match escape {
                        b'"' | b'\\' | b'/' => decoded.push(escape),
                        b'n' => decoded.push(b'\n'),
                        b'r' => decoded.push(b'\r'),
                        b't' => decoded.push(b'\t'),
                        b'b' => decoded.push(0x08),
                        b'f' => decoded.push(0x0c),
                        b'u' => {
                            let hex = std::str::from_utf8(&self.bytes[self.at..self.at + 4])
                                .expect("four hex digits");
                            let code = u32::from_str_radix(hex, 16).expect("four hex digits");
                            self.at += 4;
                            let character =
                                char::from_u32(code).expect("an escape outside the surrogates");
                            decoded
                                .extend_from_slice(character.encode_utf8(&mut [0; 4]).as_bytes());
                        }
                        other => panic!("invalid escape \\{}", char::from(other)),
                    }
                }
                0x00..=0x1f => panic!("raw control character {byte:#04x} in a string"),
                other => decoded.push(other),
            }
        }
        String::from_utf8(decoded).expect("a UTF-8 string")
    }

    fn list(&mut self) -> Value {
        self.expect("[");
        let mut items = Vec::new();
        self.skip_whitespace();
        if self.peek() == b']' {
            self.at += 1;
            return Value::List(items);
        }
        loop {
            items.push(self.value());
            self.skip_whitespace();
            match self.peek() {
                b',' => self.at += 1,
                b']' => {
                    self.at += 1;
                    return Value::List(items);
                }
                other => panic!("expected ',' or ']', found {other:#04x}"),
            }
        }
    }

    fn object(&mut self) -> Value {
        self.expect("{");
        let mut members: Vec<(String, Value)> = Vec::new();
        self.skip_whitespace();
        if self.peek() == b'}' {
            self.at += 1;
            return Value::Object(members);
        }
        loop {
            self.skip_whitespace();
            let name = self.string();
            assert!(
                members.iter().all(|(existing, _)| *existing != name),
                "duplicate member {name:?}"
            );
            self.skip_whitespace();
            self.expect(":");
            let value = self.value();
            members.push((name, value));
            self.skip_whitespace();
            match self.peek() {
                b',' => self.at += 1,
                b'}' => {
                    self.at += 1;
                    return Value::Object(members);
                }
                other => panic!("expected ',' or '}}', found {other:#04x}"),
            }
        }
    }
}
