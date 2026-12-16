//! Policy: what the user and each project say about their own folders, in
//! `.cleandrive.toml` files.
//!
//! The user's file is `%USERPROFILE%\.cleandrive.toml`. Any folder may hold
//! one too. A policy can only make CleanDrive more careful or quieter: it
//! sets the idle and stale periods, keeps folders out of tier 1 and out of
//! plans, keeps folders out of the leftover scans, and sets size budgets.
//! Nothing in a policy can make a folder a removal candidate.
//!
//! The files are a small subset of TOML: comments, `key = value` with
//! integers, booleans, strings and arrays of strings, and one `[budgets]`
//! table. Anything else is an error that names the line.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

pub const FILE_NAME: &str = ".cleandrive.toml";
/// A policy file is never larger than this.
const MAX_FILE_BYTES: u64 = 1024 * 1024;

// ------------------------------------------------------------ the reader

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Integer(u64),
    Boolean(bool),
    Text(String),
    List(Vec<String>),
}

struct Entry {
    table: Option<String>,
    key: String,
    value: Value,
    line: usize,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    line: usize,
}

type Read<T> = Result<T, String>;

impl Reader<'_> {
    fn fail<T>(&self, reason: &str) -> Read<T> {
        Err(format!("line {}: {reason}", self.line))
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    /// Skips spaces and tabs, and a comment up to the end of the line.
    fn skip_blank(&mut self) {
        while let Some(byte) = self.peek() {
            match byte {
                b' ' | b'\t' => self.at += 1,
                b'#' => {
                    while self.peek().is_some_and(|byte| byte != b'\n') {
                        self.at += 1;
                    }
                }
                _ => break,
            }
        }
    }

    /// Skips blanks, comments and line breaks.
    fn skip_lines(&mut self) {
        loop {
            self.skip_blank();
            match self.peek() {
                Some(b'\n') => {
                    self.at += 1;
                    self.line += 1;
                }
                Some(b'\r') if self.bytes.get(self.at + 1) == Some(&b'\n') => self.at += 1,
                _ => break,
            }
        }
    }

    fn end_of_line(&mut self) -> Read<()> {
        self.skip_blank();
        match self.peek() {
            None | Some(b'\n') => Ok(()),
            Some(b'\r') if self.bytes.get(self.at + 1) == Some(&b'\n') => Ok(()),
            _ => self.fail("unexpected text after the value"),
        }
    }

    fn key(&mut self) -> Read<String> {
        match self.peek() {
            Some(b'"') => self.basic_string(),
            Some(b'\'') => self.literal_string(),
            _ => {
                let start = self.at;
                while self.peek().is_some_and(|byte| {
                    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
                }) {
                    self.at += 1;
                }
                if self.at == start {
                    return self.fail("expected a key");
                }
                if self.peek() == Some(b'.') {
                    return self.fail("dotted keys are not supported in a CleanDrive policy");
                }
                Ok(String::from_utf8_lossy(&self.bytes[start..self.at]).into_owned())
            }
        }
    }

    fn basic_string(&mut self) -> Read<String> {
        self.at += 1;
        if self.bytes[self.at..].starts_with(b"\"\"") {
            return self.fail("multi-line strings are not supported in a CleanDrive policy");
        }
        let mut out = String::new();
        let start = self.at;
        let mut run = start;
        loop {
            match self.peek() {
                None | Some(b'\n') => return self.fail("a string is not closed"),
                Some(b'"') => {
                    out.push_str(self.text(run, self.at)?);
                    self.at += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    out.push_str(self.text(run, self.at)?);
                    self.at += 1;
                    let escape = self.peek();
                    self.at += 1;
                    match escape {
                        Some(b'\\') => out.push('\\'),
                        Some(b'"') => out.push('"'),
                        Some(b'n') => out.push('\n'),
                        Some(b't') => out.push('\t'),
                        Some(b'u') => {
                            let digits = self.bytes.get(self.at..self.at + 4).unwrap_or_default();
                            let code = std::str::from_utf8(digits)
                                .ok()
                                .and_then(|digits| u32::from_str_radix(digits, 16).ok())
                                .and_then(char::from_u32);
                            match code {
                                Some(character) => out.push(character),
                                None => return self.fail("a \\u escape is not valid"),
                            }
                            self.at += 4;
                        }
                        _ => {
                            return self.fail(
                                "unknown escape in a string; write paths with / or in 'single quotes'",
                            );
                        }
                    }
                    run = self.at;
                }
                Some(byte) if byte < 0x20 && byte != b'\t' => {
                    return self.fail("a control character in a string");
                }
                Some(_) => self.at += 1,
            }
        }
    }

    fn literal_string(&mut self) -> Read<String> {
        self.at += 1;
        let start = self.at;
        loop {
            match self.peek() {
                None | Some(b'\n') => return self.fail("a string is not closed"),
                Some(b'\'') => {
                    let text = self.text(start, self.at)?.to_string();
                    self.at += 1;
                    return Ok(text);
                }
                Some(_) => self.at += 1,
            }
        }
    }

    fn text(&self, start: usize, end: usize) -> Read<&str> {
        std::str::from_utf8(&self.bytes[start..end])
            .or_else(|_| self.fail("the file is not UTF-8 text"))
    }

    fn value(&mut self) -> Read<Value> {
        match self.peek() {
            Some(b'"') => self.basic_string().map(Value::Text),
            Some(b'\'') => self.literal_string().map(Value::Text),
            Some(b'[') => self.list(),
            Some(b't') if self.bytes[self.at..].starts_with(b"true") => {
                self.at += 4;
                Ok(Value::Boolean(true))
            }
            Some(b'f') if self.bytes[self.at..].starts_with(b"false") => {
                self.at += 5;
                Ok(Value::Boolean(false))
            }
            Some(b'0'..=b'9') => {
                let start = self.at;
                while self
                    .peek()
                    .is_some_and(|byte| byte.is_ascii_digit() || byte == b'_')
                {
                    self.at += 1;
                }
                if self
                    .peek()
                    .is_some_and(|byte| matches!(byte, b'.' | b'e' | b'E' | b'-' | b':'))
                {
                    return self.fail("only whole numbers are supported in a CleanDrive policy");
                }
                let digits: String = String::from_utf8_lossy(&self.bytes[start..self.at])
                    .chars()
                    .filter(|character| *character != '_')
                    .collect();
                digits
                    .parse()
                    .map(Value::Integer)
                    .or_else(|_| self.fail("the number is too large"))
            }
            Some(b'{') => self.fail("inline tables are not supported in a CleanDrive policy"),
            _ => self.fail("expected a value: a number, true, false, a string or a list"),
        }
    }

    fn list(&mut self) -> Read<Value> {
        self.at += 1;
        let mut items = Vec::new();
        loop {
            self.skip_lines();
            match self.peek() {
                Some(b']') => {
                    self.at += 1;
                    return Ok(Value::List(items));
                }
                Some(b'"' | b'\'') => {
                    let item = match self.value()? {
                        Value::Text(text) => text,
                        _ => return self.fail("a list may only hold strings"),
                    };
                    items.push(item);
                    self.skip_lines();
                    match self.peek() {
                        Some(b',') => self.at += 1,
                        Some(b']') => {}
                        _ => return self.fail("expected , or ] in a list"),
                    }
                }
                None => return self.fail("a list is not closed"),
                _ => return self.fail("a list may only hold strings"),
            }
        }
    }
}

