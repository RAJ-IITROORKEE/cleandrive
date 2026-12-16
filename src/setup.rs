//! Setup: connects CleanDrive to coding agents. For Claude Code, Codex and
//! OpenCode it adds the MCP server, installs the Agent Skill, and adds the
//! free-space guard as hooks where the agent has hooks.
//!
//! Every change is worked out first and shown; files are written only with
//! `--confirm`. A file that is changed is first copied next to itself as a
//! backup, and is replaced in one step only if nobody changed it meanwhile.
//! A file that is not plain JSON is never rewritten: the report gives the
//! lines to add by hand instead.

use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::json::{self, Value};

/// The skill, as it ships in the repository, built into the executable.
const SKILL_FILES: [(&str, &str); 4] = [
    ("SKILL.md", include_str!("../skills/cleandrive/SKILL.md")),
    (
        "references/dev-targets.md",
        include_str!("../skills/cleandrive/references/dev-targets.md"),
    ),
    (
        "references/output-format.md",
        include_str!("../skills/cleandrive/references/output-format.md"),
    ),
    (
        "references/report.md",
        include_str!("../skills/cleandrive/references/report.md"),
    ),
];

const SERVER_NAME: &str = "cleandrive";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Agent {
    Claude,
    Codex,
    OpenCode,
}

impl Agent {
    pub fn name(self) -> &'static str {
        match self {
            Agent::Claude => "claude",
            Agent::Codex => "codex",
            Agent::OpenCode => "opencode",
        }
    }

    fn restart(self) -> &'static str {
        match self {
            Agent::Claude => "Start a new Claude Code session to load the changes.",
            Agent::Codex => "Start a new Codex session to load the changes.",
            Agent::OpenCode => {
                "Restart OpenCode to load the changes; opencode mcp list shows the server."
            }
        }
    }
}

pub struct Options {
    pub agents: Vec<Agent>,
    /// Set up one project instead of the user's own settings.
    pub project: Option<PathBuf>,
    pub allow: Vec<String>,
    pub allow_removal: bool,
    pub mcp: bool,
    pub skill: bool,
    pub hooks: bool,
    pub min_free_gb: u64,
    pub remove: bool,
    pub confirm: bool,
    pub executable: PathBuf,
    pub home: PathBuf,
    pub codex_home: PathBuf,
    pub config_home: PathBuf,
    pub as_of_unix: u64,
}

/// What one change writes, once confirmed.
enum Writing {
    /// The new contents of a file, and what it held when it was read.
    File {
        contents: String,
        original: Option<Vec<u8>>,
    },
    /// The skill's files, written into this folder.
    Skill,
    /// Move this folder into the Recycle Bin.
    Recycle,
}

struct Change {
    agent: Agent,
    part: &'static str,
    path: PathBuf,
    /// `create`, `update`, `remove`, `unchanged`, `absent`, `refused` or
    /// `not_available`.
    action: &'static str,
    detail: String,
    writing: Option<Writing>,
    /// After `--confirm`: the backup made, or what went wrong.
    backup: Option<PathBuf>,
    error: Option<String>,
}

impl Change {
    fn new(
        agent: Agent,
        part: &'static str,
        path: PathBuf,
        action: &'static str,
        detail: String,
    ) -> Self {
        Change {
            agent,
            part,
            path,
            action,
            detail,
            writing: None,
            backup: None,
            error: None,
        }
    }
}

fn text(value: &str) -> Value {
    Value::Text(value.to_string())
}

fn mcp_arguments(options: &Options) -> Vec<String> {
    let mut arguments = vec!["mcp".to_string()];
    for folder in &options.allow {
        arguments.push("--allow".to_string());
        arguments.push(folder.clone());
    }
    if options.allow_removal {
        arguments.push("--allow-removal".to_string());
    }
    arguments
}

fn exe(options: &Options) -> String {
    options.executable.to_string_lossy().into_owned()
}

// ------------------------------------------------------------ JSON files

