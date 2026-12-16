//! `apply` and `restore`: approved plan items moved out of the way and put
//! back. Generated folder trees only. Every move goes into a holding folder
//! inside the fixture, except one test that uses the Recycle Bin of the
//! fixture's own volume and takes its folder out again.

mod support;

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use support::{Fixture, Run, Value, cleandrive, parse_json};

fn text(path: &Path) -> &str {
    path.to_str().expect("a Unicode path")
}

/// An idle project with two tier 1 leftovers, and an active one.
fn workspace(name: &str) -> Fixture {
    let fixture = Fixture::new(name);
    fixture.dir("scanned/shop/.git");
    fixture.file("scanned/shop/package.json", 30);
    fixture.file("scanned/shop/src/index.js", 1000);
    fixture.file("scanned/shop/node_modules/a/index.js", 5000);
    fixture.file("scanned/shop/node_modules/b/index.js", 700);
    fixture.file("scanned/shop/dist/bundle.js", 800);
    fixture.dir("scanned/site/.git");
    fixture.file("scanned/site/package.json", 30);
    fixture.file("scanned/site/node_modules/c/index.js", 3000);
    fixture.age_all(100);
    fixture.age("scanned/site/package.json", 1);
    fixture.dir("holding");
    fixture
}

/// Saves a plan of the scanned folder and returns its id.
fn save_plan(fixture: &Fixture) -> String {
    let run = cleandrive([
        "plan",
        text(&fixture.path("scanned")),
        "--json",
        "--save",
        text(&fixture.path("plan.json")),
    ]);
    assert_eq!(run.status, Some(0), "stderr: {}", run.stderr);
    parse_json(&run.stdout).get("plan_id").as_str().to_string()
}

fn apply(fixture: &Fixture, plan_id: &str, items: &str, extra: &[&str]) -> Run {
    let plan = fixture.path("plan.json");
    let holding = fixture.path("holding");
    let log = fixture.path("log/removals.jsonl");
    let mut arguments = vec![
        "apply",
        text(&plan),
        "--plan-id",
        plan_id,
        "--items",
        items,
        "--json",
        "--holding",
        text(&holding),
        "--log",
        text(&log),
    ];
    arguments.extend(extra);
    cleandrive(arguments)
}

fn restore(fixture: &Fixture, entry: &str, confirm: bool) -> Run {
    let log = fixture.path("log/removals.jsonl");
    let mut arguments = vec!["restore", "--entry", entry, "--json", "--log", text(&log)];
    if confirm {
        arguments.push("--confirm");
    }
    cleandrive(arguments)
}

fn report(run: &Run) -> Value {
    assert_eq!(run.status, Some(0), "stderr: {}", run.stderr);
    assert_eq!(run.stderr, "");
    parse_json(&run.stdout)
}

/// Each item as `number result reason`.
fn results(report: &Value) -> Vec<String> {
    report
        .get("items")
        .as_list()
        .iter()
        .map(|item| {
            let reason = match item.get("reason") {
                Value::Text(reason) => reason.as_str(),
                _ => "-",
            };
            format!(
                "{} {} {}",
                item.get("number").as_u64(),
                item.get("result").as_str(),
                reason
            )
        })
        .collect()
}

#[test]
fn without_confirm_nothing_moves() {
    let fixture = workspace("apply-dry-run");
    let id = save_plan(&fixture);
    let before = fixture.snapshot();

    let report = report(&apply(&fixture, &id, "1,2", &[]));

    assert_eq!(report.get("command").as_str(), "apply");
    assert_eq!(report.get("mode").as_str(), "dry-run");
    assert!(!report.get("confirmed").as_bool());
    assert_eq!(report.get("log"), &Value::Null);
    assert_eq!(results(&report), ["1 would-move -", "2 would-move -"]);
    assert_eq!(report.get("totals").get("would_move").as_u64(), 2);
    assert_eq!(report.get("totals").get("bytes").as_u64(), 6500);
    assert!(report.get("next").as_str().contains("Nothing was moved"));
    assert_eq!(fixture.snapshot(), before, "a dry run changed the tree");
}

