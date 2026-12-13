//! `caches`: the known cache locations and the tool folders of a user
//! profile. The command looks where the environment points, so every test
//! points it at a generated profile. No real profile is read.

mod support;

use std::path::Path;

use support::{Fixture, Run, Value, cleandrive, cleandrive_with_environment, parse_json};

/// A generated user profile with a few caches and tool folders.
fn profile(name: &str) -> Fixture {
    let fixture = Fixture::new(name);
    let local = "home/AppData/Local";
    fixture.file(&format!("{local}/npm-cache/_cacache/a.tgz"), 3000);
    fixture.file(&format!("{local}/pip/Cache/http/b.whl"), 2000);
    fixture.file(&format!("{local}/Temp/t.tmp"), 500);
    let chrome = format!("{local}/Google/Chrome/User Data");
    fixture.file(&format!("{chrome}/Default/Cache/Cache_Data/f_1"), 4000);
    fixture.file(&format!("{chrome}/Default/Code Cache/js/x"), 1000);
    fixture.file(&format!("{chrome}/Profile 1/Cache/Cache_Data/f_2"), 700);
    // Browsing history is not a cache and must not be counted.
    fixture.file(&format!("{chrome}/Default/History"), 9999);
    fixture.file("home/AppData/Roaming/Code/CachedData/abc/x.code", 800);
    fixture.file("home/.cargo/registry/cache/c.crate", 6000);
    fixture.file("home/.cargo/bin/tool.exe", 1000);
    fixture.file("home/.codex/sessions/s.jsonl", 5000);
    fixture.file("home/.codex/log/l.log", 300);
    fixture.file("home/.ssh/id_ed25519", 100);
    // Neither a known cache nor a dot-folder.
    fixture.file("home/.gitconfig", 40);
    fixture.file("home/Documents/letter.txt", 7777);
    fixture
}

/// Runs `caches --json` against the generated profile.
fn run_caches(fixture: &Fixture, options: &[&str]) -> Run {
    let mut arguments = vec!["caches", "--json"];
    arguments.extend(options);
    cleandrive_with_environment(
        arguments,
        &[
            ("USERPROFILE", &fixture.path("home")),
            ("LOCALAPPDATA", &fixture.path("home/AppData/Local")),
            ("APPDATA", &fixture.path("home/AppData/Roaming")),
        ],
        // Without this the real Windows folder would be measured.
        &["SystemRoot"],
    )
}

fn caches(fixture: &Fixture, options: &[&str]) -> Value {
    let run = run_caches(fixture, options);
    assert_eq!(run.status, Some(0), "stderr: {}", run.stderr);
    assert_eq!(run.stderr, "");
    parse_json(&run.stdout)
}

/// Each row as `id size files`.
fn rows(report: &Value, list: &str) -> Vec<String> {
    report
        .get(list)
        .as_list()
        .iter()
        .map(|row| {
            format!(
                "{} {} {}",
                row.get("id").as_str(),
                row.get("size").as_u64(),
                row.get("files").as_u64()
            )
        })
        .collect()
}

/// The largest parts of one row as `name size`.
fn parts(report: &Value, list: &str, id: &str) -> Vec<String> {
    report
        .get(list)
        .as_list()
        .iter()
        .find(|row| row.get("id").as_str() == id)
        .unwrap_or_else(|| panic!("no row {id}"))
        .get("largest")
        .as_list()
        .iter()
        .map(|part| {
            format!(
                "{} {}",
                part.get("name").as_str(),
                part.get("size").as_u64()
            )
        })
        .collect()
}

fn path_of(report: &Value, list: &str, id: &str, root: &Path) -> String {
    let row = report
        .get(list)
        .as_list()
        .iter()
        .find(|row| row.get("id").as_str() == id)
        .unwrap_or_else(|| panic!("no row {id}"));
    support::relative(row.get("path").as_str(), root)
}