/// Works out a change to a JSON file. `edit` changes the document and says
/// whether it changed anything.
fn json_change(
    agent: Agent,
    part: &'static str,
    path: PathBuf,
    removing: bool,
    edit: impl Fn(&mut Value) -> bool,
) -> Change {
    let original = fs::read(&path).ok();
    let mut document = match &original {
        None if removing => {
            return Change::new(agent, part, path, "absent", "nothing to remove".to_string());
        }
        None => Value::Object(Vec::new()),
        Some(bytes) => {
            let parsed = std::str::from_utf8(bytes)
                .ok()
                .map(|text| text.strip_prefix('\u{feff}').unwrap_or(text))
                .and_then(|text| json::parse(text).ok())
                .filter(|value| matches!(value, Value::Object(_)));
            match parsed {
                Some(document) => document,
                None => {
                    let mut wanted = Value::Object(Vec::new());
                    edit(&mut wanted);
                    let mut snippet = String::new();
                    wanted.write_pretty(&mut snippet, 0);
                    return Change::new(
                        agent,
                        part,
                        path,
                        "refused",
                        format!(
                            "the file is not plain JSON (it may have comments), so it is left \
                             alone; add this by hand: {snippet}"
                        ),
                    );
                }
            }
        }
    };
    if !edit(&mut document) {
        let action = if removing { "absent" } else { "unchanged" };
        return Change::new(agent, part, path, action, "already as wanted".to_string());
    }
    let mut contents = String::new();
    document.write_pretty(&mut contents, 0);
    contents.push('\n');
    let action = match (&original, removing) {
        (_, true) => "remove",
        (None, false) => "create",
        (Some(_), false) => "update",
    };
    let mut change = Change::new(agent, part, path, action, String::new());
    change.writing = Some(Writing::File { contents, original });
    change
}

/// The object member `key`, made an object when it is missing.
fn object_member<'a>(value: &'a mut Value, key: &str) -> &'a mut Value {
    if !matches!(value.get(key), Some(Value::Object(_))) {
        value.set(key, Value::Object(Vec::new()));
    }
    value.get_mut(key).expect("just set")
}

/// Sets `members[name] = entry` in the object at `key`, or removes it.
fn put_server(container: &mut Value, entry: Option<&Value>) -> bool {
    match entry {
        Some(entry) => {
            if container.get(SERVER_NAME) == Some(entry) {
                return false;
            }
            container.set(SERVER_NAME, entry.clone());
            true
        }
        None => container.remove(SERVER_NAME),
    }
}

fn claude_mcp(options: &Options) -> Change {
    let path = match &options.project {
        Some(project) => project.join(".mcp.json"),
        None => options.home.join(".claude.json"),
    };
    let entry = Value::Object(vec![
        ("type".to_string(), text("stdio")),
        ("command".to_string(), text(&exe(options))),
        (
            "args".to_string(),
            Value::List(mcp_arguments(options).iter().map(|a| text(a)).collect()),
        ),
        ("env".to_string(), Value::Object(Vec::new())),
    ]);
    let removing = options.remove;
    json_change(Agent::Claude, "mcp", path, removing, |document| {
        if removing {
            document
                .get_mut("mcpServers")
                .is_some_and(|servers| put_server(servers, None))
        } else {
            put_server(object_member(document, "mcpServers"), Some(&entry))
        }
    })
}

