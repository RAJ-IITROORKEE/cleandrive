//! `projects`: one row per project with its size, its leftovers, its age
//! and its version control. Generated folder trees in, a JSON report out.

mod support;

use std::path::Path;

use support::{Fixture, Value, cleandrive, relative, report};

/// A workspace with a single-package project, a monorepo, a project
/// without version control, a leftover outside any project and a plain
/// folder.
fn workspace(name: &str) -> Fixture {
    let fixture = Fixture::new(name);
    fixture.file("shop/.git/HEAD", 20);
    fixture.file("shop/package.json", 30);
    fixture.file("shop/src/index.js", 1000);
    fixture.file("shop/node_modules/a/index.js", 5000);
    fixture.file("shop/dist/bundle.js", 800);

    fixture.file("mono/.git/HEAD", 20);
    fixture.file("mono/README.md", 200);
    fixture.file("mono/packages/a/package.json", 30);
    fixture.file("mono/packages/a/node_modules/x.js", 2000);
    fixture.file("mono/packages/a/src/a.js", 300);
    fixture.file("mono/packages/b/package.json", 30);
    fixture.file("mono/packages/b/src/b.js", 400);

    fixture.file("notes/Cargo.toml", 50);
    fixture.file("notes/src/main.rs", 600);

    fixture.file("loose/tmp/x.tmp", 700);
    fixture.file("plain/readme.txt", 90);

    fixture.age_all(100);
    // One recent write makes `shop` active.
    fixture.age("shop/src/index.js", 0);
    fixture
}

fn row<'a>(report: &'a Value, root: &Path, project: &str) -> &'a Value {
    report
        .get("projects")
        .as_list()
        .iter()
        .find(|row| relative(row.get("path").as_str(), root) == project)
        .unwrap_or_else(|| panic!("no project {project}"))
}

#[test]
fn every_project_gets_one_row_and_nothing_is_changed() {
    let fixture = workspace("projects-rows");
    let before = fixture.snapshot();
    // On a mapped drive nothing lies above the root, so no version control
    // is inherited from the repository these tests run in.
    let drive = fixture.as_drive();
    let root = drive.root();

    let report = report("projects", &root, &[]);

    assert_eq!(report.get("command").as_str(), "projects");
    assert_eq!(report.get("status").as_str(), "complete");
    // Most leftovers first.
    let order: Vec<String> = report
        .get("projects")
        .as_list()
        .iter()
        .map(|row| relative(row.get("path").as_str(), &root))
        .collect();
    assert_eq!(order, ["shop", "mono", "notes"]);

    // The version-control folder itself is not part of the size.
    let shop = row(&report, &root, "shop");
    assert_eq!(shop.get("size").as_u64(), 6830);
    assert_eq!(shop.get("files").as_u64(), 4);
    assert_eq!(shop.get("leftover_targets").as_u64(), 2);
    assert_eq!(shop.get("leftover_bytes").as_u64(), 5800);
    assert_eq!(shop.get("leftover_text").as_str(), "5.7 KB");
    assert_eq!(shop.get("leftover_percent").as_u64(), 84);
    // An active project has no tier 1 leftovers.
    assert_eq!(shop.get("tier1_targets").as_u64(), 0);
    assert_eq!(shop.get("idle_days").as_u64(), 0);
    assert_eq!(shop.get("state").as_str(), "active");
    assert_eq!(shop.get("version_control").as_str(), ".git");
    assert_eq!(
        shop.get("manifests").as_list(),
        [Value::Text("package.json".to_string())]
    );
    assert!(shop.get("complete").as_bool());

    // A repository is one project, whatever packages it holds.
    let mono = row(&report, &root, "mono");
    assert_eq!(mono.get("size").as_u64(), 2960);
    assert_eq!(mono.get("files").as_u64(), 6);
    assert_eq!(mono.get("leftover_targets").as_u64(), 1);
    assert_eq!(mono.get("leftover_bytes").as_u64(), 2000);
    assert_eq!(mono.get("leftover_percent").as_u64(), 67);
    assert_eq!(mono.get("tier1_targets").as_u64(), 1);
    assert_eq!(mono.get("tier1_bytes").as_u64(), 2000);
    assert_eq!(mono.get("idle_days").as_u64(), 100);
    assert_eq!(mono.get("state").as_str(), "idle");
    assert_eq!(mono.get("version_control").as_str(), ".git");
    assert!(mono.get("manifests").as_list().is_empty());

    // A manifest alone makes a project; it has no leftovers here.
    let notes = row(&report, &root, "notes");
    assert_eq!(notes.get("size").as_u64(), 650);
    assert_eq!(notes.get("leftover_targets").as_u64(), 0);
    assert_eq!(notes.get("leftover_percent").as_u64(), 0);
    assert_eq!(notes.get("version_control"), &Value::Null);
    assert_eq!(notes.get("state").as_str(), "idle");

    let totals = report.get("totals");
    assert_eq!(totals.get("projects").as_u64(), 3);
    assert_eq!(totals.get("bytes").as_u64(), 10_440);
    assert_eq!(totals.get("leftover_targets").as_u64(), 3);
    assert_eq!(totals.get("leftover_bytes").as_u64(), 7800);
    assert_eq!(totals.get("tier1_bytes").as_u64(), 2000);

    // `loose/tmp` matches a rule but belongs to no project.
    let outside = report.get("outside_projects");
    assert_eq!(outside.get("leftover_targets").as_u64(), 1);
    assert_eq!(outside.get("leftover_bytes").as_u64(), 700);

    drop(drive);
    assert_eq!(fixture.snapshot(), before, "the scan changed the tree");
}

