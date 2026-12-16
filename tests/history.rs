//! `snapshot`, `trend` and `schedule`: free space and usage over time.

mod support;

use std::fs;
use std::path::Path;
use std::process::{self, Command};

use support::{Fixture, Value, cleandrive, parse_json};

const DAY: u64 = 86_400;
/// 2026-01-01 UTC.
const START: u64 = 1_767_225_600;

fn run_json(arguments: &[&str]) -> Value {
    let run = cleandrive(arguments);
    assert_eq!(run.status, Some(0), "stderr: {}", run.stderr);
    assert_eq!(run.stderr, "");
    parse_json(&run.stdout)
}

fn text(path: &Path) -> &str {
    path.to_str().expect("fixture paths are Unicode")
}

fn file_names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .expect("the history folder should exist")
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn snapshot_writes_new_files_and_never_replaces_one() {
    let fixture = Fixture::new("history-snapshot");
    fixture.file("work/site/node_modules/a.js", 3000);
    fixture.file("work/notes.txt", 100);
    let history = fixture.path("history");
    let work = fixture.path("work");
    let as_of = START.to_string();
    let arguments = [
        "snapshot",
        "--json",
        "--history",
        text(&history),
        "--folder",
        text(&work),
        "--as-of",
        &as_of,
    ];

    let first = run_json(&arguments);
    assert_eq!(first.get("command").as_str(), "snapshot");
    assert_eq!(first.get("status").as_str(), "complete");
    assert_eq!(first.get("as_of_unix").as_u64(), START);
    let written = first.get("written").as_list();
    assert_eq!(written.len(), 2);
    assert_eq!(written[0].get("kind").as_str(), "volumes");
    assert_eq!(written[1].get("kind").as_str(), "usage");
    assert_eq!(written[1].get("root").as_str(), text(&work));
    assert!(first.get("failed").as_list().is_empty());
    assert!(!first.get("drives").as_list().is_empty());

    // The usage report is a normal report of the folder, at that moment.
    let saved = fs::read_to_string(written[1].get("file").as_str()).unwrap();
    let usage = parse_json(&saved);
    assert_eq!(usage.get("command").as_str(), "usage");
    assert_eq!(usage.get("as_of_unix").as_u64(), START);
    assert_eq!(usage.get("totals").get("bytes").as_u64(), 3100);
    let volumes = parse_json(&fs::read_to_string(written[0].get("file").as_str()).unwrap());
    assert_eq!(volumes.get("command").as_str(), "snapshot volumes");
    let drive = &volumes.get("volumes").as_list()[0];
    assert!(drive.get("total_bytes").as_u64() >= drive.get("available_bytes").as_u64());

    // The same moment again gets new names.
    let before = file_names(&history);
    let second = run_json(&arguments);
    let after = file_names(&history);
    assert_eq!(before.len(), 2);
    assert_eq!(after.len(), 4);
    for name in &before {
        assert!(after.contains(name));
    }
    let second_file = second.get("written").as_list()[0].get("file").as_str();
    assert!(
        second_file.ends_with(&format!("volumes-{START}-2.json")),
        "{second_file}"
    );
}

#[test]
fn snapshot_reports_a_refused_folder_and_still_records_the_drives() {
    let fixture = Fixture::new("history-refused");
    let history = fixture.path("history");
    let missing = fixture.path("missing");
    let report = run_json(&[
        "snapshot",
        "--json",
        "--history",
        text(&history),
        "--folder",
        text(&missing),
    ]);
    assert_eq!(report.get("status").as_str(), "partial");
    assert_eq!(report.get("written").as_list().len(), 1);
    let failed = report.get("failed").as_list();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].get("folder").as_str(), text(&missing));
    assert!(
        failed[0].get("reason").as_str().contains("does not exist"),
        "{:?}",
        failed[0]
    );
}

/// Writes a volumes snapshot as `snapshot` would.
fn volumes_file(history: &Path, as_of: u64, drives: &[(&str, u64, u64)]) {
    let rows: Vec<String> = drives
        .iter()
        .map(|(root, total, available)| {
            format!(
                "{{\"root\":\"{}\",\"label\":null,\"total_bytes\":{total},\"free_bytes\":{available},\"available_bytes\":{available}}}",
                root.replace('\\', "\\\\")
            )
        })
        .collect();
    fs::create_dir_all(history).unwrap();
    fs::write(
        history.join(format!("volumes-{as_of}.json")),
        format!(
            "{{\"schema\":1,\"command\":\"snapshot volumes\",\"as_of_unix\":{as_of},\"volumes\":[{}]}}\n",
            rows.join(",")
        ),
    )
    .unwrap();
}

