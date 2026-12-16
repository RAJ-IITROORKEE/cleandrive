//! `setup`: CleanDrive added to the settings of Claude Code, Codex and
//! OpenCode in a generated user profile, and taken out again.

mod support;

use std::fs;
use std::path::Path;

use support::{Fixture, Run, Value, cleandrive_with_environment, parse_json};

fn text(path: &Path) -> &str {
    path.to_str().expect("a Unicode path")
}

fn setup(fixture: &Fixture, arguments: &[&str]) -> Run {
    let home = fixture.path("home");
    let mut words = vec!["setup"];
    words.extend_from_slice(arguments);
    words.push("--json");
    cleandrive_with_environment(
        &words,
        &[("USERPROFILE", &home)],
        &["CODEX_HOME", "XDG_CONFIG_HOME"],
    )
}

fn report(run: &Run) -> Value {
    assert_eq!(run.status, Some(0), "stderr: {}", run.stderr);
    parse_json(&run.stdout)
}

/// Each change as `agent part action`.
fn actions(report: &Value) -> Vec<String> {
    report
        .get("changes")
        .as_list()
        .iter()
        .map(|change| {
            format!(
                "{} {} {}",
                change.get("agent").as_str(),
                change.get("part").as_str(),
                change.get("action").as_str()
            )
        })
        .collect()
}

/// A profile where each agent already has settings of its own.
fn profile(name: &str) -> Fixture {
    let fixture = Fixture::new(name);
    fixture.file_with(
        "home/.claude.json",
        br#"{"numStartups": 3, "mcpServers": {"other": {"type": "stdio", "command": "other.exe", "args": [], "env": {}}}, "projects": {"D:/x": {"allowedTools": []}}}"#,
    );
    fixture.file_with(
        "home/.claude/settings.json",
        br#"{"theme": "dark", "hooks": {"PreToolUse": [{"matcher": "Edit", "hooks": [{"type": "command", "command": "lint --fix"}]}]}}"#,
    );
    fixture.file_with(
        "home/.config/opencode/opencode.json",
        br#"{"$schema": "https://opencode.ai/config.json", "mcp": {"other": {"type": "local", "command": ["other.exe"], "enabled": true}}}"#,
    );
    fixture.file_with(
        "home/.codex/config.toml",
        b"model = \"gpt-5\"\n\n[mcp_servers.other]\ncommand = \"other.exe\"\n",
    );
    fixture.dir("work");
    fixture
}

fn json_file(fixture: &Fixture, relative: &str) -> serde_like::Json {
    serde_like::Json(parse_json(
        &fs::read_to_string(fixture.path(relative)).unwrap(),
    ))
}

/// Small helpers to walk a parsed JSON document.
mod serde_like {
    use super::Value;

    pub struct Json(pub Value);

    impl Json {
        pub fn at(&self, keys: &[&str]) -> Option<&Value> {
            let mut value = &self.0;
            for key in keys {
                value = value.find(key)?;
            }
            Some(value)
        }
    }
}

#[test]
fn a_dry_run_shows_every_change_and_writes_nothing() {
    let fixture = profile("setup-dry");
    let before = fixture.snapshot();

    let report = report(&setup(&fixture, &["all"]));
    assert!(report.get("dry_run").as_bool());
    assert_eq!(report.get("scope").as_str(), "user");
    assert_eq!(
        actions(&report),
        [
            "claude mcp update",
            "claude skill create",
            "claude hooks update",
            "codex mcp update",
            "codex skill create",
            "codex hooks create",
            "opencode mcp update",
            "opencode skill create",
            "opencode hooks not_available",
        ]
    );
    assert_eq!(fixture.snapshot(), before);
}