fn opencode_mcp(options: &Options) -> Change {
    let (path, jsonc) = match &options.project {
        Some(project) => (
            project.join("opencode.json"),
            project.join("opencode.jsonc"),
        ),
        None => (
            options.config_home.join("opencode").join("opencode.json"),
            options.config_home.join("opencode").join("opencode.jsonc"),
        ),
    };
    if !path.exists() && jsonc.exists() {
        return Change::new(
            Agent::OpenCode,
            "mcp",
            jsonc,
            "refused",
            "OpenCode's settings are in a .jsonc file, which CleanDrive does not rewrite; add \
             a local server named cleandrive by hand, see docs/setup.md"
                .to_string(),
        );
    }
    let mut command = vec![text(&exe(options))];
    command.extend(mcp_arguments(options).iter().map(|a| text(a)));
    let removing = options.remove;
    json_change(Agent::OpenCode, "mcp", path, removing, |document| {
        if removing {
            let Some(mcp) = document.get_mut("mcp") else {
                return false;
            };
            let direct = put_server(mcp, None);
            let nested = mcp
                .get_mut("servers")
                .is_some_and(|servers| put_server(servers, None));
            return direct || nested;
        }
        let mcp = object_member(document, "mcp");
        // Follow the layout the file already uses: older files name the
        // servers directly under `mcp`, newer ones under `mcp.servers`.
        let older_layout = mcp.get("servers").is_none()
            && mcp.members().is_some_and(|members| {
                members.iter().any(|(_, value)| value.get("type").is_some())
            });
        if older_layout {
            let entry = Value::Object(vec![
                ("type".to_string(), text("local")),
                ("command".to_string(), Value::List(command.clone())),
                ("enabled".to_string(), Value::Bool(true)),
            ]);
            put_server(mcp, Some(&entry))
        } else {
            let entry = Value::Object(vec![
                ("type".to_string(), text("local")),
                ("command".to_string(), Value::List(command.clone())),
            ]);
            put_server(object_member(mcp, "servers"), Some(&entry))
        }
    })
}

/// Whether a hook group is one that `setup` added: it runs the guard.
fn is_our_hook(group: &Value) -> bool {
    group
        .get("hooks")
        .and_then(Value::as_list)
        .unwrap_or_default()
        .iter()
        .any(|hook| {
            hook.get("command")
                .and_then(Value::as_str)
                .is_some_and(|command| {
                    command.contains("cleandrive") && command.contains(" guard --hook ")
                })
        })
}

fn hooks_change(agent: Agent, path: PathBuf, options: &Options) -> Change {
    let warn = format!("\"{}\" guard --hook warn", exe(options));
    let block = format!(
        "\"{}\" guard --hook block --min-free-gb {}",
        exe(options),
        options.min_free_gb
    );
    let command = |line: &str| {
        Value::Object(vec![
            ("type".to_string(), text("command")),
            ("command".to_string(), text(line)),
        ])
    };
    let mut start = Vec::new();
    if agent == Agent::Codex {
        start.push(("matcher".to_string(), text("startup")));
    }
    start.push(("hooks".to_string(), Value::List(vec![command(&warn)])));
    let groups = [
        ("SessionStart", Value::Object(start)),
        (
            "PreToolUse",
            Value::Object(vec![
                ("matcher".to_string(), text("Bash")),
                ("hooks".to_string(), Value::List(vec![command(&block)])),
            ]),
        ),
    ];
    let removing = options.remove;
    json_change(agent, "hooks", path, removing, |document| {
        if removing && document.get("hooks").is_none() {
            return false;
        }
        let hooks = object_member(document, "hooks");
        let mut changed = false;
        for (event, group) in &groups {
            let mut list: Vec<Value> = hooks
                .get(event)
                .and_then(Value::as_list)
                .map(<[Value]>::to_vec)
                .unwrap_or_default();
            let before = list.clone();
            list.retain(|existing| !is_our_hook(existing));
            if !removing {
                list.push(group.clone());
            }
            if list != before {
                changed = true;
                if list.is_empty() {
                    hooks.remove(event);
                } else {
                    hooks.set(event, Value::List(list));
                }
            }
        }
        if removing && hooks.members().is_some_and(<[(String, Value)]>::is_empty) {
            document.remove("hooks");
        }
        changed
    })
}

// ---------------------------------------------------------------- Codex