/// Reads the entries of a policy file.
fn read_entries(text: &str) -> Read<Vec<Entry>> {
    let mut reader = Reader {
        bytes: text.strip_prefix('\u{feff}').unwrap_or(text).as_bytes(),
        at: 0,
        line: 1,
    };
    let mut entries: Vec<Entry> = Vec::new();
    let mut table: Option<String> = None;
    let mut tables_seen: Vec<String> = Vec::new();
    loop {
        reader.skip_lines();
        let Some(byte) = reader.peek() else {
            return Ok(entries);
        };
        if byte == b'[' {
            reader.at += 1;
            if reader.peek() == Some(b'[') {
                return reader.fail("arrays of tables are not supported in a CleanDrive policy");
            }
            reader.skip_blank();
            let name = reader.key()?;
            reader.skip_blank();
            if reader.peek() != Some(b']') {
                return reader.fail("expected ] after the table name");
            }
            reader.at += 1;
            reader.end_of_line()?;
            if tables_seen.contains(&name) {
                return reader.fail("the same table is given twice");
            }
            tables_seen.push(name.clone());
            table = Some(name);
            continue;
        }
        let line = reader.line;
        let key = reader.key()?;
        reader.skip_blank();
        if reader.peek() != Some(b'=') {
            return reader.fail("expected = after the key");
        }
        reader.at += 1;
        reader.skip_blank();
        let value = reader.value()?;
        reader.end_of_line()?;
        if entries
            .iter()
            .any(|entry| entry.table == table && entry.key == key)
        {
            return Err(format!("line {line}: the key {key} is given twice"));
        }
        entries.push(Entry {
            table: table.clone(),
            key,
            value,
            line,
        });
    }
}