#[test]
fn known_caches_and_tool_folders_are_measured_and_nothing_is_changed() {
    let fixture = profile("caches-profile");
    let before = fixture.snapshot();

    let report = caches(&fixture, &[]);

    assert_eq!(report.get("command").as_str(), "caches");
    assert_eq!(report.get("status").as_str(), "complete");
    assert_eq!(
        report.get("user_profile").as_str(),
        fixture.path("home").to_str().unwrap()
    );
    // Largest first.
    assert_eq!(
        rows(&report, "caches"),
        [
            "cargo-registry 6000 1",
            "chrome-cache 5700 3",
            "npm-cache 3000 1",
            "pip-cache 2000 1",
            "vscode-cached-data 800 1",
            "user-temp 500 1",
        ]
    );
    assert_eq!(
        rows(&report, "tool_folders"),
        [".cargo 7000 2", ".codex 5300 2", ".ssh 100 1"]
    );
    assert_eq!(
        path_of(&report, "caches", "chrome-cache", fixture.root()),
        "home/AppData/Local/Google/Chrome/User Data"
    );
    assert_eq!(
        path_of(&report, "tool_folders", ".codex", fixture.root()),
        "home/.codex"
    );

    let totals = report.get("totals");
    assert_eq!(totals.get("caches").as_u64(), 6);
    assert_eq!(totals.get("cache_bytes").as_u64(), 18_000);
    assert_eq!(totals.get("cache_text").as_str(), "17.6 KB");
    assert_eq!(totals.get("tool_folders").as_u64(), 3);
    assert_eq!(totals.get("tool_folder_bytes").as_u64(), 12_400);

    let known = report.get("known_locations");
    assert_eq!(known.get("checked").as_u64(), 36);
    assert_eq!(known.get("not_found").as_u64(), 30);
    assert_eq!(known.get("refused").as_u64(), 0);

    assert_eq!(fixture.snapshot(), before, "the command changed the tree");
}

#[test]
fn a_row_names_its_largest_parts() {
    let fixture = profile("caches-parts");

    let report = caches(&fixture, &[]);

    // A browser lists the cache folders of each profile.
    assert_eq!(
        parts(&report, "caches", "chrome-cache"),
        [
            "Default\\Cache 4000",
            "Default\\Code Cache 1000",
            "Profile 1\\Cache 700"
        ]
    );
    // Every other location lists its direct subfolders.
    assert_eq!(
        parts(&report, "tool_folders", ".codex"),
        ["sessions 5000", "log 300"]
    );
    assert_eq!(
        parts(&report, "tool_folders", ".cargo"),
        ["registry 6000", "bin 1000"]
    );
}

#[test]
fn rows_say_how_a_cache_is_cleared_and_which_folders_hold_secrets() {
    let fixture = profile("caches-advice");
    fixture.age("home/AppData/Local/npm-cache/_cacache/a.tgz", 90);

    let report = caches(&fixture, &[]);

    let row = |list: &str, id: &str| {
        report
            .get(list)
            .as_list()
            .iter()
            .find(|row| row.get("id").as_str() == id)
            .unwrap_or_else(|| panic!("no row {id}"))
            .clone()
    };
    let npm = row("caches", "npm-cache");
    assert_eq!(
        npm.keys(),
        [
            "id",
            "kind",
            "path",
            "size",
            "size_text",
            "files",
            "idle_days",
            "complete",
            "description",
            "clear_with",
            "largest"
        ]
    );
    assert_eq!(npm.get("kind").as_str(), "cache");
    assert_eq!(npm.get("clear_with").as_str(), "npm cache clean --force");
    assert_eq!(npm.get("idle_days").as_u64(), 90);
    assert_eq!(
        row("caches", "chrome-cache").get("kind").as_str(),
        "browser-cache"
    );
    assert_eq!(row("caches", "user-temp").get("kind").as_str(), "temporary");

    let ssh = row("tool_folders", ".ssh");
    assert_eq!(
        ssh.keys(),
        [
            "id",
            "kind",
            "path",
            "size",
            "size_text",
            "files",
            "idle_days",
            "complete",
            "description",
            "sensitive",
            "largest"
        ]
    );
    assert_eq!(ssh.get("kind").as_str(), "tool-folder");
    assert!(ssh.get("sensitive").as_bool());
    assert!(!row("tool_folders", ".codex").get("sensitive").as_bool());
}

#[test]
fn the_report_has_exactly_the_documented_members() {
    let fixture = profile("caches-members");

    let report = caches(&fixture, &[]);

    assert_eq!(
        report.keys(),
        [
            "schema",
            "command",
            "status",
            "user_profile",
            "top",
            "as_of_unix",
            "max_entries",
            "max_seconds",
            "totals",
            "caches",
            "tool_folders",
            "omitted",
            "known_locations",
            "visited",
            "pruned",
            "errors",
            "error_samples",
            "entry_limit_reached",
            "time_limit_reached",
            "note",
        ]
    );
    assert_eq!(report.get("top").as_u64(), 30);
}

