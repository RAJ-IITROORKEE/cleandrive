//! Observable contract of `cleandrive volumes`.

mod support;

use std::path::{Component, Path};
use std::process::Command;

use support::{Value, cleandrive, parse_json};

const GIB: u64 = 1024 * 1024 * 1024;

/// The root of the drive that holds the test scratch folder, such as `D:\`.
fn test_drive_root() -> String {
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR"));
    match scratch.components().next() {
        Some(Component::Prefix(prefix)) => {
            format!("{}\\", prefix.as_os_str().to_str().unwrap().to_uppercase())
        }
        other => panic!("the scratch folder has no drive letter: {other:?}"),
    }
}

/// Total and available bytes of a drive as .NET reports them, as an
/// independent second source.
fn dotnet_total_and_available(root: &str) -> (u64, u64) {
    let script = format!(
        "$drive = [IO.DriveInfo]::new('{root}'); \"$($drive.TotalSize) $($drive.AvailableFreeSpace)\""
    );
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .expect("powershell should start");
    let text = String::from_utf8(output.stdout).expect("UTF-8 from powershell");
    let mut numbers = text
        .split_whitespace()
        .map(|number| number.parse::<u64>().expect("a whole number"));
    (numbers.next().unwrap(), numbers.next().unwrap())
}

#[test]
fn volumes_reports_the_test_drive_with_the_space_windows_reports() {
    let run = cleandrive(["volumes", "--json"]);

    assert_eq!(run.status, Some(0), "stderr: {}", run.stderr);
    assert_eq!(run.stderr, "");
    let report = parse_json(&run.stdout);
    assert_eq!(report.get("schema").as_u64(), 1);
    assert_eq!(report.get("command").as_str(), "volumes");

    let root = test_drive_root();
    let volume = report
        .get("volumes")
        .as_list()
        .iter()
        .find(|volume| volume.get("root").as_str() == root)
        .unwrap_or_else(|| panic!("{root} is missing from the report"));
    let kind = volume.get("kind").as_str();
    assert!(
        ["fixed", "removable", "ramdisk"].contains(&kind),
        "kind was {kind}"
    );
    if kind != "fixed" {
        // Only fixed drives are asked for space.
        assert!(volume.find("total_bytes").is_none());
        return;
    }

    let total = volume.get("total_bytes").as_u64();
    let free = volume.get("free_bytes").as_u64();
    let available = volume.get("available_bytes").as_u64();
    let (expected_total, expected_available) = dotnet_total_and_available(&root);
    assert_eq!(total, expected_total);
    // Free space moves while the tests run; one gibibyte is ample slack.
    assert!(available.abs_diff(expected_available) < GIB);
    assert!(available <= free && free <= total);
    assert_eq!(
        volume.get("used_percent").as_u64(),
        u64::try_from(u128::from(total - free) * 100 / u128::from(total)).unwrap()
    );
    assert_eq!(
        volume.get("low_space").as_bool(),
        available < 5 * GIB || available < total / 20
    );
    assert!(matches!(
        volume.get("file_system"),
        Value::Text(_) | Value::Null
    ));
    // The same sizes as text, in the units Windows Explorer shows.
    let total_text = volume.get("total_text").as_str();
    assert!(
        [" MB", " GB", " TB"]
            .iter()
            .any(|unit| total_text.ends_with(unit)),
        "total_text was {total_text}"
    );
    assert!(volume.get("available_text").as_str().contains(' '));
}

#[test]
fn every_listed_volume_has_a_drive_root_and_a_known_kind() {
    let report = parse_json(&cleandrive(["volumes", "--json"]).stdout);

    let volumes = report.get("volumes").as_list();
    assert!(!volumes.is_empty());
    for volume in volumes {
        let root = volume.get("root").as_str().as_bytes();
        assert!(
            matches!(root, [b'A'..=b'Z', b':', b'\\']),
            "root was {root:?}"
        );
        assert!(
            [
                "fixed",
                "removable",
                "network",
                "optical",
                "ramdisk",
                "unknown"
            ]
            .contains(&volume.get("kind").as_str())
        );
    }
}

#[test]
fn volumes_takes_json_and_nothing_else() {
    let invalid: [&[&str]; 3] = [
        &["volumes"],
        &["volumes", "--json", "C:\\"],
        &["volumes", "--yes"],
    ];

    for arguments in invalid {
        let run = cleandrive(arguments);

        assert_eq!(run.status, Some(2), "arguments: {arguments:?}");
        assert_eq!(run.stdout, "", "arguments: {arguments:?}");
        assert!(!run.stderr.is_empty(), "arguments: {arguments:?}");
    }
}