fn drive<'a>(report: &'a Value, root: &str) -> &'a Value {
    report
        .get("drives")
        .as_list()
        .iter()
        .find(|row| row.get("root").as_str() == root)
        .unwrap_or_else(|| panic!("no drive {root} in {report:?}"))
}

#[test]
fn trend_fits_how_fast_each_drive_fills() {
    let fixture = Fixture::new("history-trend");
    let history = fixture.path("history");
    let gb = 1_000_000_000;
    volumes_file(
        &history,
        START,
        &[("Y:\\", 500 * gb, 100 * gb), ("X:\\", 200 * gb, 50 * gb)],
    );
    volumes_file(&history, START + 10 * DAY, &[("Y:\\", 500 * gb, 90 * gb)]);
    volumes_file(&history, START + 20 * DAY, &[("Y:\\", 500 * gb, 80 * gb)]);
    // Neither of these is a snapshot.
    fs::write(history.join("volumes-broken.json"), "{not json").unwrap();
    fs::write(history.join("readme.txt"), "ignored").unwrap();

    let report = run_json(&["trend", "--json", "--history", text(&history)]);
    assert_eq!(report.get("command").as_str(), "trend");
    assert_eq!(report.get("status").as_str(), "partial");
    let snapshots = report.get("snapshots");
    assert_eq!(snapshots.get("volume_files").as_u64(), 3);
    assert_eq!(snapshots.get("unreadable").as_u64(), 1);
    assert_eq!(snapshots.get("first_as_of_unix").as_u64(), START);
    assert_eq!(snapshots.get("last_as_of_unix").as_u64(), START + 20 * DAY);

    let filling = drive(&report, "Y:\\");
    assert_eq!(filling.get("snapshots").as_u64(), 3);
    assert_eq!(filling.get("days_spanned").as_u64(), 20);
    assert_eq!(filling.get("outlook").as_str(), "filling");
    assert_eq!(filling.get("per_day_bytes"), &Value::Negative(gb));
    assert_eq!(filling.get("change_bytes"), &Value::Negative(20 * gb));
    assert_eq!(filling.get("days_until_full").as_u64(), 80);
    // Low space starts below a twentieth of the drive: 25 GB here.
    assert_eq!(filling.get("days_until_low").as_u64(), 55);
    assert!(!filling.get("low_space_now").as_bool());
    assert!(filling.get("per_day_text").as_str().starts_with('-'));

    let once = drive(&report, "X:\\");
    assert_eq!(once.get("outlook").as_str(), "too_little_history");
    assert_eq!(once.get("per_day_bytes"), &Value::Null);
    assert_eq!(once.get("days_until_full"), &Value::Null);

    // A window of 15 days leaves out the first snapshot.
    let recent = run_json(&[
        "trend",
        "--json",
        "--history",
        text(&history),
        "--days",
        "15",
    ]);
    let filling = drive(&recent, "Y:\\");
    assert_eq!(filling.get("snapshots").as_u64(), 2);
    assert_eq!(filling.get("first_as_of_unix").as_u64(), START + 10 * DAY);
    assert!(
        recent
            .get("drives")
            .as_list()
            .iter()
            .all(|row| row.get("root").as_str() != "X:\\")
    );
}

#[test]
fn trend_calls_a_drive_steady_or_freeing() {
    let fixture = Fixture::new("history-steady");
    let history = fixture.path("history");
    let gb = 1_000_000_000;
    volumes_file(
        &history,
        START,
        &[("Y:\\", 500 * gb, 100 * gb), ("X:\\", 500 * gb, 100 * gb)],
    );
    volumes_file(
        &history,
        START + 30 * DAY,
        &[
            ("Y:\\", 500 * gb, 100 * gb - 1000),
            ("X:\\", 500 * gb, 160 * gb),
        ],
    );
    let report = run_json(&["trend", "--json", "--history", text(&history)]);
    assert_eq!(report.get("status").as_str(), "complete");
    assert_eq!(drive(&report, "Y:\\").get("outlook").as_str(), "steady");
    assert_eq!(drive(&report, "Y:\\").get("days_until_full"), &Value::Null);
    let freeing = drive(&report, "X:\\");
    assert_eq!(freeing.get("outlook").as_str(), "freeing");
    assert_eq!(freeing.get("per_day_bytes").as_u64(), 2 * gb);
    assert_eq!(freeing.get("change_text").as_str(), "+55.9 GB");
}

