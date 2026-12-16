//! `guard`: free space as an exit status a hook can act on.

mod support;

use std::fs;
use std::path::Path;

use support::{Fixture, Value, cleandrive, cleandrive_in, parse_json};

const GIB: u64 = 1024 * 1024 * 1024;

/// The drive letter the fixtures live on, such as `D`.
fn fixture_drive(fixture: &Fixture) -> String {
    fixture.root().to_str().unwrap()[..1].to_string()
}

fn guard_json(arguments: &[&str], expected_status: i32) -> Value {
    let mut words = vec!["guard", "--json"];
    words.extend_from_slice(arguments);
    let run = cleandrive(&words);
    assert_eq!(run.status, Some(expected_status), "stderr: {}", run.stderr);
    assert_eq!(run.stderr, "");
    parse_json(&run.stdout)
}

#[test]
fn enough_space_exits_zero_and_low_space_exits_four_with_the_report() {
    let fixture = Fixture::new("guard-basic");
    let drive = fixture_drive(&fixture);
    let empty_history = fixture.path("history");

    let fine = guard_json(
        &[
            "--drive",
            &drive,
            "--min-free-gb",
            "0",
            "--history",
            empty_history.to_str().unwrap(),
        ],
        0,
    );
    assert_eq!(fine.get("command").as_str(), "guard");
    assert!(fine.get("ok").as_bool());
    assert_eq!(fine.get("message"), &Value::Null);
    let row = &fine.get("drives").as_list()[0];
    assert_eq!(row.get("root").as_str(), format!("{drive}:\\"));
    assert_eq!(row.get("required_bytes").as_u64(), 0);
    assert_eq!(row.get("snapshots_used").as_u64(), 1);
    assert_eq!(row.get("outlook").as_str(), "too_little_history");

    let low = guard_json(&["--drive", &drive, "--min-free-gb", "1000000"], 4);
    assert!(!low.get("ok").as_bool());
    let row = &low.get("drives").as_list()[0];
    assert!(!row.get("ok").as_bool());
    assert_eq!(row.get("required_bytes").as_u64(), 1_000_000 * GIB);
    assert!(row.get("short_by_bytes").as_u64() > 0);
    let message = low.get("message").as_str();
    assert!(
        message.starts_with(&format!("Low disk space: {drive}:\\ has ")),
        "{message}"
    );
    assert!(message.contains("never delete anything"), "{message}");

    // A path names its drive; the larger of two thresholds applies.
    let by_path = guard_json(
        &[
            "--drive",
            fixture.root().to_str().unwrap(),
            "--min-free-gb",
            "1",
            "--min-free-percent",
            "99",
        ],
        4,
    );
    let row = &by_path.get("drives").as_list()[0];
    let total = row.get("total_bytes").as_u64();
    assert_eq!(row.get("required_bytes").as_u64(), total * 99 / 100);
}

#[test]
fn the_default_threshold_is_the_low_space_point_of_volumes() {
    let fixture = Fixture::new("guard-default");
    let drive = fixture_drive(&fixture);
    let report = guard_json(&["--drive", &format!("{drive}:")], 0)
        .get("drives")
        .as_list()[0]
        .clone();
    let total = report.get("total_bytes").as_u64();
    assert_eq!(
        report.get("required_bytes").as_u64(),
        (5 * GIB).max(total / 20)
    );
}

#[test]
fn the_current_folder_names_the_default_drive_and_unused_letters_are_unknown() {
    let fixture = Fixture::new("guard-current");
    let drive = fixture_drive(&fixture);
    let run = cleandrive_in(
        fixture.root(),
        ["guard", "--json", "--min-free-gb", "0", "--drive", "Q:\\"],
    );
    // Q may or may not be in use; either way it is listed after nothing
    // else, because --drive replaces the default.
    let report = parse_json(&run.stdout);
    let roots: Vec<&str> = report
        .get("drives")
        .as_list()
        .iter()
        .map(|row| row.get("root").as_str())
        .collect();
    assert_eq!(roots, ["Q:\\"]);

    let run = cleandrive_in(fixture.root(), ["guard", "--json", "--min-free-gb", "0"]);
    assert_eq!(run.status, Some(0), "{}", run.stderr);
    let report = parse_json(&run.stdout);
    assert_eq!(
        report.get("drives").as_list()[0].get("root").as_str(),
        format!("{drive}:\\")
    );
}