#[test]
fn confirmed_items_move_to_the_holding_folder_and_come_back() {
    let fixture = workspace("apply-holding");
    let id = save_plan(&fixture);

    // Only item 1, `shop/node_modules`, is approved.
    let moved = report(&apply(&fixture, &id[..12], "1", &["--confirm"]));

    assert_eq!(moved.get("mode").as_str(), "holding");
    assert_eq!(results(&moved), ["1 moved -"]);
    assert!(!fixture.path("scanned/shop/node_modules").exists());
    assert!(fixture.path("holding/1-node_modules/a/index.js").is_file());
    // What was not approved stays.
    assert!(fixture.path("scanned/shop/dist/bundle.js").is_file());
    let item = &moved.get("items").as_list()[0];
    assert_eq!(item.get("log_entry").as_u64(), 1);
    assert_eq!(
        item.get("moved_to").as_str(),
        text(&fixture.path("holding/1-node_modules"))
    );
    let log = fs::read_to_string(fixture.path("log/removals.jsonl")).unwrap();
    assert_eq!(log.lines().count(), 1);
    let entry = parse_json(log.lines().next().unwrap());
    assert_eq!(entry.get("action").as_str(), "moved");
    assert_eq!(entry.get("size").as_u64(), 5700);

    // A second run finds nothing to move at the old path.
    let again = report(&apply(&fixture, &id, "1", &["--confirm"]));
    assert_eq!(results(&again), ["1 skipped not-found"]);

    let checked = report(&restore(&fixture, "1", false));
    assert_eq!(checked.get("result").as_str(), "would-restore");
    assert!(!fixture.path("scanned/shop/node_modules").exists());

    let restored = report(&restore(&fixture, "1", true));
    assert_eq!(restored.get("result").as_str(), "restored");
    assert!(
        fixture
            .path("scanned/shop/node_modules/a/index.js")
            .is_file()
    );
    assert!(!fixture.path("holding/1-node_modules").exists());

    // Restoring twice is refused.
    let twice = restore(&fixture, "1", true);
    assert_eq!(twice.status, Some(3));
    assert!(twice.stderr.contains("already restored"));
}

#[test]
fn a_folder_that_changed_after_the_plan_is_skipped() {
    let fixture = workspace("apply-changed");
    let id = save_plan(&fixture);
    // Item 1 got a new file, item 2 was replaced by a new folder with the
    // same content.
    fixture.file("scanned/shop/node_modules/a/new.js", 10);
    fixture.age("scanned/shop/node_modules/a/new.js", 100);
    let bundle = fs::read(fixture.path("scanned/shop/dist/bundle.js")).unwrap();
    fs::remove_dir_all(fixture.path("scanned/shop/dist")).unwrap();
    fixture.file_with("scanned/shop/dist/bundle.js", &bundle);
    fixture.age("scanned/shop/dist/bundle.js", 100);
    let before = fixture.snapshot();

    let report = report(&apply(&fixture, &id, "1-2", &["--confirm"]));

    assert_eq!(report.get("status").as_str(), "partial");
    assert_eq!(
        results(&report),
        ["1 skipped changed", "2 skipped replaced"]
    );
    assert_eq!(fixture.snapshot(), before, "a changed folder was moved");
    assert!(!fixture.path("log/removals.jsonl").exists());
}

#[test]
fn a_folder_a_program_is_using_is_skipped_and_the_program_named() {
    let fixture = workspace("apply-in-use");
    let id = save_plan(&fixture);
    // This test process holds a file of item 1 open.
    let held = File::open(fixture.path("scanned/shop/node_modules/a/index.js")).unwrap();

    let report = report(&apply(&fixture, &id, "1", &["--confirm"]));

    assert_eq!(results(&report), ["1 skipped in-use"]);
    let holders = report.get("items").as_list()[0].get("in_use_by").as_list();
    assert!(
        holders
            .iter()
            .any(|holder| holder.get("process_id").as_u64() == u64::from(std::process::id())),
        "the holding process was not named: {holders:?}"
    );
    assert!(
        fixture
            .path("scanned/shop/node_modules/a/index.js")
            .is_file()
    );
    drop(held);
}

#[test]
fn items_outside_the_allowed_folders_are_skipped() {
    let fixture = workspace("apply-within");
    let id = save_plan(&fixture);
    let site = fixture.path("scanned/site");

    let report = report(&apply(
        &fixture,
        &id,
        "1,2",
        &["--confirm", "--within", text(&site)],
    ));

    assert_eq!(
        results(&report),
        ["1 skipped outside-allowed", "2 skipped outside-allowed"]
    );
    assert!(fixture.path("scanned/shop/node_modules").exists());
}