#[test]
fn trend_shows_which_followed_folders_grew() {
    let fixture = Fixture::new("history-growth");
    fixture.file("work/site/src/main.rs", 1000);
    fixture.file("work/docs/guide.md", 500);
    let history = fixture.path("history");
    let work = fixture.path("work");
    for (as_of, grow) in [(START, false), (START + 3 * DAY, true)] {
        if grow {
            fixture.file("work/site/target/app.exe", 2 * 1024 * 1024);
        }
        run_json(&[
            "snapshot",
            "--json",
            "--history",
            text(&history),
            "--folder",
            text(&work),
            "--as-of",
            &as_of.to_string(),
        ]);
    }
    let report = run_json(&["trend", "--json", "--history", text(&history)]);
    let folders = report.get("folders").as_list();
    assert_eq!(folders.len(), 1);
    let followed = &folders[0];
    assert_eq!(followed.get("root").as_str(), text(&work));
    assert_eq!(followed.get("reports").as_u64(), 2);
    assert_eq!(followed.get("days_between").as_u64(), 3);
    assert_eq!(followed.get("bytes_before").as_u64(), 1500);
    assert_eq!(followed.get("bytes_after").as_u64(), 1500 + 2 * 1024 * 1024);
    assert_eq!(followed.get("change_text").as_str(), "+2.0 MB");
    let changes = followed.get("changes").as_list();
    let site = text(&fixture.path("work/site")).to_string();
    let target = text(&fixture.path("work/site/target")).to_string();
    assert_eq!(changes[0].get("change_bytes").as_u64(), 2 * 1024 * 1024);
    let paths: Vec<&str> = changes
        .iter()
        .map(|change| change.get("path").as_str())
        .collect();
    assert!(paths.contains(&site.as_str()), "{paths:?}");
    assert!(paths.contains(&target.as_str()), "{paths:?}");
    let appeared = changes
        .iter()
        .find(|change| change.get("path").as_str() == target)
        .unwrap();
    assert_eq!(appeared.get("direction").as_str(), "appeared");
    assert_eq!(appeared.get("before"), &Value::Null);
    assert_eq!(appeared.get("before_text"), &Value::Null);
    assert_eq!(appeared.get("after_text").as_str(), "2.0 MB");
    assert_eq!(followed.get("bytes_after_text").as_str(), "2.0 MB");
}

#[test]
fn trend_of_an_empty_history_says_how_to_start() {
    let fixture = Fixture::new("history-empty");
    let report = run_json(&[
        "trend",
        "--json",
        "--history",
        text(&fixture.path("nothing-here")),
    ]);
    assert_eq!(report.get("status").as_str(), "complete");
    assert_eq!(report.get("snapshots").get("files").as_u64(), 0);
    assert!(report.get("drives").as_list().is_empty());
    assert!(report.get("folders").as_list().is_empty());
    assert!(report.get("note").as_str().contains("cleandrive snapshot"));
}

#[test]
fn history_commands_refuse_bad_arguments() {
    for arguments in [
        vec!["snapshot"],
        vec!["snapshot", "--json", "--history", "a|b"],
        vec!["snapshot", "--json", "--history"],
        vec!["snapshot", "--json", "--as-of", "soon"],
        vec!["trend", "--json", "--days", "0"],
        vec!["trend", "--json", "--top", "5000"],
        vec!["schedule"],
        vec!["schedule", "--json", "--every", "hour"],
        vec!["schedule", "--json", "--at", "25:00"],
        vec!["schedule", "--json", "--at", "9:30"],
        vec!["schedule", "--json", "--day", "MON"],
        vec!["schedule", "--json", "--name", "Folder\\Task"],
        vec!["schedule", "--json", "--remove", "--at", "09:00"],
    ] {
        let run = cleandrive(&arguments);
        assert_eq!(run.status, Some(2), "{arguments:?}: {}", run.stderr);
        assert_eq!(run.stdout, "");
    }
}

fn schtasks(arguments: &[&str]) -> bool {
    Command::new("schtasks.exe")
        .args(arguments)
        .output()
        .expect("schtasks should start")
        .status
        .success()
}