#[test]
fn leftovers_and_tiers_agree_with_dev_scan() {
    let fixture = workspace("projects-agree");

    let projects = report("projects", fixture.root(), &["--as-of", "2000000000"]);
    let scan = support::dev_scan(fixture.root(), &["--as-of", "2000000000"]);

    let scan_totals = scan.get("totals");
    let listed = projects.get("totals");
    let outside = projects.get("outside_projects");
    assert_eq!(
        listed.get("leftover_targets").as_u64() + outside.get("leftover_targets").as_u64(),
        scan_totals.get("targets").as_u64()
    );
    assert_eq!(
        listed.get("leftover_bytes").as_u64() + outside.get("leftover_bytes").as_u64(),
        scan_totals.get("logical_bytes").as_u64()
    );
    // `loose/tmp` is a review rule and can never be tier 1, so every tier 1
    // target of the scan lies in a project.
    assert_eq!(
        listed.get("tier1_targets").as_u64(),
        scan_totals.get("tier1_targets").as_u64()
    );
    assert_eq!(
        listed.get("tier1_bytes").as_u64(),
        scan_totals.get("tier1_bytes").as_u64()
    );
}

#[test]
fn version_control_above_the_scanned_folder_is_reported_as_above() {
    let fixture = Fixture::new("projects-above");
    fixture.dir("repo/.git");
    fixture.file("repo/tools/gen/package.json", 30);
    fixture.file("repo/tools/gen/index.js", 100);

    // The scan starts below the folder that holds `.git`.
    let report = report("projects", &fixture.path("repo/tools"), &[]);

    let gen_row = row(&report, &fixture.path("repo/tools"), "gen");
    assert_eq!(gen_row.get("version_control").as_str(), "above");
}

#[test]
fn the_report_has_exactly_the_documented_members() {
    let fixture = workspace("projects-members");

    let report = report("projects", fixture.root(), &[]);

    assert_eq!(
        report.keys(),
        [
            "schema",
            "command",
            "status",
            "root",
            "max_depth",
            "max_entries",
            "max_seconds",
            "inactive_days",
            "as_of_unix",
            "top",
            "totals",
            "projects",
            "omitted",
            "outside_projects",
            "visited",
            "pruned",
            "errors",
            "error_samples",
            "entry_limit_reached",
            "time_limit_reached",
            "note",
        ]
    );
    assert_eq!(
        report.get("projects").as_list()[0].keys(),
        [
            "path",
            "size",
            "size_text",
            "files",
            "leftover_targets",
            "leftover_bytes",
            "leftover_text",
            "leftover_percent",
            "tier1_targets",
            "tier1_bytes",
            "tier1_text",
            "idle_days",
            "state",
            "version_control",
            "manifests",
            "complete"
        ]
    );
    assert_eq!(report.get("top").as_u64(), 50);
    assert_eq!(report.get("inactive_days").as_u64(), 30);
}

#[test]
fn top_and_the_idle_period_can_be_set() {
    let fixture = workspace("projects-options");

    let one = report("projects", fixture.root(), &["--top", "1"]);
    let strict = report("projects", fixture.root(), &["--inactive-days", "200"]);

    assert_eq!(one.get("projects").as_list().len(), 1);
    assert_eq!(one.get("omitted").get("projects").as_u64(), 2);
    assert_eq!(one.get("omitted").get("bytes").as_u64(), 3610);
    assert_eq!(one.get("omitted").get("leftover_bytes").as_u64(), 2000);
    assert_eq!(one.get("totals").get("projects").as_u64(), 3);

    // Nothing has been idle for 200 days, so nothing is tier 1.
    let mono = row(&strict, fixture.root(), "mono");
    assert_eq!(mono.get("state").as_str(), "active");
    assert_eq!(strict.get("totals").get("tier1_targets").as_u64(), 0);
}

#[test]
fn a_folder_that_cannot_be_listed_makes_its_project_incomplete() {
    let fixture = workspace("projects-denied");
    let _ban = fixture.deny_listing("mono/packages/b/src");

    let report = report("projects", fixture.root(), &[]);

    assert_eq!(report.get("status").as_str(), "partial");
    assert!(
        !row(&report, fixture.root(), "mono")
            .get("complete")
            .as_bool()
    );
    assert!(
        row(&report, fixture.root(), "shop")
            .get("complete")
            .as_bool()
    );
}

#[test]
fn the_report_does_not_depend_on_the_number_of_threads() {
    let fixture = workspace("projects-threads");
    let root = fixture.root().to_str().unwrap();
    let arguments = |workers: &'static str| {
        [
            "projects",
            root,
            "--json",
            "--as-of",
            "2000000000",
            "--workers",
            workers,
        ]
    };

    let one = cleandrive(arguments("1"));
    let many = cleandrive(arguments("8"));

    assert_eq!(one.status, Some(0));
    assert_eq!(one.stdout, many.stdout);
}

#[test]
fn invalid_arguments_and_refused_folders_give_no_report() {
    let fixture = workspace("projects-arguments");
    let root = fixture.root().to_str().unwrap();
    let refused: [&[&str]; 5] = [
        &["projects"],
        &["projects", root],
        &["projects", root, root, "--json"],
        &["projects", root, "--json", "--top", "x"],
        &["projects", root, "--json", "--stale-days", "3"],
    ];
    for arguments in refused {
        let run = cleandrive(arguments);

        assert_eq!(run.status, Some(2), "arguments: {arguments:?}");
        assert_eq!(run.stdout, "", "arguments: {arguments:?}");
    }

    let missing = fixture.path("not-here");
    let run = cleandrive(["projects", missing.to_str().unwrap(), "--json"]);
    assert_eq!(run.status, Some(3));
    assert_eq!(run.stdout, "");
}