/// A TOML string: a literal string when it holds no quote.
fn toml_string(value: &str) -> String {
    if !value.contains('\'') && !value.contains('\n') {
        return format!("'{value}'");
    }
    let mut out = String::from("\"");
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn codex_mcp(options: &Options) -> Change {
    let folder = match &options.project {
        Some(project) => project.join(".codex"),
        None => options.codex_home.clone(),
    };
    let path = folder.join("config.toml");
    let original = fs::read(&path).ok();
    let current = match &original {
        Some(bytes) => match String::from_utf8(bytes.clone()) {
            Ok(text) => text,
            Err(_) => {
                return Change::new(
                    Agent::Codex,
                    "mcp",
                    path,
                    "refused",
                    "the file is not UTF-8 text".to_string(),
                );
            }
        },
        None => String::new(),
    };
    let header = format!("[mcp_servers.{SERVER_NAME}]");
    let arguments: Vec<String> = mcp_arguments(options)
        .iter()
        .map(|a| toml_string(a))
        .collect();
    let block = format!(
        "{header}\ncommand = {}\nargs = [{}]\n",
        toml_string(&exe(options)),
        arguments.join(", ")
    );
    // The existing table: from its header to the next header.
    let lines: Vec<&str> = current.split_inclusive('\n').collect();
    let start = lines.iter().position(|line| line.trim() == header);
    let new_text = match start {
        Some(start) => {
            let end = lines[start + 1..]
                .iter()
                .position(|line| line.trim_start().starts_with('['))
                .map_or(lines.len(), |offset| start + 1 + offset);
            let existing: String = lines[start..end].concat();
            if !options.remove && existing.trim_end() == block.trim_end() {
                return Change::new(
                    Agent::Codex,
                    "mcp",
                    path,
                    "unchanged",
                    "already as wanted".to_string(),
                );
            }
            let mut text: String = lines[..start].concat();
            if !options.remove {
                text.push_str(&block);
                if end < lines.len() {
                    text.push('\n');
                }
            }
            text.push_str(&lines[end..].concat());
            // Taking out the last table leaves no run of blank lines behind.
            let kept = text.trim_end_matches(['\n', '\r']).len();
            text.truncate(kept);
            if !text.is_empty() {
                text.push('\n');
            }
            text
        }
        None if options.remove => {
            return Change::new(
                Agent::Codex,
                "mcp",
                path,
                "absent",
                "nothing to remove".to_string(),
            );
        }
        None => {
            let mut text = current.clone();
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&block);
            text
        }
    };
    let action = match (&original, options.remove) {
        (_, true) => "remove",
        (None, false) => "create",
        (Some(_), false) => "update",
    };
    let mut change = Change::new(Agent::Codex, "mcp", path, action, String::new());
    change.writing = Some(Writing::File {
        contents: new_text,
        original,
    });
    change
}

// ---------------------------------------------------------------- skill

fn skill_change(agent: Agent, root: PathBuf, options: &Options) -> Change {
    let folder = root.join("cleandrive");
    let skill_file = folder.join("SKILL.md");
    let existing = fs::read_to_string(&skill_file).ok();
    let ours = existing
        .as_deref()
        .is_some_and(|text| text.starts_with("---") && text.contains("\nname: cleandrive"));
    match (existing.is_some(), ours, options.remove) {
        (false, _, true) => Change::new(
            agent,
            "skill",
            folder,
            "absent",
            "nothing to remove".to_string(),
        ),
        (true, false, _) => Change::new(
            agent,
            "skill",
            folder,
            "refused",
            "a different skill is installed under this name; it is left alone".to_string(),
        ),
        (true, true, true) => {
            let mut change = Change::new(
                agent,
                "skill",
                folder,
                "remove",
                "moved to the Recycle Bin".to_string(),
            );
            change.writing = Some(Writing::Recycle);
            change
        }
        (exists, _, false) => {
            let same = exists
                && SKILL_FILES.iter().all(|(name, contents)| {
                    fs::read_to_string(folder.join(name)).is_ok_and(|text| text == *contents)
                });
            if same {
                return Change::new(
                    agent,
                    "skill",
                    folder,
                    "unchanged",
                    "already this version".to_string(),
                );
            }
            let action = if exists { "update" } else { "create" };
            let mut change = Change::new(
                agent,
                "skill",
                folder,
                action,
                format!("{} files", SKILL_FILES.len()),
            );
            change.writing = Some(Writing::Skill);
            change
        }
    }
}

// ----------------------------------------------------------------- plan