/// Removes a test task if one was left behind.
struct TaskGuard(String);

impl Drop for TaskGuard {
    fn drop(&mut self) {
        if schtasks(&["/Query", "/TN", &self.0]) {
            schtasks(&["/Delete", "/TN", &self.0, "/F"]);
        }
    }
}

#[test]
fn schedule_is_a_dry_run_until_confirmed_and_removes_only_its_own_task() {
    let fixture = Fixture::new("history-schedule");
    fixture.dir("work dir");
    let name = format!("CleanDrive Test {}", process::id());
    let _guard = TaskGuard(name.clone());
    let work = fixture.path("work dir");
    let history = fixture.path("history");
    let create = [
        "schedule",
        "--json",
        "--name",
        &name,
        "--every",
        "week",
        "--day",
        "fri",
        "--at",
        "03:45",
        "--folder",
        text(&work),
        "--history",
        text(&history),
    ];

    let dry = run_json(&create);
    assert_eq!(dry.get("action").as_str(), "create");
    assert!(dry.get("dry_run").as_bool());
    assert!(!dry.get("done").as_bool());
    assert_eq!(dry.get("every").as_str(), "week");
    assert_eq!(dry.get("day").as_str(), "FRI");
    assert_eq!(dry.get("at").as_str(), "03:45");
    assert!(!dry.get("existed_before").as_bool());
    let command = dry.get("task_command").as_str();
    assert!(
        command.starts_with(r"%SystemRoot%\System32\conhost.exe --headless "),
        "{command}"
    );
    let settings = dry.get("settings");
    assert!(!settings.get("window").as_bool());
    assert!(settings.get("catches_up_after_a_missed_run").as_bool());
    assert!(command.contains(" snapshot --json "), "{command}");
    assert!(
        command.contains(&format!("--folder \"{}\"", text(&work))),
        "{command}"
    );
    assert!(
        !schtasks(&["/Query", "/TN", &name]),
        "a dry run created the task"
    );

    let mut confirmed: Vec<&str> = create.to_vec();
    confirmed.push("--confirm");
    let created = run_json(&confirmed);
    assert!(created.get("done").as_bool());
    let registered = Command::new("schtasks.exe")
        .args(["/Query", "/TN", &name, "/XML"])
        .output()
        .expect("schtasks should start");
    assert!(registered.status.success());
    let definition = String::from_utf8_lossy(&registered.stdout);
    for expected in [
        r"<Command>%SystemRoot%\System32\conhost.exe</Command>",
        "<Friday />",
        "T03:45:00</StartBoundary>",
        "<StartWhenAvailable>true</StartWhenAvailable>",
        "<LogonType>InteractiveToken</LogonType>",
        &format!("--folder \"{}\"", text(&work)),
    ] {
        assert!(
            definition.contains(expected),
            "{expected} not in {definition}"
        );
    }
    assert!(!definition.contains("HighestAvailable"), "{definition}");

    // An existing task is not replaced.
    let again = cleandrive(&confirmed);
    assert_eq!(again.status, Some(3));
    assert!(again.stderr.contains("exists"), "{}", again.stderr);

    let removal = ["schedule", "--json", "--name", &name, "--remove"];
    let dry_removal = run_json(&removal);
    assert!(dry_removal.get("dry_run").as_bool());
    assert!(dry_removal.get("existed_before").as_bool());
    assert!(
        dry_removal
            .get("task_command")
            .as_str()
            .contains("snapshot --json")
    );
    assert!(schtasks(&["/Query", "/TN", &name]));

    let mut confirmed_removal = removal.to_vec();
    confirmed_removal.push("--confirm");
    let removed = run_json(&confirmed_removal);
    assert!(removed.get("done").as_bool());
    assert!(!schtasks(&["/Query", "/TN", &name]));

    let missing = cleandrive(&confirmed_removal);
    assert_eq!(missing.status, Some(3));

    // A task that does something else is left alone.
    assert!(schtasks(&[
        "/Create",
        "/TN",
        &name,
        "/TR",
        "cmd.exe /c exit 0",
        "/SC",
        "DAILY",
        "/ST",
        "03:50",
    ]));
    let foreign = cleandrive(&confirmed_removal);
    assert_eq!(foreign.status, Some(3));
    assert!(foreign.stderr.contains("left alone"), "{}", foreign.stderr);
    assert!(schtasks(&["/Query", "/TN", &name]));
}
