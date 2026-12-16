//! `agents`: what coding agents keep in the user profile. The command looks
//! where the environment points, so every test points it at a generated
//! profile. No real profile is read.

mod support;

use std::path::Path;
use std::process::Command;

use support::{Fixture, Value, cleandrive_with_environment, parse_json, relative};

fn git(folder: &Path, arguments: &[&str]) {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(arguments)
        .current_dir(folder)
        .output()
        .expect("git should start");
    assert!(output.status.success(), "git {arguments:?}: {output:?}");
}

fn profile(name: &str) -> Fixture {
    let fixture = Fixture::new(name);
    fixture.file("home/.codex/sessions/2026/a.jsonl", 150_000);
    fixture.file("home/.codex/log/codex.log", 300);
    fixture.file("home/.codex/worktrees/shop-fix/src/index.js", 2000);
    let worktree = fixture.path("home/.codex/worktrees/shop-fix");
    git(&worktree, &["init", "-q"]);
    git(&worktree, &["add", "."]);
    git(&worktree, &["commit", "-q", "-m", "first"]);
    fixture.file("home/.codex/worktrees/shop-fix/wip.txt", 40);
    fixture.file("home/.local/share/opencode/opencode.db", 400_000);
    fixture.file("home/.local/share/opencode/log/x.log", 100);
    fixture.file("home/.claude/projects/p/s.jsonl", 700);
    fixture.file(
        "home/AppData/Roaming/Code/User/globalStorage/saoudrizwan.claude-dev/tasks/t.json",
        400,
    );
    // Not an agent folder.
    fixture.file("home/.cargo/bin/tool.exe", 50);
    fixture
}

fn agents(fixture: &Fixture) -> Value {
    let run = cleandrive_with_environment(
        ["agents", "--json"],
        &[
            ("USERPROFILE", &fixture.path("home")),
            ("APPDATA", &fixture.path("home/AppData/Roaming")),
        ],
        &["LOCALAPPDATA", "SystemRoot"],
    );
    assert_eq!(run.status, Some(0), "stderr: {}", run.stderr);
    parse_json(&run.stdout)
}

fn agent<'a>(report: &'a Value, id: &str) -> &'a Value {
    report
        .get("agents")
        .as_list()
        .iter()
        .find(|agent| agent.get("id").as_str() == id)
        .unwrap_or_else(|| panic!("no agent {id}"))
}

#[test]
fn agents_are_measured_largest_first_and_nothing_changes() {
    let fixture = profile("agents-profile");
    let before = fixture.snapshot();

    let report = agents(&fixture);

    assert_eq!(report.get("command").as_str(), "agents");
    let order: Vec<&str> = report
        .get("agents")
        .as_list()
        .iter()
        .map(|agent| agent.get("id").as_str())
        .collect();
    assert_eq!(order, ["opencode", "codex", "claude-code", "cline"]);
    let opencode = agent(&report, "opencode");
    assert_eq!(opencode.get("size").as_u64(), 400_100);
    let biggest = &opencode.get("largest_files").as_list()[0];
    assert_eq!(
        relative(biggest.get("path").as_str(), &fixture.path("home")),
        ".local/share/opencode/opencode.db"
    );
    assert_eq!(biggest.get("category").as_str(), "database");
    assert!(
        agent(&report, "claude-code")
            .get("own_cleanup")
            .as_str()
            .contains("cleanupPeriodDays")
    );
    assert_eq!(agent(&report, "codex").get("own_cleanup"), &Value::Null);
    assert_eq!(fixture.snapshot(), before, "agents changed the profile");
}

#[test]
fn parts_are_named_and_worktrees_get_their_git_state() {
    let fixture = profile("agents-parts");

    let report = agents(&fixture);

    let codex = agent(&report, "codex");
    let parts: Vec<(String, &str)> = codex
        .get("parts")
        .as_list()
        .iter()
        .map(|part| {
            (
                relative(part.get("path").as_str(), &fixture.path("home/.codex")),
                part.get("kind").as_str(),
            )
        })
        .collect();
    assert_eq!(
        parts,
        [
            ("sessions".to_string(), "sessions"),
            ("worktrees".to_string(), "worktrees"),
            ("log".to_string(), "logs"),
        ]
    );
    let worktrees = codex.get("worktrees").as_list();
    assert_eq!(worktrees.len(), 1);
    assert_eq!(worktrees[0].get("summary").as_str(), "uncommitted-work");
    assert_eq!(worktrees[0].get("untracked_files").as_u64(), 1);
    assert_eq!(worktrees[0].get("size").as_u64(), 2040);
    let totals = report.get("totals");
    assert_eq!(totals.get("agents").as_u64(), 4);
    assert_eq!(totals.get("worktrees").as_u64(), 1);
    assert_eq!(totals.get("worktrees_with_work").as_u64(), 1);
}

#[test]
fn without_a_profile_nothing_is_found() {
    let run = cleandrive_with_environment(
        ["agents", "--json"],
        &[],
        &["USERPROFILE", "APPDATA", "LOCALAPPDATA", "SystemRoot"],
    );

    assert_eq!(run.status, Some(0));
    let report = parse_json(&run.stdout);
    assert!(report.get("agents").as_list().is_empty());
    assert_eq!(report.get("status").as_str(), "complete");
    assert_eq!(report.get("known_agents").as_u64(), 14);
}