#[test]
fn a_plan_that_does_not_match_is_refused_and_nothing_moves() {
    let fixture = workspace("apply-refused");
    let id = save_plan(&fixture);
    let plan_text = fs::read_to_string(fixture.path("plan.json")).unwrap();
    // An edited plan: one size changed.
    fs::write(
        fixture.path("edited.json"),
        plan_text.replacen("\"size\":5700", "\"size\":5701", 1),
    )
    .unwrap();
    let before = fixture.snapshot();

    let wrong_id = apply(&fixture, "0123456789ab", "1", &["--confirm"]);
    let unknown_item = apply(&fixture, &id, "9", &["--confirm"]);
    let edited = cleandrive([
        "apply",
        text(&fixture.path("edited.json")),
        "--plan-id",
        &id,
        "--items",
        "1",
        "--json",
        "--confirm",
    ]);

    for run in [&wrong_id, &unknown_item, &edited] {
        assert_eq!(run.status, Some(3), "stderr: {}", run.stderr);
        assert_eq!(run.stdout, "");
        assert!(
            run.stderr.starts_with("error: nothing was moved: "),
            "{}",
            run.stderr
        );
    }
    assert!(edited.stderr.contains("changed after it was made"));
    assert_eq!(fixture.snapshot(), before);
}

#[test]
fn the_recycle_bin_of_the_volume_receives_the_folder_and_gives_it_back() {
    let fixture = workspace("apply-recycle-bin");
    let id = save_plan(&fixture);
    let log = fixture.path("log/removals.jsonl");
    let original = fixture.path("scanned/shop/dist");

    let run = cleandrive([
        "apply",
        text(&fixture.path("plan.json")),
        "--plan-id",
        &id,
        "--items",
        "2",
        "--json",
        "--confirm",
        "--log",
        text(&log),
    ]);
    let moved = report(&run);
    if results(&moved) == ["2 skipped no-recycle-bin"] {
        // This volume has no Recycle Bin for the user running the tests.
        return;
    }

    assert_eq!(moved.get("mode").as_str(), "recycle-bin");
    assert_eq!(results(&moved), ["2 moved -"]);
    let target = PathBuf::from(moved.get("items").as_list()[0].get("moved_to").as_str());
    assert!(!original.exists());
    assert!(target.join("bundle.js").is_file());
    let name = target.file_name().unwrap().to_str().unwrap().to_string();
    assert!(name.starts_with("$R") && name.len() == 8, "{name}");
    // The record Explorer reads beside it names the original path.
    let info = target.with_file_name(name.replacen("$R", "$I", 1));
    let bytes = fs::read(&info).unwrap();
    assert_eq!(&bytes[0..8], &2_u64.to_le_bytes());
    assert_eq!(&bytes[8..16], &800_u64.to_le_bytes());
    let units: Vec<u16> = bytes[28..]
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    assert_eq!(
        String::from_utf16(&units).unwrap().trim_end_matches('\0'),
        text(&original)
    );

    let restored = report(&restore(&fixture, "1", true));
    assert_eq!(restored.get("result").as_str(), "restored");
    assert!(original.join("bundle.js").is_file());
    assert!(!target.exists());
    assert!(!info.exists());
}

#[test]
fn invalid_arguments_are_refused_with_empty_stdout() {
    let refused: [&[&str]; 9] = [
        &["apply"],
        &["apply", "plan.json", "--items", "1", "--json"],
        &["apply", "plan.json", "--plan-id", "0123456789ab", "--json"],
        &[
            "apply",
            "plan.json",
            "--plan-id",
            "0123456789ab",
            "--items",
            "1",
        ],
        &[
            "apply",
            "plan.json",
            "--plan-id",
            "short",
            "--items",
            "1",
            "--json",
        ],
        &[
            "apply",
            "plan.json",
            "--plan-id",
            "0123456789ab",
            "--items",
            "0",
            "--json",
        ],
        &[
            "apply",
            "plan.json",
            "--plan-id",
            "0123456789ab",
            "--items",
            "3-1",
            "--json",
        ],
        &["restore", "--json"],
        &["restore", "--entry", "0", "--json"],
    ];

    for arguments in refused {
        let run = cleandrive(arguments);

        assert_eq!(run.status, Some(2), "arguments: {arguments:?}");
        assert_eq!(run.stdout, "", "arguments: {arguments:?}");
    }
}