fn plan(options: &Options) -> Vec<Change> {
    let mut changes = Vec::new();
    let project = options.project.as_ref();
    for agent in &options.agents {
        let agent = *agent;
        if options.mcp {
            changes.push(match agent {
                Agent::Claude => claude_mcp(options),
                Agent::Codex => codex_mcp(options),
                Agent::OpenCode => opencode_mcp(options),
            });
        }
        if options.skill {
            let root = match (agent, project) {
                (Agent::Claude, Some(p)) => p.join(".claude").join("skills"),
                (Agent::Claude, None) => options.home.join(".claude").join("skills"),
                (Agent::Codex, Some(p)) => p.join(".agents").join("skills"),
                (Agent::Codex, None) => options.home.join(".agents").join("skills"),
                (Agent::OpenCode, Some(p)) => p.join(".opencode").join("skills"),
                (Agent::OpenCode, None) => options.config_home.join("opencode").join("skills"),
            };
            changes.push(skill_change(agent, root, options));
        }
        if options.hooks {
            let path = match (agent, project) {
                (Agent::Claude, Some(p)) => Some(p.join(".claude").join("settings.json")),
                (Agent::Claude, None) => Some(options.home.join(".claude").join("settings.json")),
                (Agent::Codex, Some(p)) => Some(p.join(".codex").join("hooks.json")),
                (Agent::Codex, None) => Some(options.codex_home.join("hooks.json")),
                (Agent::OpenCode, _) => None,
            };
            changes.push(match path {
                Some(path) => hooks_change(agent, path, options),
                None => Change::new(
                    agent,
                    "hooks",
                    PathBuf::new(),
                    "not_available",
                    "OpenCode runs no command hooks; the agent can call the guard tool instead"
                        .to_string(),
                ),
            });
        }
    }
    changes
}

// ---------------------------------------------------------------- write

fn backup_name(path: &Path, as_of_unix: u64, attempt: u32) -> PathBuf {
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let suffix = if attempt == 0 {
        String::new()
    } else {
        format!("-{attempt}")
    };
    path.with_file_name(format!("{name}.cleandrive-backup-{as_of_unix}{suffix}"))
}

/// Writes one file: backs up the original, checks that it did not change
/// since it was read, and replaces it in one step.
fn write_file(
    path: &Path,
    contents: &str,
    original: Option<&Vec<u8>>,
    as_of_unix: u64,
) -> Result<Option<PathBuf>, String> {
    let current = fs::read(path).ok();
    if current.as_ref() != original {
        return Err("the file changed after it was read; run setup again".to_string());
    }
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(|_| "its folder could not be created".to_string())?;
    }
    let mut backup = None;
    if let Some(bytes) = original {
        for attempt in 0..100 {
            let name = backup_name(path, as_of_unix, attempt);
            match OpenOptions::new().write(true).create_new(true).open(&name) {
                Ok(mut file) => {
                    file.write_all(bytes)
                        .map_err(|_| "the backup could not be written".to_string())?;
                    backup = Some(name);
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(_) => return Err("the backup could not be written".to_string()),
            }
        }
        if backup.is_none() {
            return Err("no free name for the backup".to_string());
        }
    }
    let temporary = path.with_file_name(format!(
        "{}.cleandrive-new-{}",
        path.file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
        std::process::id()
    ));
    fs::write(&temporary, contents.as_bytes())
        .map_err(|_| "the file could not be written".to_string())?;
    if fs::rename(&temporary, path).is_err() {
        let _ = fs::remove_file(&temporary);
        return Err("the file could not be replaced".to_string());
    }
    Ok(backup)
}

fn write_skill(folder: &Path) -> Result<(), String> {
    for (name, contents) in SKILL_FILES {
        let path = folder.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|_| "the skill folder could not be created".to_string())?;
        }
        fs::write(&path, contents).map_err(|_| format!("{name} could not be written"))?;
    }
    Ok(())
}

fn on_path(executable: &Path) -> bool {
    let Some(folder) = executable.parent() else {
        return false;
    };
    let folder = folder.to_string_lossy().to_lowercase();
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|entry| {
            entry
                .to_string_lossy()
                .to_lowercase()
                .trim_end_matches('\\')
                == folder.trim_end_matches('\\')
        })
    })
}

