//! Scanning from a drive root, and the locations that are never searched.
//!
//! No real drive is scanned. `subst` maps a spare drive letter onto a
//! generated folder, which gives a drive root whose whole content is known.

mod support;

use std::ffi::OsStr;

use support::{
    Fixture, cleandrive, dev_scan, lock_drive_letters, target_sizes, unused_drive_letter,
};

/// A generated tree laid out like a Windows system drive.
fn system_drive(name: &str) -> Fixture {
    let fixture = Fixture::new(name);
    fixture.file("Windows/System32/node_modules/a.js", 11);
    fixture.file("Program Files/Editor/resources/node_modules/b.js", 12);
    fixture.file("program files (x86)/Tool/bin/c.exe", 13);
    fixture.file("ProgramData/pkg/dist/d.js", 14);
    fixture.file("$Recycle.Bin/S-1-5-21/dist/e.js", 15);
    fixture.file("Users/alice/AppData/Roaming/npm/node_modules/f.js", 16);
    fixture.file("Users/alice/.vscode/extensions/theme/package.json", 30);
    fixture.file("Users/alice/.vscode/extensions/theme/node_modules/j.js", 19);
    fixture.file("Users/alice/.cargo/registry/cache/dist/k.crate", 20);
    fixture.file("Users/alice/projects/shop/package.json", 30);
    fixture.file("Users/alice/projects/shop/node_modules/pkg/g.js", 700);
    fixture.file("Recovered/dist/h.js", 17);
    fixture.file("work/api/Cargo.toml", 30);
    fixture.file("work/api/target/debug/api.exe", 900);
    fixture
}

#[test]
fn a_drive_root_scan_skips_windows_and_installed_software() {
    let fixture = system_drive("drive-root");
    let _os_owned = fixture.mark_os_owned("Recovered");
    let drive = fixture.as_drive();
    let root = drive.root();

    let report = dev_scan(&root, &[]);

    assert_eq!(report.get("root").as_str(), root.to_str().unwrap());
    assert_eq!(
        target_sizes(&report, &root),
        [
            ("Users/alice/projects/shop/node_modules".to_string(), 700),
            ("work/api/target".to_string(), 900),
        ]
        .into_iter()
        .collect()
    );
    // Windows, Program Files, Program Files (x86), ProgramData and
    // $Recycle.Bin at the top of the drive; AppData, .vscode and .cargo in
    // the user profile; `Recovered` because it is hidden and system.
    assert_eq!(report.get("pruned").get("protected").as_u64(), 9);
    assert_eq!(report.get("status").as_str(), "complete");
}

#[test]
fn protected_names_only_count_in_their_place() {
    let fixture = Fixture::new("protected-place");
    // The same names deeper in a tree are ordinary folders.
    fixture.file("backup/Windows/dist/a.js", 5);
    fixture.file("backup/AppData/dist/b.js", 6);
    fixture.file("Users/alice/Desktop/AppData/dist/c.js", 7);
    // A dot-folder is only protected directly inside a user profile.
    fixture.file("work/app/.config/dist/d.js", 8);
    fixture.file("Users/alice/projects/.tools/dist/e.js", 9);
    let drive = fixture.as_drive();
    let root = drive.root();

    let report = dev_scan(&root, &[]);

    assert_eq!(
        target_sizes(&report, &root),
        [
            ("backup/Windows/dist".to_string(), 5),
            ("backup/AppData/dist".to_string(), 6),
            ("Users/alice/Desktop/AppData/dist".to_string(), 7),
            ("work/app/.config/dist".to_string(), 8),
            ("Users/alice/projects/.tools/dist".to_string(), 9),
        ]
        .into_iter()
        .collect()
    );
    assert_eq!(report.get("pruned").get("protected").as_u64(), 0);
}

#[test]
fn a_folder_inside_a_protected_location_is_refused() {
    let fixture = system_drive("drive-refused");
    fixture.file("Recovered/inner/dist/i.js", 18);
    let _os_owned = fixture.mark_os_owned("Recovered");
    let drive = fixture.as_drive();

    let refused = [
        drive.path("Windows"),
        drive.path("windows/System32"),
        drive.path("Program Files/Editor"),
        drive.path("ProgramData/pkg"),
        drive.path("Users/alice/AppData"),
        drive.path("Users/alice/AppData/Roaming/npm"),
        drive.path("Users/alice/.vscode"),
        drive.path("Users/alice/.vscode/extensions/theme"),
        drive.path("Recovered"),
        drive.path("Recovered/inner"),
    ];
    for folder in &refused {
        let run = cleandrive([
            OsStr::new("dev"),
            OsStr::new("scan"),
            folder.as_os_str(),
            OsStr::new("--json"),
        ]);

        assert_eq!(run.status, Some(3), "folder: {}", folder.display());
        assert_eq!(run.stdout, "", "folder: {}", folder.display());
        assert!(
            run.stderr.starts_with("error: folder refused: "),
            "folder: {}",
            folder.display()
        );
    }

    // The projects folder on the same drive is fine.
    let allowed = drive.path("Users/alice/projects");
    let report = dev_scan(&allowed, &[]);
    assert_eq!(report.get("totals").get("targets").as_u64(), 1);
}

#[test]
fn paths_written_with_forward_slashes_are_accepted() {
    let fixture = Fixture::new("forward-slashes");
    fixture.file("work/app/dist/a.js", 5);
    let drive = fixture.as_drive();
    let root = drive.root();
    let letter = root.to_str().unwrap().chars().next().unwrap();

    // A drive root, and a folder below it, the way every shell passes them safely.
    let whole_drive = dev_scan(std::path::Path::new(&format!("{letter}:/")), &[]);
    assert_eq!(whole_drive.get("root").as_str(), format!("{letter}:\\"));
    assert_eq!(whole_drive.get("totals").get("targets").as_u64(), 1);

    let folder = dev_scan(std::path::Path::new(&format!("{letter}:/work/app")), &[]);
    assert_eq!(folder.get("root").as_str(), format!("{letter}:\\work\\app"));
    assert_eq!(
        folder.get("targets").as_list()[0].get("path").as_str(),
        format!("{letter}:\\work\\app\\dist")
    );
}

#[test]
fn a_drive_letter_that_is_not_in_use_is_refused() {
    let _lock = lock_drive_letters();
    let letter = unused_drive_letter();

    let run = cleandrive(["dev", "scan", &format!("{letter}:\\"), "--json"]);

    assert_eq!(run.status, Some(3));
    assert_eq!(run.stdout, "");
    assert!(run.stderr.starts_with("error: folder refused: "));
}