// ------------------------------------------------------------- patterns

/// A folder pattern: an absolute path, or a path relative to the folder of
/// its policy file, with `*` and `?` inside a name and `**` for any number
/// of folders. A pattern matches a folder and everything inside it.
#[derive(Clone, Debug)]
pub struct Pattern {
    /// As it was written.
    pub text: String,
    /// The policy file it came from.
    pub source: PathBuf,
    parts: Vec<String>,
}

impl Pattern {
    /// `base` is the folder relative patterns start from; `None` means
    /// anywhere, as for the user's own file.
    fn new(text: &str, base: Option<&Path>, source: &Path) -> Result<Self, String> {
        let mut written = text.trim().replace('/', "\\");
        if let Some(rest) = written.strip_prefix('~') {
            let home = std::env::var("USERPROFILE").map_err(|_| {
                format!("the pattern {text:?} starts with ~, and USERPROFILE is not set")
            })?;
            written = format!("{home}{rest}");
        }
        if written.is_empty() {
            return Err("a pattern is empty".to_string());
        }
        let bytes = written.as_bytes();
        let absolute = bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes[2] == b'\\';
        if !absolute && (written.starts_with('\\') || written.contains(':')) {
            return Err(format!(
                "the pattern {text:?} must be a full path such as D:/work, or relative to the policy's folder"
            ));
        }
        let full = match (absolute, base) {
            (true, _) => written,
            (false, Some(base)) => format!("{}\\{written}", base.to_string_lossy()),
            (false, None) => format!("**\\{written}"),
        };
        let parts: Vec<String> = full
            .to_lowercase()
            .split('\\')
            .filter(|part| !part.is_empty() && *part != ".")
            .map(str::to_string)
            .collect();
        if parts.iter().any(|part| part == "..") {
            return Err(format!("the pattern {text:?} may not use .."));
        }
        Ok(Pattern {
            text: text.to_string(),
            source: source.to_path_buf(),
            parts,
        })
    }

    /// Whether `path`, or a folder above it, matches.
    pub fn matches(&self, path: &Path) -> bool {
        let text = path.to_string_lossy().to_lowercase();
        let parts: Vec<&str> = text.split('\\').filter(|part| !part.is_empty()).collect();
        matches_prefix(&self.parts, &parts)
    }
}

fn matches_prefix(pattern: &[String], path: &[&str]) -> bool {
    match pattern.split_first() {
        None => true,
        Some((first, rest)) if first == "**" => {
            matches_prefix(rest, path) || (!path.is_empty() && matches_prefix(pattern, &path[1..]))
        }
        Some((first, rest)) => {
            !path.is_empty()
                && name_matches(first.as_bytes(), path[0].as_bytes())
                && matches_prefix(rest, &path[1..])
        }
    }
}

/// `*` matches any run of characters within a name, `?` any one.
fn name_matches(pattern: &[u8], name: &[u8]) -> bool {
    match pattern.split_first() {
        None => name.is_empty(),
        Some((b'*', rest)) => (0..=name.len()).any(|skip| name_matches(rest, &name[skip..])),
        Some((b'?', rest)) => !name.is_empty() && name_matches(rest, &name[1..]),
        Some((byte, rest)) => name.first() == Some(byte) && name_matches(rest, &name[1..]),
    }
}

pub fn matches_any(patterns: &[Pattern], path: &Path) -> bool {
    patterns.iter().any(|pattern| pattern.matches(path))
}

// --------------------------------------------------------------- budgets

pub struct Budget {
    pub folder: PathBuf,
    pub bytes: u64,
    pub text: String,
    pub source: PathBuf,
}

