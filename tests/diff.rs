//! `--save` and `diff`: a report written to a file, and two saved reports
//! compared. Generated folder trees in, files and a JSON report out.

mod support;

use std::fs;
use std::path::Path;

use support::{Fixture, Run, Value, cleandrive, parse_json};

fn text(path: &Path) -> &str {
    path.to_str().expect("a Unicode path")
}

fn tree(name: &str) -> Fixture {
    let fixture = Fixture::new(name);
    fixture.file("scanned/top.txt", 2000);
    fixture.file("scanned/a/x.bin", 3000);
    fixture.file("scanned/c/z.log", 4000);
    fixture.dir("saved");
    fixture
}

/// Runs `usage` on the scanned folder and saves the report.
fn save_usage(fixture: &Fixture, file: &str, as_of: &str) -> Run {
    cleandrive([
        "usage",
        text(&fixture.path("scanned")),
        "--json",
        "--as-of",
        as_of,
        "--save",
        text(&fixture.path(file)),
    ])
}

/// Saves a report, changes the tree, and saves a second report ten days on.
fn two_reports(fixture: &Fixture) {
    let first = save_usage(fixture, "saved/first.json", "1000000000");
    assert_eq!(first.status, Some(0), "stderr: {}", first.stderr);

    fixture.file("scanned/a/big.bin", 5000);
    fixture.file("scanned/d/new.bin", 700);
    fs::remove_dir_all(fixture.path("scanned/c")).expect("the test removes its own folder");

    let second = save_usage(fixture, "saved/second.json", "1000864000");
    assert_eq!(second.status, Some(0), "stderr: {}", second.stderr);
}

fn diff(fixture: &Fixture, older: &str, newer: &str, options: &[&str]) -> Run {
    let older = fixture.path(older);
    let newer = fixture.path(newer);
    let mut arguments = vec!["diff", text(&older), text(&newer), "--json"];
    arguments.extend(options);
    cleandrive(arguments)
}

/// Each change as `list key direction change`.
fn changes(report: &Value, root: &Path) -> Vec<String> {
    let prefix = format!("{}\\", text(root));
    report
        .get("changes")
        .as_list()
        .iter()
        .map(|change| {
            format!(
                "{} {} {} {}",
                change.get("list").as_str(),
                change
                    .get("key")
                    .as_str()
                    .strip_prefix(&prefix)
                    .unwrap_or(change.get("key").as_str()),
                change.get("direction").as_str(),
                change.get("change").as_u64()
            )
        })
        .collect()
}

#[test]
fn save_writes_the_report_to_a_new_file_and_never_replaces_one() {
    let fixture = tree("save-report");
    let scanned = fixture.path("scanned");
    let before: Vec<_> = fs::read_dir(&scanned).unwrap().flatten().collect();

    // The folder for the file is created when it is missing.
    let first = save_usage(&fixture, "saved/deep/first.json", "1000000000");

    assert_eq!(first.status, Some(0), "stderr: {}", first.stderr);
    assert_eq!(first.stderr, "");
    let saved = fs::read(fixture.path("saved/deep/first.json")).unwrap();
    // Byte for byte what went to stdout: UTF-8, no byte order mark.
    assert_eq!(saved, first.stdout.as_bytes());
    assert_eq!(parse_json(&first.stdout).get("command").as_str(), "usage");
    // Nothing was written into the scanned folder.
    let after: Vec<_> = fs::read_dir(&scanned).unwrap().flatten().collect();
    assert_eq!(before.len(), after.len());

    fixture.file("scanned/more.bin", 123);
    let again = save_usage(&fixture, "saved/deep/first.json", "1000000000");

    assert_eq!(again.status, Some(1));
    assert_eq!(again.stdout, "");
    assert!(
        again
            .stderr
            .starts_with("error: the report could not be saved: ")
    );
    assert_eq!(
        fs::read(fixture.path("saved/deep/first.json")).unwrap(),
        saved,
        "the saved report was replaced"
    );
}

