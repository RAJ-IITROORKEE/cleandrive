//! `virtual`: WSL and Docker virtual disks. Docker Desktop's disks are found
//! below LOCALAPPDATA, which the tests point at a generated folder. WSL
//! distributions come from the registry of the machine running the tests,
//! so only their shape is checked.

mod support;

use support::{Fixture, Value, cleandrive, cleandrive_with_environment, parse_json, relative};

#[test]
fn docker_desktop_disks_are_found_and_nothing_changes() {
    let fixture = Fixture::new("virtual-docker-desktop");
    fixture.file("local/Docker/wsl/disk/docker_data.vhdx", 7000);
    fixture.file("local/Docker/wsl/main/ext4.vhdx", 3000);
    fixture.file("local/Docker/wsl/other/notes.txt", 10);
    fixture.age("local/Docker/wsl/disk/docker_data.vhdx", 12);
    let before = fixture.snapshot();

    let run = cleandrive_with_environment(
        ["virtual", "--json", "--max-seconds", "2"],
        &[("LOCALAPPDATA", &fixture.path("local"))],
        &[],
    );

    assert_eq!(run.status, Some(0), "stderr: {}", run.stderr);
    let report = parse_json(&run.stdout);
    assert_eq!(report.get("command").as_str(), "virtual");
    let desktop: Vec<&Value> = report
        .get("disks")
        .as_list()
        .iter()
        .filter(|disk| disk.get("owner").as_str() == "docker-desktop")
        .collect();
    let found: Vec<(String, u64)> = desktop
        .iter()
        .map(|disk| {
            (
                relative(disk.get("path").as_str(), &fixture.path("local")),
                disk.get("size").as_u64(),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            ("Docker/wsl/disk/docker_data.vhdx".to_string(), 7000),
            ("Docker/wsl/main/ext4.vhdx".to_string(), 3000),
        ]
    );
    assert_eq!(desktop[0].get("idle_days").as_u64(), 12);
    assert_eq!(desktop[0].get("allocated").as_u64(), 7000);
    assert!(!desktop[0].get("sparse").as_bool());
    assert!(
        desktop[0]
            .get("compact_with")
            .as_str()
            .contains("Docker Desktop")
    );
    assert_eq!(fixture.snapshot(), before);
}

#[test]
fn every_disk_and_the_docker_summary_have_the_documented_members() {
    let run = cleandrive(["virtual", "--json", "--max-seconds", "2"]);

    assert_eq!(run.status, Some(0), "stderr: {}", run.stderr);
    let report = parse_json(&run.stdout);
    assert_eq!(
        report.keys(),
        [
            "schema",
            "command",
            "status",
            "as_of_unix",
            "totals",
            "disks",
            "docker",
            "note"
        ]
    );
    for disk in report.get("disks").as_list() {
        assert_eq!(
            disk.keys(),
            [
                "owner",
                "name",
                "path",
                "size",
                "size_text",
                "allocated",
                "allocated_text",
                "sparse",
                "wsl_version",
                "idle_days",
                "compact_with"
            ]
        );
        let owner = disk.get("owner").as_str();
        assert!(owner == "wsl" || owner == "docker-desktop", "{owner}");
    }
    let docker = report.get("docker");
    assert!(
        ["running", "not-running", "no-access", "no-answer"]
            .contains(&docker.get("state").as_str())
    );
    assert_eq!(
        docker.get("images").keys(),
        [
            "count",
            "active",
            "bytes",
            "bytes_text",
            "reclaimable",
            "reclaimable_text"
        ]
    );
}

#[test]
fn virtual_takes_no_folder() {
    for arguments in [
        vec!["virtual"],
        vec!["virtual", "C:/", "--json"],
        vec!["virtual", "--json", "--top", "3"],
    ] {
        let run = cleandrive(&arguments);
        assert_eq!(run.status, Some(2), "{arguments:?}");
        assert_eq!(run.stdout, "");
    }
}