/// `50 GB`, `500MB`, `1.5 TB` (1024-based, as Explorer counts) or a whole
/// number of bytes.
fn size(value: &Value) -> Option<u64> {
    let text = match value {
        Value::Integer(bytes) => return Some(*bytes),
        Value::Text(text) => text.trim().to_ascii_uppercase(),
        _ => return None,
    };
    let split = text
        .find(|character: char| !(character.is_ascii_digit() || character == '.'))
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let number: f64 = number.parse().ok().filter(|number: &f64| *number >= 0.0)?;
    let scale: f64 = match unit.trim() {
        "" | "B" => 1.0,
        "KB" => 1024.0,
        "MB" => 1024.0 * 1024.0,
        "GB" => 1024.0 * 1024.0 * 1024.0,
        "TB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    let bytes = (number * scale).round();
    (bytes < 1.8e19).then_some(bytes as u64)
}

// ---------------------------------------------------------------- files

/// What one policy file says.
#[derive(Default)]
struct FileRules {
    inactive_days: Option<u64>,
    stale_days: Option<u64>,
    keep: Vec<Pattern>,
    ignore: Vec<Pattern>,
    budgets: Vec<Budget>,
    warnings: Vec<String>,
}

/// Reads one policy file. `base` is the folder its relative patterns and
/// budgets start from; `None` for the user's own file.
fn read_file(path: &Path, base: Option<&Path>) -> Result<FileRules, String> {
    let shown = path.to_string_lossy();
    let metadata = fs::symlink_metadata(path).map_err(|_| format!("{shown} could not be read"))?;
    if !metadata.is_file() {
        return Err(format!("{shown} is not a file"));
    }
    if metadata.len() > MAX_FILE_BYTES {
        return Err(format!("{shown} is larger than 1 MB"));
    }
    let bytes = fs::read(path).map_err(|_| format!("{shown} could not be read"))?;
    let text = String::from_utf8(bytes).map_err(|_| format!("{shown} is not UTF-8 text"))?;
    let entries = read_entries(&text).map_err(|reason| format!("{shown}, {reason}"))?;

    let mut rules = FileRules::default();
    let days = |entry: &Entry| match entry.value {
        Value::Integer(days) if (1..=36_500).contains(&days) => Ok(days),
        _ => Err(format!(
            "{shown}, line {}: {} needs a whole number of days from 1 to 36500",
            entry.line, entry.key
        )),
    };
    let patterns = |entry: &Entry| -> Result<Vec<Pattern>, String> {
        let Value::List(items) = &entry.value else {
            return Err(format!(
                "{shown}, line {}: {} needs a list of folder patterns, such as [\"D:/work/keep-me\"]",
                entry.line, entry.key
            ));
        };
        items
            .iter()
            .map(|item| {
                Pattern::new(item, base, path)
                    .map_err(|reason| format!("{shown}, line {}: {reason}", entry.line))
            })
            .collect()
    };
    for entry in &entries {
        match (entry.table.as_deref(), entry.key.as_str()) {
            (None, "inactive_days") => rules.inactive_days = Some(days(entry)?),
            (None, "stale_days") => rules.stale_days = Some(days(entry)?),
            (None, "keep") => rules.keep = patterns(entry)?,
            (None, "ignore") => rules.ignore = patterns(entry)?,
            (Some("budgets"), folder) => {
                let bytes = size(&entry.value).ok_or_else(|| {
                    format!(
                        "{shown}, line {}: a budget needs a size such as \"50 GB\"",
                        entry.line
                    )
                })?;
                let written = folder.replace('/', "\\");
                let written = match written.strip_prefix('~') {
                    Some(rest) => {
                        format!("{}{rest}", std::env::var("USERPROFILE").unwrap_or_default())
                    }
                    None => written,
                };
                let folder_path = PathBuf::from(&written);
                let folder_path = if folder_path.is_absolute() {
                    folder_path
                } else {
                    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
                    match base.map(Path::to_path_buf).or(home) {
                        Some(start) => start.join(folder_path),
                        None => folder_path,
                    }
                };
                let text = match &entry.value {
                    Value::Text(text) => text.trim().to_string(),
                    _ => format!("{bytes} bytes"),
                };
                rules.budgets.push(Budget {
                    folder: folder_path,
                    bytes,
                    text,
                    source: path.to_path_buf(),
                });
            }
            (Some(table), _) => {
                rules.warnings.push(format!(
                    "{shown}, line {}: the table [{table}] is not known and was ignored",
                    entry.line
                ));
            }
            (None, key) => rules.warnings.push(format!(
                "{shown}, line {}: the key {key} is not known and was ignored",
                entry.line
            )),
        }
    }
    Ok(rules)
}

/// The user's policy file: `CLEANDRIVE_USER_POLICY` when it is set (empty
/// for none), otherwise `%USERPROFILE%\.cleandrive.toml`.
fn user_file() -> Option<PathBuf> {
    match std::env::var_os("CLEANDRIVE_USER_POLICY") {
        Some(path) if path.is_empty() => None,
        Some(path) => Some(PathBuf::from(path)),
        None => std::env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join(FILE_NAME)),
    }
}