#[test]
fn diff_lists_what_grew_shrank_appeared_and_disappeared() {
    let fixture = tree("diff-changes");
    two_reports(&fixture);

    let run = diff(&fixture, "saved/first.json", "saved/second.json", &[]);

    assert_eq!(run.status, Some(0), "stderr: {}", run.stderr);
    assert_eq!(run.stderr, "");
    let report = parse_json(&run.stdout);
    assert_eq!(
        report.keys(),
        [
            "schema",
            "command",
            "status",
            "compared",
            "subject",
            "top",
            "older",
            "newer",
            "days_between",
            "totals",
            "changes",
            "omitted",
            "unchanged",
            "note",
        ]
    );
    assert_eq!(report.get("command").as_str(), "diff");
    assert_eq!(report.get("status").as_str(), "complete");
    assert_eq!(report.get("compared").as_str(), "usage");
    assert_eq!(
        report.get("subject").as_str(),
        text(&fixture.path("scanned"))
    );
    assert_eq!(report.get("days_between").as_u64(), 10);
    assert_eq!(
        report.get("older").get("as_of_unix").as_u64(),
        1_000_000_000
    );

    let bytes = &report.get("totals").as_list()[0];
    assert_eq!(
        bytes.keys(),
        [
            "name",
            "before",
            "before_text",
            "after",
            "after_text",
            "change",
            "change_text",
            "direction"
        ]
    );
    assert_eq!(bytes.get("name").as_str(), "bytes");
    assert_eq!(bytes.get("before").as_u64(), 9000);
    assert_eq!(bytes.get("after").as_u64(), 10_700);
    assert_eq!(bytes.get("change").as_u64(), 1700);
    assert_eq!(bytes.get("change_text").as_str(), "+1.7 KB");
    assert_eq!(bytes.get("direction").as_str(), "grew");
    let stale = &report.get("totals").as_list()[1];
    assert_eq!(stale.get("name").as_str(), "stale_bytes");
    assert_eq!(stale.get("direction").as_str(), "same");
    assert_eq!(stale.get("change_text").as_str(), "0 B");

    // The largest movement first; equal ones by list, then by key.
    assert_eq!(
        changes(&report, &fixture.path("scanned")),
        [
            "by_category other grew 5700",
            "folders a grew 5000",
            "by_category log-or-dump disappeared 4000",
            "folders c disappeared 4000",
            "folders d appeared 700",
        ]
    );
    let gone = &report.get("changes").as_list()[3];
    assert_eq!(gone.get("before").as_u64(), 4000);
    assert_eq!(gone.get("after"), &Value::Null);
    assert_eq!(gone.get("after_text"), &Value::Null);
    assert_eq!(gone.get("change_text").as_str(), "-3.9 KB");
    // `document` holds the same 2000 bytes in both reports.
    assert_eq!(report.get("unchanged").as_u64(), 1);
    assert_eq!(report.get("omitted").get("changes").as_u64(), 0);
}

#[test]
fn top_lists_the_largest_changes_and_counts_the_rest() {
    let fixture = tree("diff-top");
    two_reports(&fixture);

    let run = diff(
        &fixture,
        "saved/first.json",
        "saved/second.json",
        &["--top", "2"],
    );

    let report = parse_json(&run.stdout);
    assert_eq!(report.get("changes").as_list().len(), 2);
    assert_eq!(report.get("omitted").get("changes").as_u64(), 3);
}

#[test]
fn a_report_that_powershell_redirected_into_a_file_is_read_too() {
    let fixture = tree("diff-utf16");
    two_reports(&fixture);
    // Windows PowerShell writes `> file` as UTF-16 with a byte order mark.
    let first = fs::read_to_string(fixture.path("saved/first.json")).unwrap();
    let mut wide = vec![0xff, 0xfe];
    wide.extend(first.encode_utf16().flat_map(u16::to_le_bytes));
    fs::write(fixture.path("saved/first-wide.json"), wide).unwrap();

    let plain = diff(&fixture, "saved/first.json", "saved/second.json", &[]);
    let from_wide = diff(&fixture, "saved/first-wide.json", "saved/second.json", &[]);

    assert_eq!(from_wide.status, Some(0), "stderr: {}", from_wide.stderr);
    assert_eq!(from_wide.stdout, plain.stdout);
}