#[test]
fn top_lists_the_largest_rows_and_sums_the_rest() {
    let fixture = profile("caches-top");

    let report = caches(&fixture, &["--top", "2"]);

    assert_eq!(
        rows(&report, "caches"),
        ["cargo-registry 6000 1", "chrome-cache 5700 3"]
    );
    assert_eq!(
        rows(&report, "tool_folders"),
        [".cargo 7000 2", ".codex 5300 2"]
    );
    let omitted = report.get("omitted");
    assert_eq!(omitted.get("caches").as_u64(), 4);
    assert_eq!(omitted.get("cache_bytes").as_u64(), 6300);
    assert_eq!(omitted.get("tool_folders").as_u64(), 1);
    assert_eq!(omitted.get("tool_folder_bytes").as_u64(), 100);
    // The totals cover the omitted rows as well.
    assert_eq!(report.get("totals").get("cache_bytes").as_u64(), 18_000);
}

#[test]
fn a_cache_location_that_is_a_link_is_refused_and_not_followed() {
    let fixture = profile("caches-link");
    fixture.file("elsewhere/huge.bin", 50_000);
    fixture.dir("home/AppData/Local/uv");
    fixture.junction("home/AppData/Local/uv/cache", "elsewhere");
    fixture.junction("home/.linked", "elsewhere");

    let report = caches(&fixture, &[]);

    assert!(
        !rows(&report, "caches")
            .iter()
            .any(|row| row.starts_with("uv-cache"))
    );
    assert!(
        !rows(&report, "tool_folders")
            .iter()
            .any(|row| row.starts_with(".linked"))
    );
    assert_eq!(report.get("known_locations").get("refused").as_u64(), 1);
    assert_eq!(report.get("totals").get("cache_bytes").as_u64(), 18_000);

    fixture.remove_junction("home/AppData/Local/uv/cache");
    fixture.remove_junction("home/.linked");
}

#[test]
fn a_folder_that_cannot_be_listed_makes_the_report_partial() {
    let fixture = profile("caches-denied");
    let _ban = fixture.deny_listing("home/.codex/sessions");

    let report = caches(&fixture, &[]);

    assert_eq!(report.get("status").as_str(), "partial");
    assert_eq!(report.get("errors").get("access_denied").as_u64(), 1);
    let codex = report
        .get("tool_folders")
        .as_list()
        .iter()
        .find(|row| row.get("id").as_str() == ".codex")
        .expect("the .codex row");
    assert!(!codex.get("complete").as_bool());
    assert_eq!(codex.get("size").as_u64(), 300);
}

#[test]
fn the_time_budget_leaves_later_locations_unmeasured_and_says_so() {
    let fixture = profile("caches-time");

    let report = caches(&fixture, &["--max-seconds", "0"]);

    assert_eq!(report.get("status").as_str(), "partial");
    assert!(report.get("time_limit_reached").as_bool());
    assert!(report.get("known_locations").get("unmeasured").as_u64() > 0);
}

#[test]
fn without_a_user_profile_nothing_is_found() {
    let run = cleandrive_with_environment(
        ["caches", "--json"],
        &[],
        &["USERPROFILE", "LOCALAPPDATA", "APPDATA", "SystemRoot"],
    );

    assert_eq!(run.status, Some(0), "stderr: {}", run.stderr);
    let report = parse_json(&run.stdout);
    assert_eq!(report.get("user_profile"), &Value::Null);
    assert!(report.get("caches").as_list().is_empty());
    assert!(report.get("tool_folders").as_list().is_empty());
    assert_eq!(report.get("known_locations").get("not_found").as_u64(), 36);
    assert_eq!(report.get("status").as_str(), "complete");
}

#[test]
fn invalid_arguments_are_refused_with_empty_stdout() {
    let refused: [&[&str]; 5] = [
        &["caches"],
        &["caches", "--json", "--json"],
        // It takes no folder.
        &["caches", "C:/", "--json"],
        &["caches", "--json", "--top", "x"],
        &["caches", "--json", "--stale-days", "3"],
    ];

    for arguments in refused {
        let run = cleandrive(arguments);

        assert_eq!(run.status, Some(2), "arguments: {arguments:?}");
        assert_eq!(run.stdout, "", "arguments: {arguments:?}");
        assert!(!run.stderr.is_empty(), "arguments: {arguments:?}");
    }
}
