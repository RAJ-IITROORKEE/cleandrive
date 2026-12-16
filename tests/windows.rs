//! `windows`: what Windows keeps on the system drive. A generated folder is
//! mapped as a drive letter and named as the system drive, so no real
//! system location is read except the Recycle Bins of the fixed drives.

mod support;

use std::path::Path;

use support::{Fixture, Value, cleandrive, cleandrive_with_environment, parse_json};

fn item<'a>(report: &'a Value, id: &str) -> &'a Value {
    report
        .get("items")
        .as_list()
        .iter()
        .find(|row| row.get("id").as_str() == id)
        .unwrap_or_else(|| panic!("no item {id}"))
}

#[test]
fn it_measures_what_windows_keeps_and_names_the_tool_that_clears_it() {
    let fixture = Fixture::new("windows-space");
    fixture.file("pagefile.sys", 8192);
    fixture.file("swapfile.sys", 1024);
    fixture.file("Windows.old/Windows/System32/a.dll", 3000);
    fixture.file("Windows.old/Users/old/b.txt", 2000);
    fixture.file("Windows/SoftwareDistribution/Download/kb1/update.cab", 5000);
    fixture.file("Windows/Installer/123.msi", 7000);
    fixture.file("Windows/Minidump/0101.dmp", 600);
    fixture.dir("Windows/WinSxS/amd64_component");
    fixture.file(
        "ProgramData/Microsoft/Windows/WER/ReportArchive/r1/report.wer",
        400,
    );
    fixture.file("local/CrashDumps/app.exe.123.dmp", 900);
    fixture.file("local/Microsoft/Windows/Explorer/thumbcache_256.db", 1500);
    fixture.file("temp/fresh.tmp", 100);
    fixture.file("temp/old/stale.tmp", 300);
    fixture.age("temp/old/stale.tmp", 30);
    let drive = fixture.as_drive();
    let root = drive.root();
    let system_drive = root.to_str().unwrap().trim_end_matches('\\').to_string();
    let system_root = drive.path("Windows");

    let run = cleandrive_with_environment(
        ["windows", "--json"],
        &[
            ("SystemDrive", Path::new(&system_drive)),
            ("SystemRoot", &system_root),
            ("ProgramData", &drive.path("ProgramData")),
            ("LOCALAPPDATA", &drive.path("local")),
            ("TEMP", &drive.path("temp")),
        ],
        &[],
    );
    assert_eq!(run.status, Some(0), "stderr: {}", run.stderr);
    let report = parse_json(&run.stdout);
    assert_eq!(report.get("command").as_str(), "windows");
    assert_eq!(report.get("system_drive").as_str(), root.to_str().unwrap());

    let sizes = [
        ("page_file", 8192),
        ("swap_file", 1024),
        ("windows_old", 5000),
        ("update_cache", 5000),
        ("installer_cache", 7000),
        ("minidumps", 600),
        ("error_reports", 400),
        ("crash_dumps", 900),
        ("thumbnail_cache", 1500),
        ("user_temp", 400),
    ];
    for (id, bytes) in sizes {
        let row = item(&report, id);
        assert!(row.get("present").as_bool(), "{id}");
        assert_eq!(row.get("bytes").as_u64(), bytes, "{id}");
        assert_eq!(row.get("measured").as_str(), "complete", "{id}");
        assert!(!row.get("clear_with").as_str().is_empty(), "{id}");
    }
    assert_eq!(item(&report, "user_temp").get("old_bytes").as_u64(), 300);
    assert_eq!(item(&report, "windows_old").get("files").as_u64(), 2);

    // Absent things are absent, with a size of zero.
    for id in ["hibernation_file", "memory_dump", "delivery_optimization"] {
        let row = item(&report, id);
        assert!(!row.get("present").as_bool(), "{id}");
        assert_eq!(row.get("bytes").as_u64(), 0, "{id}");
    }

    // The component store is never added up, and restore points need
    // administrator rights.
    let store = item(&report, "component_store");
    assert!(store.get("present").as_bool());
    assert_eq!(store.get("measured").as_str(), "not_measured");
    assert_eq!(store.get("bytes"), &Value::Null);
    assert_eq!(
        item(&report, "restore_points").get("measured").as_str(),
        "not_measured"
    );

    // Only the Recycle Bins and crash dumps are the user's to clear by hand.
    let by_hand: Vec<&str> = report
        .get("items")
        .as_list()
        .iter()
        .filter(|row| !row.get("never_by_hand").as_bool())
        .map(|row| row.get("id").as_str())
        .collect();
    assert!(
        by_hand
            .iter()
            .all(|id| matches!(*id, "recycle_bin" | "crash_dumps")),
        "{by_hand:?}"
    );
    assert!(by_hand.contains(&"crash_dumps"));
    assert!(
        item(&report, "installer_cache")
            .get("never_by_hand")
            .as_bool()
    );

    // Every fixed drive has a Recycle Bin row.
    let bins = report
        .get("items")
        .as_list()
        .iter()
        .filter(|row| row.get("id").as_str() == "recycle_bin")
        .count();
    assert!(bins >= 1);
    let totals = report.get("totals");
    assert!(totals.get("measured_bytes").as_u64() >= 5000 + 8192);
    assert!(
        report
            .get("note")
            .as_str()
            .contains("never by deleting its files")
    );

    // The fixture is unchanged.
    assert!(fixture.path("pagefile.sys").exists());
    assert!(fixture.path("temp/old/stale.tmp").exists());
}

#[test]
fn it_takes_no_folder() {
    let run = cleandrive(["windows", "--json", "C:/"]);
    assert_eq!(run.status, Some(2));
    let run = cleandrive(["windows"]);
    assert_eq!(run.status, Some(2));
}