/// The nearest policy file in `folder` or a folder above it.
fn nearest_file(folder: &Path) -> Option<PathBuf> {
    folder
        .ancestors()
        .map(|folder| folder.join(FILE_NAME))
        .find(|file| fs::symlink_metadata(file).is_ok_and(|metadata| metadata.is_file()))
}

// ------------------------------------------------------------- settings

/// The policy in force for one command.
#[derive(Default)]
pub struct Settings {
    /// The files read, the user's first.
    pub files: Vec<PathBuf>,
    pub inactive_days: Option<u64>,
    pub stale_days: Option<u64>,
    /// From the user's file and the files at or above the root.
    pub keep: Vec<Pattern>,
    pub ignore: Vec<Pattern>,
    pub budgets: Vec<Budget>,
    pub warnings: Vec<String>,
    /// The user's own keep patterns, which apply everywhere.
    user_keep: Vec<Pattern>,
}

/// Reads the user's policy file, and the nearest one at or above `root`.
/// The folder's file wins for the periods; lists add up.
pub fn settings(root: Option<&Path>) -> Result<Settings, String> {
    let mut settings = Settings::default();
    if let Some(file) = user_file().filter(|file| file.exists()) {
        let rules = read_file(&file, None)?;
        settings.user_keep = rules.keep.clone();
        settings.files.push(file);
        settings.absorb(rules);
    }
    if let Some(file) = root.and_then(nearest_file)
        && !settings.files.contains(&file)
    {
        let base = file.parent().map(Path::to_path_buf);
        let rules = read_file(&file, base.as_deref())?;
        settings.files.push(file);
        settings.absorb(rules);
    }
    Ok(settings)
}

impl Settings {
    fn absorb(&mut self, rules: FileRules) {
        self.inactive_days = rules.inactive_days.or(self.inactive_days);
        self.stale_days = rules.stale_days.or(self.stale_days);
        self.keep.extend(rules.keep);
        self.ignore.extend(rules.ignore);
        self.budgets.extend(rules.budgets);
        self.warnings.extend(rules.warnings);
    }

    /// The keeper for the leftovers found below the root.
    pub fn keeper(&self) -> Keeper {
        Keeper {
            user: self.user_keep.clone(),
            folders: Mutex::new(HashMap::new()),
            used: Mutex::new(Vec::new()),
        }
    }
}

// --------------------------------------------------------------- keeper

/// What a folder's own policy file says about keeping.
#[derive(Clone)]
enum FolderKeep {
    None,
    Keep(Arc<Vec<Pattern>>),
    /// The file could not be read; everything below it is kept.
    Broken,
}

/// Why a leftover is kept out of tier 1 by policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    /// A keep pattern matches it.
    ByPolicy,
    /// A policy file above it could not be read, so it is kept to be safe.
    PolicyUnreadable,
}

impl Kept {
    pub fn code(self) -> &'static str {
        match self {
            Kept::ByPolicy => "kept-by-policy",
            Kept::PolicyUnreadable => "policy-unreadable",
        }
    }
}

/// Decides, for each leftover, whether a policy keeps it. Each folder's
/// policy file is read at most once.
pub struct Keeper {
    user: Vec<Pattern>,
    folders: Mutex<HashMap<PathBuf, FolderKeep>>,
    /// The folder policy files that were read, readable or not.
    used: Mutex<Vec<PathBuf>>,
}

