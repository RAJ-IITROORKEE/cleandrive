//! `compress`: Windows' own file compression of a generated folder, estimated,
//! applied and undone. The fixture lives on the test machine's NTFS drive.

mod support;

use std::fs::{self, File};
use std::path::Path;
use std::process::Command;

use support::{Fixture, Value, cleandrive, parse_json};

fn text(path: &Path) -> &str {
    path.to_str().expect("a Unicode path")
}

/// Compressible code, incompressible noise, a photo and tiny files.
fn workspace(name: &str) -> Fixture {
    let fixture = Fixture::new(name);
    let code = "function add(a, b) { return a + b; }\n// padding that repeats\n".repeat(2000);
    for index in 0..6 {
        fixture.file_with(
            &format!("app/lib/module{index}.js"),
            format!("{code}{index}").as_bytes(),
        );
    }
    fixture.file_with(
        "app/data/table.json",
        "{\"key\": \"value\", \"n\": 1},\n"
            .repeat(20_000)
            .as_bytes(),
    );
    let mut state = 0x2545_F491_u32;
    let noise: Vec<u8> = (0..200_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()[0]
        })
        .collect();
    fixture.file_with("app/assets/noise.bin", &noise);
    fixture.file_with("app/assets/photo.jpg", &noise[..50_000]);
    for index in 0..10 {
        fixture.file_with(&format!("app/lib/tiny{index}.js"), b"x = 1;\n");
    }
    fixture.age_all(60);
    fixture
}

fn compress(fixture: &Fixture, extra: &[&str]) -> Value {
    let app = fixture.path("app");
    let log = fixture.path("log/compressions.jsonl");
    let mut arguments = vec!["compress", text(&app), "--json", "--log", text(&log)];
    arguments.extend_from_slice(extra);
    let run = cleandrive(&arguments);
    assert_eq!(run.status, Some(0), "stderr: {}", run.stderr);
    assert_eq!(run.stderr, "");
    parse_json(&run.stdout)
}

/// The fixture's snapshot without the log the test asked for.
fn tree(fixture: &Fixture) -> Vec<String> {
    fixture
        .snapshot()
        .into_iter()
        .filter(|row| row.starts_with("app"))
        .collect()
}

fn contents(fixture: &Fixture) -> Vec<(String, Vec<u8>)> {
    let mut all = Vec::new();
    let mut pending = vec![fixture.path("app")];
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                pending.push(entry.path());
            } else {
                all.push((
                    entry.path().display().to_string(),
                    fs::read(entry.path()).unwrap(),
                ));
            }
        }
    }
    all.sort();
    all
}

#[test]
fn the_estimate_counts_what_can_shrink_and_changes_nothing() {
    let fixture = workspace("compress-estimate");
    let before = fixture.snapshot();

    let report = compress(&fixture, &[]);
    assert_eq!(report.get("command").as_str(), "compress");
    assert_eq!(report.get("mode").as_str(), "estimate");
    assert_eq!(report.get("status").as_str(), "complete");
    assert_eq!(report.get("file_system").as_str(), "NTFS");
    let files = report.get("files");
    assert_eq!(files.get("all").as_u64(), 19);
    assert_eq!(files.get("candidates").as_u64(), 8);
    assert_eq!(files.get("too_small").as_u64(), 10);
    assert_eq!(files.get("compressed_formats").as_u64(), 1);
    assert_eq!(files.get("already_compressed").as_u64(), 0);
    let estimate = report.get("estimate");
    let now = estimate.get("takes_now").as_u64();
    let saving = estimate.get("saving").as_u64();
    assert!(saving > now / 2, "saving {saving} of {now}");
    assert!(saving < now);
    assert!(report.get("idle_days").as_u64() >= 59);
    let extensions: Vec<&str> = report
        .get("by_extension")
        .as_list()
        .iter()
        .map(|row| row.get("extension").as_str())
        .collect();
    assert!(extensions.contains(&"js"), "{extensions:?}");
    assert_eq!(report.get("log"), &Value::Null);

    assert_eq!(fixture.snapshot(), before);
    assert!(!fixture.path("log").exists());
}