#[test]
fn confirmed_setup_adds_cleandrive_and_keeps_everything_else() {
    let fixture = profile("setup-confirm");
    let work = fixture.path("work");
    let run = setup(
        &fixture,
        &[
            "all",
            "--allow",
            text(&work),
            "--min-free-gb",
            "3",
            "--confirm",
        ],
    );
    let done = report(&run);
    assert_eq!(done.get("status").as_str(), "complete");
    let executable = done.get("executable").as_str().to_string();
    let expected_args = ["mcp", "--allow", text(&work)];

    // Claude Code: the server beside the existing one, other keys kept.
    let claude = json_file(&fixture, "home/.claude.json");
    assert_eq!(claude.at(&["numStartups"]).unwrap().as_u64(), 3);
    assert!(claude.at(&["projects", "D:/x"]).is_some());
    assert!(claude.at(&["mcpServers", "other"]).is_some());
    let server = claude.at(&["mcpServers", "cleandrive"]).unwrap();
    assert_eq!(server.get("command").as_str(), executable);
    let args: Vec<&str> = server
        .get("args")
        .as_list()
        .iter()
        .map(Value::as_str)
        .collect();
    assert_eq!(args, expected_args);

    // Claude Code hooks: the user's own hook stays, the guard is added.
    let settings = json_file(&fixture, "home/.claude/settings.json");
    assert_eq!(settings.at(&["theme"]).unwrap().as_str(), "dark");
    let pre = settings.at(&["hooks", "PreToolUse"]).unwrap().as_list();
    assert_eq!(pre.len(), 2);
    assert_eq!(pre[0].get("matcher").as_str(), "Edit");
    assert_eq!(pre[1].get("matcher").as_str(), "Bash");
    let block = pre[1].get("hooks").as_list()[0].get("command").as_str();
    assert_eq!(
        block,
        format!("\"{executable}\" guard --hook block --min-free-gb 3")
    );
    assert!(settings.at(&["hooks", "SessionStart"]).is_some());

    // Codex: a TOML table appended, the rest untouched.
    let toml = fs::read_to_string(fixture.path("home/.codex/config.toml")).unwrap();
    assert!(
        toml.starts_with("model = \"gpt-5\"\n\n[mcp_servers.other]\ncommand = \"other.exe\"\n"),
        "{toml}"
    );
    assert!(
        toml.contains(&format!(
            "[mcp_servers.cleandrive]\ncommand = '{executable}'\n"
        )),
        "{toml}"
    );
    let codex_hooks = json_file(&fixture, "home/.codex/hooks.json");
    let start = codex_hooks
        .at(&["hooks", "SessionStart"])
        .unwrap()
        .as_list();
    assert_eq!(start[0].get("matcher").as_str(), "startup");

    // OpenCode: the file's own layout, servers named under `mcp`.
    let opencode = json_file(&fixture, "home/.config/opencode/opencode.json");
    let entry = opencode.at(&["mcp", "cleandrive"]).unwrap();
    assert_eq!(entry.get("type").as_str(), "local");
    assert_eq!(entry.get("command").as_list()[0].as_str(), executable);
    assert!(opencode.at(&["mcp", "other"]).is_some());

    // The skill, byte for byte as in the repository, in three places.
    let skill = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("skills/cleandrive/SKILL.md"),
    )
    .unwrap();
    for folder in [
        "home/.claude/skills/cleandrive",
        "home/.agents/skills/cleandrive",
        "home/.config/opencode/skills/cleandrive",
    ] {
        let installed = fs::read_to_string(fixture.path(&format!("{folder}/SKILL.md"))).unwrap();
        assert_eq!(installed, skill, "{folder}");
        assert!(
            fixture
                .path(&format!("{folder}/references/report.md"))
                .exists()
        );
    }

    // Every changed file was backed up as it was.
    let backups: Vec<String> = done
        .get("changes")
        .as_list()
        .iter()
        .filter_map(|change| match change.get("backup") {
            Value::Text(path) => Some(path.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(backups.len(), 4);
    let claude_backup = backups
        .iter()
        .find(|path| path.contains(".claude.json.cleandrive-backup-"))
        .unwrap();
    assert!(
        fs::read_to_string(claude_backup)
            .unwrap()
            .starts_with("{\"numStartups\": 3")
    );

    // A second run changes nothing.
    let again = report(&setup(
        &fixture,
        &["all", "--allow", text(&work), "--min-free-gb", "3"],
    ));
    assert!(
        actions(&again)
            .iter()
            .all(|row| row.ends_with(" unchanged") || row.ends_with(" not_available")),
        "{:?}",
        actions(&again)
    );

    // Removal takes the entries out and leaves the user's own.
    let removed = report(&setup(
        &fixture,
        &["all", "--no-skill", "--remove", "--confirm"],
    ));
    assert_eq!(removed.get("status").as_str(), "complete");
    let claude = json_file(&fixture, "home/.claude.json");
    assert!(claude.at(&["mcpServers", "cleandrive"]).is_none());
    assert!(claude.at(&["mcpServers", "other"]).is_some());
    let settings = json_file(&fixture, "home/.claude/settings.json");
    assert_eq!(
        settings
            .at(&["hooks", "PreToolUse"])
            .unwrap()
            .as_list()
            .len(),
        1
    );
    assert!(settings.at(&["hooks", "SessionStart"]).is_none());
    let toml = fs::read_to_string(fixture.path("home/.codex/config.toml")).unwrap();
    assert_eq!(
        toml,
        "model = \"gpt-5\"\n\n[mcp_servers.other]\ncommand = \"other.exe\"\n"
    );
    let codex_hooks = json_file(&fixture, "home/.codex/hooks.json");
    assert!(codex_hooks.at(&["hooks"]).is_none());
    let opencode = json_file(&fixture, "home/.config/opencode/opencode.json");
    assert!(opencode.at(&["mcp", "cleandrive"]).is_none());
}

#[test]
fn a_file_with_comments_or_a_foreign_skill_is_left_alone() {
    let fixture = profile("setup-refuse");
    let commented = b"{\n  // my settings\n  \"theme\": \"dark\"\n}\n";
    fixture.file_with("home/.claude/settings.json", commented);
    fixture.file_with(
        "home/.agents/skills/cleandrive/SKILL.md",
        b"---\nname: something-else\n---\nmine\n",
    );

    let done = report(&setup(&fixture, &["claude", "codex", "--confirm"]));
    let changes = done.get("changes").as_list();
    let hooks = changes
        .iter()
        .find(|c| c.get("agent").as_str() == "claude" && c.get("part").as_str() == "hooks")
        .unwrap();
    assert_eq!(hooks.get("action").as_str(), "refused");
    assert!(
        hooks.get("detail").as_str().contains("guard --hook block"),
        "{hooks:?}"
    );
    assert_eq!(
        fs::read(fixture.path("home/.claude/settings.json")).unwrap(),
        commented
    );
    let skill = changes
        .iter()
        .find(|c| c.get("agent").as_str() == "codex" && c.get("part").as_str() == "skill")
        .unwrap();
    assert_eq!(skill.get("action").as_str(), "refused");
    assert_eq!(
        fs::read_to_string(fixture.path("home/.agents/skills/cleandrive/SKILL.md")).unwrap(),
        "---\nname: something-else\n---\nmine\n"
    );
}

#[test]
fn project_scope_writes_into_the_project() {
    let fixture = profile("setup-project");
    let project = fixture.path("work");
    let done = report(&setup(
        &fixture,
        &[
            "claude",
            "codex",
            "opencode",
            "--project",
            text(&project),
            "--no-skill",
            "--confirm",
        ],
    ));
    assert_eq!(done.get("scope").as_str(), "project");
    for file in [
        "work/.mcp.json",
        "work/.claude/settings.json",
        "work/.codex/config.toml",
        "work/.codex/hooks.json",
        "work/opencode.json",
    ] {
        assert!(fixture.path(file).exists(), "{file}");
    }
    let opencode = json_file(&fixture, "work/opencode.json");
    assert!(opencode.at(&["mcp", "servers", "cleandrive"]).is_some());
    // The user's own files are untouched.
    let claude = json_file(&fixture, "home/.claude.json");
    assert!(claude.at(&["mcpServers", "cleandrive"]).is_none());
}

#[test]
fn setup_refuses_unclear_requests() {
    let fixture = profile("setup-args");
    for arguments in [
        vec![],
        vec!["cursor"],
        vec!["claude", "--no-mcp", "--no-skill", "--no-hooks"],
        vec!["claude", "--remove", "--allow", "C:/"],
        vec!["claude", "--min-free-gb", "lots"],
    ] {
        let run = setup(&fixture, &arguments);
        assert_eq!(run.status, Some(2), "{arguments:?}: {}", run.stderr);
    }
    let run = setup(&fixture, &["claude", "--allow", "Z:/does/not/exist"]);
    assert_eq!(run.status, Some(3));
}