impl Keeper {
    /// Whether the user's file, or a policy file in a folder above `path`,
    /// keeps it.
    pub fn keeps(&self, path: &Path) -> Option<Kept> {
        if matches_any(&self.user, path) {
            return Some(Kept::ByPolicy);
        }
        for folder in path.ancestors().skip(1) {
            match self.folder(folder) {
                FolderKeep::None => {}
                FolderKeep::Broken => return Some(Kept::PolicyUnreadable),
                FolderKeep::Keep(patterns) => {
                    if matches_any(&patterns, path) {
                        return Some(Kept::ByPolicy);
                    }
                }
            }
        }
        None
    }

    fn folder(&self, folder: &Path) -> FolderKeep {
        let mut folders = self.folders.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = folders.get(folder) {
            return known.clone();
        }
        let file = folder.join(FILE_NAME);
        let found = if fs::symlink_metadata(&file).is_ok_and(|metadata| metadata.is_file())
            && user_file().as_deref() != Some(file.as_path())
        {
            self.used
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(file.clone());
            match read_file(&file, Some(folder)) {
                Ok(rules) => FolderKeep::Keep(Arc::new(rules.keep)),
                Err(_) => FolderKeep::Broken,
            }
        } else {
            FolderKeep::None
        };
        folders.insert(folder.to_path_buf(), found.clone());
        found
    }

    /// The folder policy files that were read, sorted.
    pub fn files_read(&self) -> Vec<PathBuf> {
        let mut files = self
            .used
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        files.sort();
        files.dedup();
        files
    }
}

/// Adds a `policy` member to a finished report, before its last brace, when
/// any policy file was read. A report without a policy stays as it was.
pub fn annotate(document: String, settings: &Settings, keeper: Option<&Keeper>) -> String {
    let mut files = settings.files.clone();
    if let Some(keeper) = keeper {
        for file in keeper.files_read() {
            if !files.contains(&file) {
                files.push(file);
            }
        }
    }
    if files.is_empty() {
        return document;
    }
    let Some(end) = document.rfind('}') else {
        return document;
    };
    let mut member = String::from(",\n\"policy\":{\"files\":[");
    for (index, file) in files.iter().enumerate() {
        if index > 0 {
            member.push(',');
        }
        crate::json::push_string(&mut member, &file.to_string_lossy());
    }
    member.push_str("],\"keep\":");
    member.push_str(&settings.keep.len().to_string());
    member.push_str(",\"ignore\":");
    member.push_str(&settings.ignore.len().to_string());
    member.push_str(",\"warnings\":[");
    for (index, warning) in settings.warnings.iter().enumerate() {
        if index > 0 {
            member.push(',');
        }
        crate::json::push_string(&mut member, warning);
    }
    member.push_str("]}");
    let mut out = String::with_capacity(document.len() + member.len());
    out.push_str(&document[..end]);
    out.push_str(&member);
    out.push_str(&document[end..]);
    out
}

// --------------------------------------------------------------- report

/// What a budget check measured.
pub struct Measured {
    pub bytes: u64,
    pub complete: bool,
}

/// The outcome of checking one budget: measured, or refused with a reason.
pub type BudgetCheck = Option<Result<Measured, String>>;