#[test]
fn apply_compresses_in_place_and_undo_puts_it_back() {
    let fixture = workspace("compress-apply");
    let original = contents(&fixture);
    let before = tree(&fixture);

    // Without --confirm nothing changes.
    let dry = compress(&fixture, &["--apply"]);
    assert!(dry.get("dry_run").as_bool());
    assert!(!dry.get("result").get("done").as_bool());
    assert_eq!(dry.get("result").get("planned_files").as_u64(), 8);
    assert_eq!(tree(&fixture), before);

    // One file is held open for writing, one is read-only.
    let readonly = fixture.path("app/lib/module5.js");
    let mut permissions = fs::metadata(&readonly).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&readonly, permissions.clone()).unwrap();
    let held = File::options()
        .write(true)
        .open(fixture.path("app/lib/module4.js"))
        .unwrap();

    let applied = compress(&fixture, &["--apply", "--confirm"]);
    drop(held);
    let result = applied.get("result");
    assert!(result.get("done").as_bool());
    assert_eq!(result.get("in_use").as_u64(), 1, "{result:?}");
    assert_eq!(result.get("not_beneficial").as_u64(), 1, "{result:?}");
    assert_eq!(result.get("files").as_u64(), 6, "{result:?}");
    assert!(result.get("takes_after").as_u64() * 4 < result.get("takes_before").as_u64());
    assert_eq!(applied.get("status").as_str(), "complete");

    // Same files, same bytes, same times: only how they are stored changed.
    assert_eq!(contents(&fixture), original);
    assert_eq!(tree(&fixture), before);
    let again = compress(&fixture, &[]);
    assert_eq!(again.get("files").get("already_compressed").as_u64(), 6);
    assert_eq!(again.get("files").get("candidates").as_u64(), 2);
    let log = fs::read_to_string(fixture.path("log/compressions.jsonl")).unwrap();
    assert_eq!(log.lines().count(), 1);
    assert!(log.contains("\"action\":\"compress\""), "{log}");

    // A scan still counts every file at its full length.
    let usage = cleandrive(["usage", text(&fixture.path("app")), "--json"]);
    let totals = parse_json(&usage.stdout).get("totals").clone();
    assert_eq!(totals.get("files").as_u64(), 19);

    let undone = compress(&fixture, &["--undo", "--confirm"]);
    assert_eq!(undone.get("result").get("files").as_u64(), 6);
    let after = compress(&fixture, &[]);
    assert_eq!(after.get("files").get("already_compressed").as_u64(), 0);
    assert_eq!(contents(&fixture), original);
    assert_eq!(tree(&fixture), before);

    // Clear the read-only attribute again, so the fixture can be removed.
    let attributes = Command::new("attrib")
        .args(["-R", text(&readonly)])
        .status()
        .unwrap();
    assert!(attributes.success());
}

#[test]
fn compress_refuses_what_it_should_not_touch() {
    let fixture = workspace("compress-refuse");
    let app = fixture.path("app");
    for (arguments, status) in [
        (vec!["compress", text(&app)], 2),
        (vec!["compress", text(&app), "--json", "--confirm"], 2),
        (
            vec!["compress", text(&app), "--json", "--apply", "--undo"],
            2,
        ),
        (
            vec!["compress", text(&app), "--json", "--algorithm", "zip"],
            2,
        ),
        (vec!["compress", "--json"], 2),
        (
            vec!["compress", "C:/Windows", "--json", "--apply", "--confirm"],
            3,
        ),
    ] {
        let run = cleandrive(&arguments);
        assert_eq!(run.status, Some(status), "{arguments:?}: {}", run.stderr);
        assert_eq!(run.stdout, "");
    }
}