#[test]
fn reports_of_other_commands_are_compared_by_their_own_lists() {
    let fixture = Fixture::new("diff-dev-scan");
    fixture.file("scanned/app/package.json", 30);
    fixture.file("scanned/app/node_modules/a.js", 1000);
    fixture.dir("saved");
    let scanned = fixture.path("scanned");
    let save = |file: &str, as_of: &str| {
        let run = cleandrive([
            "dev",
            "scan",
            text(&scanned),
            "--json",
            "--as-of",
            as_of,
            "--save",
            text(&fixture.path(file)),
        ]);
        assert_eq!(run.status, Some(0), "stderr: {}", run.stderr);
    };
    save("saved/one.json", "2000000000");
    fixture.file("scanned/app/node_modules/b.js", 400);
    save("saved/two.json", "2000086400");

    let run = diff(&fixture, "saved/one.json", "saved/two.json", &[]);

    let report = parse_json(&run.stdout);
    assert_eq!(report.get("compared").as_str(), "dev scan");
    assert_eq!(report.get("days_between").as_u64(), 1);
    assert_eq!(
        changes(&report, &scanned),
        [
            "by_rule node_modules grew 400",
            "targets app\\node_modules grew 400"
        ]
    );
    assert_eq!(
        report.get("totals").as_list()[0].get("name").as_str(),
        "leftover_bytes"
    );
}

#[test]
fn reports_that_do_not_belong_together_are_refused() {
    let fixture = tree("diff-refused");
    two_reports(&fixture);
    let scanned = fixture.path("scanned");
    let other = cleandrive([
        "dev",
        "scan",
        text(&scanned),
        "--json",
        "--save",
        text(&fixture.path("saved/scan.json")),
    ]);
    assert_eq!(other.status, Some(0));
    let elsewhere = cleandrive([
        "usage",
        text(&fixture.path("scanned/a")),
        "--json",
        "--save",
        text(&fixture.path("saved/elsewhere.json")),
    ]);
    assert_eq!(elsewhere.status, Some(0));
    fs::write(fixture.path("saved/notes.json"), "not a report").unwrap();
    fs::write(fixture.path("saved/other.json"), "{\"schema\":2}").unwrap();

    let refused = [
        // Another command.
        ("saved/first.json", "saved/scan.json"),
        // Another folder.
        ("saved/first.json", "saved/elsewhere.json"),
        // The newer report first.
        ("saved/second.json", "saved/first.json"),
        ("saved/first.json", "saved/notes.json"),
        ("saved/other.json", "saved/second.json"),
        ("saved/first.json", "saved/missing.json"),
        // A folder is not a report.
        ("saved", "saved/second.json"),
    ];
    for (older, newer) in refused {
        let run = diff(&fixture, older, newer, &[]);

        assert_eq!(run.status, Some(3), "{older} and {newer}");
        assert_eq!(run.stdout, "", "{older} and {newer}");
        assert!(
            run.stderr
                .starts_with("error: the reports cannot be compared: "),
            "{older} and {newer}: {}",
            run.stderr
        );
        assert!(
            !run.stderr.contains("saved"),
            "an argument was echoed: {}",
            run.stderr
        );
    }
}

#[test]
fn invalid_arguments_are_refused_with_empty_stdout() {
    let fixture = tree("diff-arguments");
    let scanned = fixture.path("scanned");
    let root = text(&scanned);
    let refused: [&[&str]; 9] = [
        &["diff", "--json"],
        &["diff", "a.json", "--json"],
        &["diff", "a.json", "b.json", "c.json", "--json"],
        &["diff", "a.json", "b.json"],
        &["diff", "a.json", "b.json", "--json", "--stale-days", "3"],
        // `diff` writes no file.
        &["diff", "a.json", "b.json", "--json", "--save", "c.json"],
        &["usage", root, "--json", "--save"],
        &[
            "usage", root, "--json", "--save", "a.json", "--save", "b.json",
        ],
        &["volumes", "--json", "--save", "a.json"],
    ];

    for arguments in refused {
        let run = cleandrive(arguments);

        assert_eq!(run.status, Some(2), "arguments: {arguments:?}");
        assert_eq!(run.stdout, "", "arguments: {arguments:?}");
        assert!(!run.stderr.is_empty(), "arguments: {arguments:?}");
    }
    assert!(!Path::new("a.json").exists());
}