/// The answer of `cleandrive policy`.
pub fn report(
    folder: &Path,
    settings: &Settings,
    checks: &[BudgetCheck],
    defaults: (u64, u64),
) -> String {
    use crate::json::push_string;
    use crate::report::size_text;
    use std::fmt::Write as _;

    let over = checks
        .iter()
        .zip(&settings.budgets)
        .filter(
            |(check, budget)| matches!(check, Some(Ok(measured)) if measured.bytes > budget.bytes),
        )
        .count();
    let complete = checks.iter().all(|check| match check {
        None => true,
        Some(Ok(measured)) => measured.complete,
        Some(Err(_)) => false,
    });
    let mut out = String::with_capacity(4096);
    out.push_str("{\"schema\":1,\"command\":\"policy\",\"status\":");
    push_string(&mut out, if complete { "complete" } else { "partial" });
    out.push_str(",\"valid\":true,\"error\":null,\n\"folder\":");
    push_string(&mut out, &folder.to_string_lossy());
    out.push_str(",\"files\":[");
    for (index, file) in settings.files.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        push_string(&mut out, &file.to_string_lossy());
    }
    out.push(']');
    for (name, value, default) in [
        ("inactive_days", settings.inactive_days, defaults.0),
        ("stale_days", settings.stale_days, defaults.1),
    ] {
        let _ = write!(
            out,
            ",\n\"{name}\":{{\"value\":{},\"from\":\"{}\"}}",
            value.unwrap_or(default),
            if value.is_some() { "policy" } else { "default" }
        );
    }
    for (name, patterns) in [("keep", &settings.keep), ("ignore", &settings.ignore)] {
        let _ = write!(out, ",\n\"{name}\":[");
        for (index, pattern) in patterns.iter().enumerate() {
            out.push_str(if index == 0 { "\n" } else { ",\n" });
            out.push_str("{\"pattern\":");
            push_string(&mut out, &pattern.text);
            out.push_str(",\"source\":");
            push_string(&mut out, &pattern.source.to_string_lossy());
            out.push('}');
        }
        out.push_str(if patterns.is_empty() { "]" } else { "\n]" });
    }
    out.push_str(",\n\"budgets\":[");
    for (index, budget) in settings.budgets.iter().enumerate() {
        out.push_str(if index == 0 { "\n" } else { ",\n" });
        out.push_str("{\"folder\":");
        push_string(&mut out, &budget.folder.to_string_lossy());
        let _ = write!(out, ",\"budget_bytes\":{},\"budget_text\":", budget.bytes);
        push_string(&mut out, &size_text(budget.bytes));
        out.push_str(",\"written\":");
        push_string(&mut out, &budget.text);
        out.push_str(",\"source\":");
        push_string(&mut out, &budget.source.to_string_lossy());
        match checks.get(index).and_then(Option::as_ref) {
            None => out.push_str(",\"checked\":false"),
            Some(Err(reason)) => {
                out.push_str(",\"checked\":true,\"status\":\"refused\",\"reason\":");
                push_string(&mut out, reason);
            }
            Some(Ok(measured)) => {
                let over_by = measured.bytes.saturating_sub(budget.bytes);
                let _ = write!(
                    out,
                    ",\"checked\":true,\"status\":\"{}\",\"bytes\":{},\"bytes_text\":",
                    if measured.complete {
                        "complete"
                    } else {
                        "partial"
                    },
                    measured.bytes
                );
                push_string(&mut out, &size_text(measured.bytes));
                let _ = write!(
                    out,
                    ",\"over\":{},\"over_by_bytes\":{over_by},\"over_by_text\":",
                    measured.bytes > budget.bytes
                );
                push_string(&mut out, &size_text(over_by));
                let percent = u128::from(measured.bytes) * 100 / u128::from(budget.bytes.max(1));
                let _ = write!(out, ",\"used_percent\":{percent}");
            }
        }
        out.push('}');
    }
    out.push_str(if settings.budgets.is_empty() {
        "]"
    } else {
        "\n]"
    });
    let _ = write!(out, ",\"over_budget\":{over}");
    out.push_str(",\n\"warnings\":[");
    for (index, warning) in settings.warnings.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        push_string(&mut out, warning);
    }
    out.push_str("],\n\"note\":");
    push_string(
        &mut out,
        "The user's file and the nearest .cleandrive.toml at or above the folder are shown. A \
         .cleandrive.toml inside a project also keeps folders below it, and is read when a scan \
         reaches it. A policy only makes CleanDrive more careful: it never makes a folder a \
         removal candidate. Exit status 4 means a folder is over its budget. Nothing was changed.",
    );
    out.push_str("}\n");
    out
}