/// Works out the changes, writes them when confirmed, and returns the report.
pub fn run(options: &Options) -> String {
    let mut changes = plan(options);
    if options.confirm {
        for change in &mut changes {
            let result = match &change.writing {
                None => continue,
                Some(Writing::File { contents, original }) => write_file(
                    &change.path,
                    contents,
                    original.as_ref(),
                    options.as_of_unix,
                )
                .map(|backup| change.backup = backup),
                Some(Writing::Skill) => write_skill(&change.path),
                Some(Writing::Recycle) => {
                    crate::system::move_to_recycle_bin(&change.path).map_err(|()| {
                        "the skill folder could not be moved to the Recycle Bin".to_string()
                    })
                }
            };
            if let Err(reason) = result {
                change.error = Some(reason);
            }
        }
    }

    let mut out = String::with_capacity(4096);
    out.push_str("{\"schema\":1,\"command\":\"setup\",\"action\":");
    json::push_string(&mut out, if options.remove { "remove" } else { "add" });
    let failed = changes.iter().any(|change| change.error.is_some());
    let _ = write!(
        out,
        ",\"dry_run\":{},\"status\":\"{}\",\n\"scope\":",
        !options.confirm,
        if failed { "partial" } else { "complete" }
    );
    json::push_string(
        &mut out,
        if options.project.is_some() {
            "project"
        } else {
            "user"
        },
    );
    out.push_str(",\"project\":");
    match &options.project {
        Some(project) => json::push_string(&mut out, &project.to_string_lossy()),
        None => out.push_str("null"),
    }
    out.push_str(",\"executable\":");
    json::push_string(&mut out, &exe(options));
    let _ = write!(out, ",\"on_path\":{}", on_path(&options.executable));
    out.push_str(",\"mcp_arguments\":[");
    for (index, argument) in mcp_arguments(options).iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        json::push_string(&mut out, argument);
    }
    out.push_str("],\n\"changes\":[");
    for (index, change) in changes.iter().enumerate() {
        out.push_str(if index == 0 { "\n" } else { ",\n" });
        out.push_str("{\"agent\":");
        json::push_string(&mut out, change.agent.name());
        out.push_str(",\"part\":");
        json::push_string(&mut out, change.part);
        out.push_str(",\"path\":");
        json::push_string(&mut out, &change.path.to_string_lossy());
        out.push_str(",\"action\":");
        json::push_string(&mut out, change.action);
        out.push_str(",\"detail\":");
        json::push_string(&mut out, &change.detail);
        let done = options.confirm && change.writing.is_some() && change.error.is_none();
        let _ = write!(out, ",\"done\":{done},\"backup\":");
        match &change.backup {
            Some(backup) => json::push_string(&mut out, &backup.to_string_lossy()),
            None => out.push_str("null"),
        }
        out.push_str(",\"error\":");
        match &change.error {
            Some(error) => json::push_string(&mut out, error),
            None => out.push_str("null"),
        }
        out.push('}');
    }
    out.push_str("\n],\n\"next\":[");
    for (index, agent) in options.agents.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        json::push_string(&mut out, agent.restart());
    }
    out.push_str("],\n\"note\":");
    json::push_string(
        &mut out,
        if options.confirm {
            "Each changed file was first copied next to itself as a .cleandrive-backup file. \
             cleandrive setup <agent> --remove --confirm --json takes the changes out again."
        } else {
            "Nothing was written. Add --confirm to make these changes; each changed file is \
             first copied next to itself as a backup."
        },
    );
    out.push_str("}\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toml_strings_are_literal_when_they_can_be() {
        assert_eq!(
            toml_string(r"C:\tools\cleandrive.exe"),
            r"'C:\tools\cleandrive.exe'"
        );
        assert_eq!(toml_string("it's"), "\"it's\"");
    }

    #[test]
    fn only_guard_hooks_count_as_ours() {
        let ours = json::parse(
            r#"{"hooks":[{"type":"command","command":"\"C:\\x\\cleandrive.exe\" guard --hook warn"}]}"#,
        )
        .unwrap();
        let other =
            json::parse(r#"{"hooks":[{"type":"command","command":"lint --fix"}]}"#).unwrap();
        assert!(is_our_hook(&ours));
        assert!(!is_our_hook(&other));
    }
}
