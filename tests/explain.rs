//! `explain`: what CleanDrive knows about one path, and how cautious to be.

mod support;

use std::path::Path;

use support::{Fixture, MappedDrive, Value, cleandrive, cleandrive_with_environment, parse_json};

fn text(path: &Path) -> &str {
    path.to_str().expect("a Unicode path")
}

/// Explains a path of the fixture through a drive letter mapped onto it, so
/// that no folder above it (such as the build's own `target`) is in the way.
fn explain(drive: &MappedDrive, relative: &str) -> Value {
    let run = cleandrive_with_environment(
        ["explain", text(&drive.path(relative)), "--json"],
        &[
            ("USERPROFILE", &drive.path("home")),
            ("LOCALAPPDATA", &drive.path("home/local")),
            ("APPDATA", &drive.path("home/roaming")),
            ("SystemRoot", &drive.path("windows")),
            ("TEMP", &drive.path("home/local/temp")),
        ],
        &[],
    );
    assert_eq!(run.status, Some(0), "stderr: {}", run.stderr);
    parse_json(&run.stdout)
}

/// The facts as `source id risk suggestion`, and the verdict.
fn summary(report: &Value) -> (Vec<String>, String) {
    let facts = report
        .get("facts")
        .as_list()
        .iter()
        .map(|fact| {
            let id = match fact.get("id") {
                Value::Text(id) => id.clone(),
                _ => "-".to_string(),
            };
            format!(
                "{} {} {} {}",
                fact.get("source").as_str(),
                id,
                fact.get("risk").as_str(),
                fact.get("suggestion").as_str()
            )
        })
        .collect();
    let verdict = report.get("verdict");
    (
        facts,
        format!(
            "{} {}",
            verdict.get("risk").as_str(),
            verdict.get("suggestion").as_str()
        ),
    )
}

fn world(name: &str) -> Fixture {
    let fixture = Fixture::new(name);
    // An idle project and an active one.
    fixture.dir("work/old/.git");
    fixture.file("work/old/package.json", 30);
    fixture.file("work/old/src/index.js", 100);
    fixture.file("work/old/node_modules/pkg/index.js", 700);
    fixture.dir("work/new/.git");
    fixture.file("work/new/package.json", 30);
    fixture.file("work/new/node_modules/pkg/index.js", 500);
    fixture.file("work/loose/notes.txt", 10);
    // Known locations of the user.
    fixture.file("home/local/npm-cache/_cacache/index", 300);
    fixture.file("home/.claude/projects/session.jsonl", 200);
    fixture.file(
        "home/.rustup/toolchains/1.80.0-x86_64-pc-windows-msvc/bin/rustc.exe",
        400,
    );
    fixture.file("windows/Installer/app.msi", 900);
    fixture.age_all(400);
    fixture.age("work/new/package.json", 1);
    fixture
}

#[test]
fn leftovers_get_the_tier_dev_scan_gives_them() {
    let fixture = world("explain-leftovers");
    let drive = fixture.as_drive();
    let idle = explain(&drive, "work/old/node_modules");
    assert_eq!(idle.get("kind").as_str(), "folder");
    assert_eq!(idle.get("size").as_u64(), 700);
    let (facts, verdict) = summary(&idle);
    assert_eq!(facts, ["leftover node_modules low Remove candidate"]);
    assert_eq!(verdict, "low Remove candidate");
    assert!(
        idle.get("facts").as_list()[0]
            .get("action")
            .as_str()
            .contains("npm")
    );
    assert_eq!(
        idle.get("project").get("path").as_str(),
        text(&drive.path("work/old"))
    );

    let active = explain(&drive, "work/new/node_modules");
    let (facts, verdict) = summary(&active);
    assert_eq!(facts, ["leftover node_modules medium Review"]);
    assert_eq!(verdict, "medium Review");
    assert!(
        active.get("facts").as_list()[0]
            .get("detail")
            .as_str()
            .contains("active")
    );

    let inside = explain(&drive, "work/old/node_modules/pkg/index.js");
    assert_eq!(inside.get("kind").as_str(), "file");
    assert!(
        inside.get("facts").as_list()[0]
            .get("detail")
            .as_str()
            .starts_with("inside ")
    );
}

#[test]
fn known_locations_are_named_with_their_owner() {
    let fixture = world("explain-known");
    let drive = fixture.as_drive();
    let (facts, verdict) = summary(&explain(&drive, "home/local/npm-cache"));
    assert_eq!(facts, ["cache npm-cache low Clear with its tool"]);
    assert_eq!(verdict, "low Clear with its tool");

    let (facts, _) = summary(&explain(&drive, "home/.claude/projects"));
    assert!(
        facts.contains(&"agent claude-code medium Review".to_string()),
        "{facts:?}"
    );

    let toolchain = explain(
        &drive,
        "home/.rustup/toolchains/1.80.0-x86_64-pc-windows-msvc",
    );
    let (facts, _) = summary(&toolchain);
    assert!(
        facts.contains(&"toolchain rustup medium Review".to_string()),
        "{facts:?}"
    );
    let detail = toolchain
        .get("facts")
        .as_list()
        .iter()
        .find(|fact| fact.get("source").as_str() == "toolchain")
        .unwrap()
        .get("detail")
        .as_str()
        .to_string();
    assert!(detail.contains("1.80.0"), "{detail}");

    let (facts, verdict) = summary(&explain(&drive, "windows/Installer"));
    assert_eq!(facts, ["windows installer_cache high Leave alone"]);
    assert_eq!(verdict, "high Leave alone");
}

#[test]
fn git_data_policies_links_and_unknown_folders_are_handled_with_care() {
    let fixture = world("explain-care");
    let drive = fixture.as_drive();
    fixture.file_with("work/old/.git/HEAD", b"ref: refs/heads/main\n");
    let (facts, verdict) = summary(&explain(&drive, "work/old/.git/HEAD"));
    assert_eq!(facts, ["git-data - high Keep"]);
    assert_eq!(verdict, "high Keep");

    let (_, verdict) = summary(&explain(&drive, "work/loose"));
    assert_eq!(verdict, "medium Look closer");

    fixture.file_with("work/old/.cleandrive.toml", b"keep = [\"node_modules\"]\n");
    let (facts, verdict) = summary(&explain(&drive, "work/old/node_modules"));
    assert!(
        facts.contains(&"policy - high Keep".to_string()),
        "{facts:?}"
    );
    assert_eq!(verdict, "high Keep");

    fixture.dir("elsewhere");
    fixture.junction("work/loose/link", "elsewhere");
    let link = explain(&drive, "work/loose/link");
    assert_eq!(link.get("kind").as_str(), "link");
    assert!(link.get("link_target").as_str().ends_with("elsewhere"));
    let (facts, _) = summary(&link);
    assert!(
        facts.iter().any(|fact| fact.starts_with("link ")),
        "{facts:?}"
    );
}

#[test]
fn explain_refuses_what_is_not_there() {
    let fixture = Fixture::new("explain-refuse");
    let missing = fixture.path("nothing");
    for (arguments, status) in [
        (vec!["explain"], 2),
        (vec!["explain", text(&missing)], 2),
        (vec!["explain", text(&missing), "--json"], 3),
        (vec!["explain", "\\\\server\\share\\x", "--json"], 3),
    ] {
        let run = cleandrive(&arguments);
        assert_eq!(run.status, Some(status), "{arguments:?}: {}", run.stderr);
    }
}