/// The answer of `cleandrive policy` when a policy file cannot be used.
pub fn invalid_report(folder: &Path, reason: &str) -> String {
    use crate::json::push_string;
    let mut out = String::from(
        "{\"schema\":1,\"command\":\"policy\",\"status\":\"complete\",\"valid\":false,\"error\":",
    );
    push_string(&mut out, reason);
    out.push_str(",\n\"folder\":");
    push_string(&mut out, &folder.to_string_lossy());
    out.push_str(",\n\"note\":");
    push_string(
        &mut out,
        "Scans of this folder refuse to run until the file is fixed, so that a keep or ignore \
         list is never silently skipped. Nothing was changed.",
    );
    out.push_str("}\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Vec<(Option<String>, String, Value)>, String> {
        read_entries(text).map(|entries| {
            entries
                .into_iter()
                .map(|entry| (entry.table, entry.key, entry.value))
                .collect()
        })
    }

    #[test]
    fn reads_the_supported_subset_of_toml() {
        let entries = read(
            "# policy\ninactive_days = 45 # comment\nkeep = [\n  \"D:/a\", # first\n  'C:\\b',\n]\n\n[budgets]\n\"D:/work\" = \"50 GB\"\nflag = true\n",
        )
        .unwrap();
        assert_eq!(
            entries,
            [
                (None, "inactive_days".to_string(), Value::Integer(45)),
                (
                    None,
                    "keep".to_string(),
                    Value::List(vec!["D:/a".to_string(), "C:\\b".to_string()])
                ),
                (
                    Some("budgets".to_string()),
                    "D:/work".to_string(),
                    Value::Text("50 GB".to_string())
                ),
                (
                    Some("budgets".to_string()),
                    "flag".to_string(),
                    Value::Boolean(true)
                ),
            ]
        );
    }

    #[test]
    fn refuses_what_it_does_not_support_with_the_line() {
        for (text, line) in [
            ("a = 1\nb = 1.5\n", 2),
            ("a = {x = 1}\n", 1),
            ("a.b = 1\n", 1),
            ("a = \"open\n", 1),
            ("a = 1\na = 2\n", 2),
            ("\n\na = [1, 2]\n", 3),
            ("a = 'x' junk\n", 1),
            ("[[t]]\n", 1),
            ("a = \"C:\\work\"\n", 1),
        ] {
            let error = read(text).unwrap_err();
            assert!(
                error.starts_with(&format!("line {line}:")),
                "{text:?}: {error}"
            );
        }
    }

    #[test]
    fn patterns_match_folders_and_everything_inside() {
        let source = Path::new("policy");
        let base = Path::new(r"D:\work");
        let absolute = Pattern::new("D:/work/site", Some(base), source).unwrap();
        assert!(absolute.matches(Path::new(r"D:\work\site")));
        assert!(absolute.matches(Path::new(r"d:\WORK\Site\node_modules")));
        assert!(!absolute.matches(Path::new(r"D:\work\site2")));
        assert!(!absolute.matches(Path::new(r"D:\work")));

        let relative = Pattern::new("*/models", Some(base), source).unwrap();
        assert!(relative.matches(Path::new(r"D:\work\ml\models")));
        assert!(!relative.matches(Path::new(r"D:\work\ml\deep\models")));

        let deep = Pattern::new("**/.opencode/node_modules", Some(base), source).unwrap();
        assert!(deep.matches(Path::new(r"D:\work\a\b\.opencode\node_modules")));
        assert!(!deep.matches(Path::new(r"D:\other\.opencode\node_modules")));

        let anywhere = Pattern::new("vendor", None, source).unwrap();
        assert!(anywhere.matches(Path::new(r"C:\x\vendor")));
        assert!(anywhere.matches(Path::new(r"E:\vendor\lib")));

        let wildcard = Pattern::new("D:/work/proj-??", None, source).unwrap();
        assert!(wildcard.matches(Path::new(r"D:\work\proj-ab\target")));
        assert!(!wildcard.matches(Path::new(r"D:\work\proj-abc")));

        assert!(Pattern::new("../up", Some(base), source).is_err());
        assert!(Pattern::new("\\\\server\\share", Some(base), source).is_err());
        assert!(Pattern::new("", Some(base), source).is_err());
    }

    #[test]
    fn sizes_read_as_explorer_counts() {
        assert_eq!(
            size(&Value::Text("50 GB".into())),
            Some(50 * 1024 * 1024 * 1024)
        );
        assert_eq!(size(&Value::Text("1.5tb".into())), Some(1_649_267_441_664));
        assert_eq!(size(&Value::Text("500MB".into())), Some(500 * 1024 * 1024));
        assert_eq!(size(&Value::Integer(42)), Some(42));
        assert_eq!(size(&Value::Text("lots".into())), None);
        assert_eq!(size(&Value::Text("5 PB".into())), None);
    }
}
