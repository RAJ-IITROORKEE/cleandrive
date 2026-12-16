//! `toolchains`: installed versions of compilers, runtimes and extensions.
//! The command looks where the environment points, so the tests point it at
//! a generated profile.

mod support;

use support::{Fixture, Value, cleandrive, cleandrive_with_environment, parse_json};

fn profile(name: &str) -> Fixture {
    let fixture = Fixture::new(name);
    fixture.file_with(
        "home/.rustup/settings.toml",
        b"version = \"12\"\ndefault_toolchain = \"stable-x86_64-pc-windows-msvc\"\n\n[overrides]\n\"C:\\\\work\\\\old\" = \"1.80.0-x86_64-pc-windows-msvc\"\n",
    );
    fixture.file(
        "home/.rustup/toolchains/stable-x86_64-pc-windows-msvc/bin/rustc.exe",
        5000,
    );
    fixture.file(
        "home/.rustup/toolchains/1.80.0-x86_64-pc-windows-msvc/bin/rustc.exe",
        4000,
    );
    fixture.file(
        "home/.rustup/toolchains/1.70.0-x86_64-pc-windows-msvc/bin/rustc.exe",
        3000,
    );
    fixture.file("roaming/nvm/v18.20.0/node.exe", 900);
    fixture.file("roaming/nvm/v20.11.0/node.exe", 1000);
    fixture.file("roaming/nvm/v22.1.0/node.exe", 1100);
    fixture.dir("links");
    fixture.junction("links/nodejs", "roaming/nvm/v20.11.0");
    let link = fixture.path("links/nodejs");
    fixture.file_with(
        "roaming/nvm/settings.txt",
        format!(
            "root: {}\npath: {}\n",
            fixture.path("roaming/nvm").display(),
            link.display()
        )
        .as_bytes(),
    );
    fixture.file(
        "home/.vscode/extensions/ms-python.python-2024.4.1/package.json",
        700,
    );
    fixture.file(
        "home/.vscode/extensions/ms-python.python-2024.8.0/package.json",
        800,
    );
    fixture.file(
        "home/.vscode/extensions/rust-lang.rust-analyzer-0.3.2-win32-x64/server.exe",
        600,
    );
    fixture.file_with(
        "home/.vscode/extensions/.obsolete",
        b"{\"ms-python.python-2024.4.1\":true}",
    );
    fixture.file("local/Programs/Python/Python311/python.exe", 300);
    fixture.file("local/Programs/Python/Python313/python.exe", 310);
    fixture.file("local/Programs/Python/Launcher/py.exe", 10);
    fixture
}

fn toolchains(fixture: &Fixture) -> Value {
    let run = cleandrive_with_environment(
        ["toolchains", "--json"],
        &[
            ("USERPROFILE", &fixture.path("home")),
            ("APPDATA", &fixture.path("roaming")),
            ("LOCALAPPDATA", &fixture.path("local")),
            ("ProgramFiles", &fixture.path("programs")),
        ],
        &["JAVA_HOME"],
    );
    assert_eq!(run.status, Some(0), "stderr: {}", run.stderr);
    parse_json(&run.stdout)
}

/// Each version of a family as `name in_use older`.
fn versions(report: &Value, id: &str) -> Vec<String> {
    let family = report
        .get("families")
        .as_list()
        .iter()
        .find(|family| family.get("id").as_str() == id)
        .unwrap_or_else(|| panic!("no family {id}"));
    let mut rows: Vec<String> = family
        .get("versions")
        .as_list()
        .iter()
        .map(|version| {
            let in_use = match version.get("in_use") {
                Value::Bool(flag) => flag.to_string(),
                _ => "unknown".to_string(),
            };
            format!(
                "{} {} {}",
                version.get("name").as_str(),
                in_use,
                version.get("older").as_bool()
            )
        })
        .collect();
    rows.sort();
    rows
}

#[test]
fn in_use_and_older_versions_follow_each_tools_own_settings() {
    let fixture = profile("toolchains-profile");
    let before = fixture.snapshot();

    let report = toolchains(&fixture);

    assert_eq!(report.get("command").as_str(), "toolchains");
    // rustup: the default and the override are in use; 1.70 is not.
    assert_eq!(
        versions(&report, "rustup"),
        [
            "1.70.0-x86_64-pc-windows-msvc unknown true",
            "1.80.0-x86_64-pc-windows-msvc true false",
            "stable-x86_64-pc-windows-msvc true false",
        ]
    );
    // nvm: the version the nodejs link points at is in use.
    assert_eq!(
        versions(&report, "nvm"),
        [
            "v18.20.0 unknown true",
            "v20.11.0 true false",
            "v22.1.0 unknown true"
        ]
    );
    // VS Code: the version it marked obsolete is older; the others stand.
    assert_eq!(
        versions(&report, "vscode-extensions"),
        [
            "0.3.2-win32-x64 unknown false",
            "2024.4.1 false true",
            "2024.8.0 unknown false"
        ]
    );
    // Nothing says which Python is in use, so the newer one stands.
    assert_eq!(
        versions(&report, "python-org"),
        [
            "Launcher unknown false",
            "Python311 unknown true",
            "Python313 unknown false"
        ]
    );
    // The totals add up the families, whatever else this machine has.
    let totals = report.get("totals");
    let families = report.get("families").as_list();
    let older: u64 = families
        .iter()
        .map(|family| family.get("older_versions").as_u64())
        .sum();
    let older_bytes: u64 = families
        .iter()
        .map(|family| family.get("older_bytes").as_u64())
        .sum();
    assert_eq!(totals.get("older_versions").as_u64(), older);
    assert_eq!(totals.get("older_bytes").as_u64(), older_bytes);
    assert_eq!(fixture.snapshot(), before, "toolchains changed something");
}

#[test]
fn every_family_names_its_owners_way_to_uninstall() {
    let fixture = profile("toolchains-uninstall");

    let report = toolchains(&fixture);

    for family in report.get("families").as_list() {
        assert!(!family.get("uninstall_with").as_str().is_empty());
    }
    let rustup = report
        .get("families")
        .as_list()
        .iter()
        .find(|family| family.get("id").as_str() == "rustup")
        .unwrap();
    assert_eq!(
        rustup.get("uninstall_with").as_str(),
        "rustup toolchain uninstall <name>"
    );
}

#[test]
fn toolchains_takes_no_folder() {
    let run = cleandrive(["toolchains", "C:/", "--json"]);
    assert_eq!(run.status, Some(2));
}