#[test]
fn hooks_print_one_line_and_block_with_exit_two() {
    let fixture = Fixture::new("guard-hooks");
    let drive = fixture_drive(&fixture);

    let warn = cleandrive([
        "guard",
        "--hook",
        "warn",
        "--drive",
        &drive,
        "--min-free-gb",
        "1000000",
    ]);
    assert_eq!(warn.status, Some(0));
    assert_eq!(warn.stderr, "");
    assert!(
        warn.stdout.starts_with("Low disk space: "),
        "{}",
        warn.stdout
    );
    assert_eq!(warn.stdout.lines().count(), 1);

    let quiet = cleandrive([
        "guard",
        "--hook",
        "warn",
        "--drive",
        &drive,
        "--min-free-gb",
        "0",
    ]);
    assert_eq!(quiet.status, Some(0));
    assert_eq!(quiet.stdout, "");
    assert_eq!(quiet.stderr, "");

    let block = cleandrive([
        "guard",
        "--hook",
        "block",
        "--drive",
        &drive,
        "--min-free-gb",
        "1000000",
    ]);
    assert_eq!(block.status, Some(2));
    assert_eq!(block.stdout, "");
    assert!(
        block.stderr.starts_with("Low disk space: "),
        "{}",
        block.stderr
    );

    let pass = cleandrive([
        "guard",
        "--hook",
        "block",
        "--drive",
        &drive,
        "--min-free-gb",
        "0",
    ]);
    assert_eq!(pass.status, Some(0));
    assert_eq!(pass.stdout, "");
    assert_eq!(pass.stderr, "");

    // A mistake in a hook's command exits 1, which never blocks a tool.
    for mistake in [
        vec!["guard", "--hook", "block", "--min-free-gb", "lots"],
        vec!["guard", "--hook", "block", "--drive", "\\\\server\\share"],
        vec!["guard", "--hook", "sometimes"],
        vec!["guard", "--hook", "block", "--json"],
    ] {
        let run = cleandrive(&mistake);
        assert_eq!(run.status, Some(1), "{mistake:?}: {}", run.stderr);
        assert!(
            run.stderr.starts_with("cleandrive guard: "),
            "{}",
            run.stderr
        );
    }
    for mistake in [
        vec!["guard"],
        vec!["guard", "--json", "--min-free-percent", "100"],
        vec!["guard", "--json", "--drive", "\\\\server\\share"],
    ] {
        let run = cleandrive(&mistake);
        assert_eq!(run.status, Some(2), "{mistake:?}: {}", run.stderr);
    }
}

/// Writes a volumes snapshot for one drive.
fn snapshot(history: &Path, as_of: u64, root: &str, total: u64, available: u64) {
    fs::create_dir_all(history).unwrap();
    fs::write(
        history.join(format!("volumes-{as_of}.json")),
        format!(
            "{{\"schema\":1,\"command\":\"snapshot volumes\",\"as_of_unix\":{as_of},\"volumes\":[{{\"root\":\"{}\",\"label\":null,\"total_bytes\":{total},\"free_bytes\":{available},\"available_bytes\":{available}}}]}}\n",
            root.replace('\\', "\\\\")
        ),
    )
    .unwrap();
}

#[test]
fn the_history_gives_the_rate_and_an_early_warning() {
    let fixture = Fixture::new("guard-history");
    let drive = fixture_drive(&fixture);
    let root = format!("{drive}:\\");
    let history = fixture.path("history");

    // Read the drive now, then pretend it held much more free space a few
    // days ago: at that rate it runs low in about three and a half days.
    let now = guard_json(&["--drive", &drive, "--min-free-gb", "0"], 0);
    let row = &now.get("drives").as_list()[0];
    let total = row.get("total_bytes").as_u64();
    let available = row.get("available_bytes").as_u64();
    let low_mark = (5 * GIB).max(total / 20);
    assert!(
        available > low_mark + 7 * GIB,
        "the test needs some free space"
    );
    let per_day = (available - low_mark) * 2 / 7;
    let today = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    for days_ago in [10_u64, 5] {
        snapshot(
            &history,
            today - days_ago * 86_400,
            &root,
            total,
            available + days_ago * per_day,
        );
    }

    let report = guard_json(
        &["--drive", &drive, "--history", history.to_str().unwrap()],
        0,
    );
    let row = &report.get("drives").as_list()[0];
    assert_eq!(row.get("snapshots_used").as_u64(), 3);
    assert_eq!(row.get("outlook").as_str(), "filling");
    let days = row.get("days_until_low").as_u64();
    assert!((3..=4).contains(&days), "days_until_low {days}");
    assert!(row.get("per_day_text").as_str().starts_with('-'));
    let warning = report.get("warning").as_str();
    assert!(warning.starts_with("Disk space warning: "), "{warning}");
    assert!(warning.contains("runs low in about"), "{warning}");

    let hook = cleandrive([
        "guard",
        "--hook",
        "warn",
        "--drive",
        &drive,
        "--history",
        history.to_str().unwrap(),
    ]);
    assert_eq!(hook.status, Some(0));
    assert!(
        hook.stdout.starts_with("Disk space warning: "),
        "{}",
        hook.stdout
    );

    // A warning never blocks.
    let block = cleandrive([
        "guard",
        "--hook",
        "block",
        "--drive",
        &drive,
        "--history",
        history.to_str().unwrap(),
    ]);
    assert_eq!(block.status, Some(0));
    assert_eq!(block.stderr, "");

    // --warn-days 0 turns the warning off.
    let calm = guard_json(
        &[
            "--drive",
            &drive,
            "--history",
            history.to_str().unwrap(),
            "--warn-days",
            "0",
        ],
        0,
    );
    assert_eq!(calm.get("warning"), &Value::Null);
}
