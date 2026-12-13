//! Observable contract of `cleandrive dev scan`: generated fixture trees in,
//! JSON report, stderr, exit status and an unchanged tree out.

mod support;

use std::collections::BTreeMap;
use std::ffi::OsStr;

use support::{Fixture, cleandrive, cleandrive_in, dev_scan, parse_json, target_sizes};

fn sizes(expected: &[(&str, u64)]) -> BTreeMap<String, u64> {
    expected
        .iter()
        .map(|(path, size)| ((*path).to_string(), *size))
        .collect()
}

/// The same tree as the `small` benchmark fixture.
fn small_workspace(name: &str) -> Fixture {
    let fixture = Fixture::new(name);
    fixture.file("project one/node_modules/pkg/index.js", 1024);
    fixture.file("project one/node_modules/pkg/dist/bundle.js", 3072);
    fixture.file("project one/dist/main.js", 1125);
    fixture.file("project one/dist/main.css", 503);
    fixture.file("project one/src/index.ts", 412);
    fixture.dir("project one/coverage");
    fixture.file("project two/.next-local/cache.dat", 3073);
    fixture.file("project two/.vercel/project.json", 217);
    fixture.file("project two/src/node_modules", 89);
    fixture.file("project two/.git/dist/protected.dat", 655);
    fixture.file("one/two/three/four/build/boundary.dat", 731);
    fixture.file("one/two/three/four/five/target/too-deep.dat", 849);
    fixture
}

#[test]
fn reports_exact_targets_and_changes_nothing() {
    let fixture = small_workspace("small-workspace");
    let before = fixture.snapshot();

    let report = dev_scan(fixture.root(), &["--depth", "4"]);

    assert_eq!(
        target_sizes(&report, fixture.root()),
        sizes(&[
            ("project one/node_modules", 4096),
            ("project one/dist", 1628),
            ("project one/coverage", 0),
            ("project two/.next-local", 3073),
            ("project two/.vercel", 217),
            ("one/two/three/four/build", 731),
        ])
    );
    assert_eq!(report.get("schema").as_u64(), 1);
    assert_eq!(report.get("command").as_str(), "dev scan");
    assert_eq!(report.get("status").as_str(), "complete");
    assert_eq!(
        report.get("root").as_str(),
        fixture.root().to_str().unwrap()
    );
    assert_eq!(report.get("max_depth").as_u64(), 4);

    let totals = report.get("totals");
    assert_eq!(totals.get("targets").as_u64(), 6);
    assert_eq!(totals.get("logical_bytes").as_u64(), 9745);
    assert_eq!(totals.get("files").as_u64(), 7);

    // `.git` is protected, and `five` lies below the depth limit.
    let pruned = report.get("pruned");
    assert_eq!(pruned.get("version_control").as_u64(), 1);
    assert_eq!(pruned.get("beyond_depth").as_u64(), 1);
    assert_eq!(pruned.get("links").as_u64(), 0);

    for (name, count) in [
        ("access_denied", 0),
        ("disappeared", 0),
        ("other", 0),
        ("unrepresentable_paths", 0),
        ("unvisited_directories", 0),
    ] {
        assert_eq!(report.get("errors").get(name).as_u64(), count, "{name}");
    }
    assert!(!report.get("entry_limit_reached").as_bool());

    assert_eq!(fixture.snapshot(), before, "the scan changed the tree");
}

#[test]
fn targets_are_largest_first_with_a_legend_for_the_rules_used() {
    let fixture = small_workspace("order-and-legend");

    let report = dev_scan(fixture.root(), &["--depth", "4"]);

    let order: Vec<u64> = report
        .get("targets")
        .as_list()
        .iter()
        .map(|target| target.get("size").as_u64())
        .collect();
    assert_eq!(order, [4096, 3073, 1628, 731, 217, 0]);

    let first = &report.get("targets").as_list()[0];
    assert_eq!(first.get("rule").as_str(), "node_modules");
    // Sizes also come as text, so a reader never has to divide bytes.
    assert_eq!(first.get("size_text").as_str(), "4.0 KB");
    assert_eq!(report.get("totals").get("logical_text").as_str(), "9.5 KB");
    assert_eq!(report.get("totals").get("tier2_text").as_str(), "9.5 KB");
    assert_eq!(report.get("totals").get("tier1_text").as_str(), "0 B");
    assert_eq!(
        report
            .get("by_rule")
            .get("node_modules")
            .get("bytes_text")
            .as_str(),
        "4.0 KB"
    );
    assert_eq!(first.get("files").as_u64(), 2);
    assert!(first.get("complete").as_bool());

    let rules = report.get("by_rule");
    assert_eq!(
        rules.keys(),
        [
            "node_modules",
            "dist",
            "build",
            "coverage",
            ".vercel",
            "next-variant"
        ]
    );
    let node_modules = rules.get("node_modules");
    assert_eq!(node_modules.get("targets").as_u64(), 1);
    assert_eq!(node_modules.get("bytes").as_u64(), 4096);
    assert_eq!(node_modules.get("tier1_targets").as_u64(), 0);
    assert_eq!(node_modules.get("category").as_str(), "dependencies");
    assert_eq!(
        node_modules.get("regenerate").as_str(),
        "npm/pnpm/yarn install"
    );
    assert_eq!(rules.get("next-variant").get("category").as_str(), "review");
    assert!(
        report
            .get("caution")
            .as_str()
            .contains("not proof that removing a target is safe")
    );
}

#[test]
fn depth_zero_only_looks_at_the_folders_directly_inside_the_root() {
    let fixture = Fixture::new("depth-zero");
    fixture.file("dist/a.js", 10);
    fixture.file("app/dist/b.js", 20);

    let report = dev_scan(fixture.root(), &["--depth", "0"]);

    assert_eq!(
        target_sizes(&report, fixture.root()),
        sizes(&[("dist", 10)])
    );
    assert_eq!(report.get("pruned").get("beyond_depth").as_u64(), 1);
    assert_eq!(report.get("status").as_str(), "complete");
}

#[test]
fn folder_names_match_the_rules_exactly() {
    let fixture = Fixture::new("rule-names");
    let matching = [
        ".next-local",
        ".NEXT_cache",
        "app-old",
        "site-backup.2024",
        "api-DEPLOY-eu",
        "x-copy_1",
        "target",
    ];
    let ordinary = [
        ".next-",
        ".nextjs",
        "golden",
        "my-older",
        "api-deploy-",
        "Build",
        "NODE_MODULES",
        "distribution",
    ];
    for name in matching.iter().chain(&ordinary) {
        fixture.file(&format!("{name}/file.dat"), 3);
    }

    let report = dev_scan(fixture.root(), &["--depth", "0"]);

    let found: Vec<String> = target_sizes(&report, fixture.root()).into_keys().collect();
    let mut expected: Vec<String> = matching.iter().map(|name| (*name).to_string()).collect();
    expected.sort();
    assert_eq!(found, expected);
}

#[test]
fn links_are_counted_and_never_followed() {
    let fixture = Fixture::new("links");
    fixture.file("elsewhere/big.bin", 5000);
    fixture.file("scanned/app/dist/real.js", 100);
    fixture.dir("scanned/app/src");
    // A link with a rule's name, a link inside a target, and a plain link.
    fixture.junction("scanned/app/node_modules", "elsewhere");
    fixture.junction("scanned/app/dist/linked", "elsewhere");
    fixture.junction("scanned/shortcut", "elsewhere");
    let before = fixture.snapshot();
    let root = fixture.path("scanned");

    let report = dev_scan(&root, &[]);

    let found = target_sizes(&report, &root);
    let unchanged = fixture.snapshot() == before;
    for link in [
        "scanned/app/node_modules",
        "scanned/app/dist/linked",
        "scanned/shortcut",
    ] {
        fixture.remove_junction(link);
    }

    assert_eq!(found, sizes(&[("app/dist", 100)]));
    assert_eq!(report.get("pruned").get("links").as_u64(), 3);
    assert_eq!(report.get("status").as_str(), "complete");
    assert!(unchanged, "the scan changed the tree");
}

#[test]
fn an_unreadable_folder_gives_a_partial_report_not_a_silent_zero() {
    let fixture = Fixture::new("access-denied");
    fixture.file("app/node_modules/open/a.js", 40);
    fixture.file("app/node_modules/private/b.js", 60);
    fixture.file("app/dist/c.js", 5);

    let report = {
        let _ban = fixture.deny_listing("app/node_modules/private");
        dev_scan(fixture.root(), &[])
    };

    assert_eq!(report.get("status").as_str(), "partial");
    assert_eq!(report.get("errors").get("access_denied").as_u64(), 1);
    // The report names the folder that could not be read.
    let samples = report.get("error_samples").as_list();
    assert_eq!(samples.len(), 1);
    assert_eq!(
        samples[0].get("path").as_str(),
        fixture.path("app/node_modules/private").to_str().unwrap()
    );
    assert_eq!(samples[0].get("error").as_str(), "access_denied");
    let targets = report.get("targets").as_list();
    let node_modules = &targets[0];
    assert_eq!(node_modules.get("rule").as_str(), "node_modules");
    assert_eq!(node_modules.get("size").as_u64(), 40);
    assert!(!node_modules.get("complete").as_bool());
    let dist = &targets[1];
    assert_eq!(dist.get("size").as_u64(), 5);
    assert!(dist.get("complete").as_bool());
}

#[test]
fn only_the_largest_targets_of_each_tier_are_listed_and_the_rest_are_summed() {
    let fixture = Fixture::new("top");
    for index in 0..7_usize {
        // Sizes 10, 20, ... 70 bytes.
        fixture.file(&format!("app-{index}/dist/bundle.js"), (index + 1) * 10);
    }

    let limited = dev_scan(fixture.root(), &["--top", "3"]);

    assert_eq!(limited.get("top").as_u64(), 3);
    let listed: Vec<u64> = limited
        .get("targets")
        .as_list()
        .iter()
        .map(|target| target.get("size").as_u64())
        .collect();
    assert_eq!(listed, [70, 60, 50]);
    // Totals and the per-rule summary still cover everything.
    assert_eq!(limited.get("totals").get("targets").as_u64(), 7);
    assert_eq!(limited.get("totals").get("logical_bytes").as_u64(), 280);
    let omitted = limited.get("omitted");
    assert_eq!(omitted.get("tier2_targets").as_u64(), 4);
    assert_eq!(omitted.get("tier2_bytes").as_u64(), 100);
    assert_eq!(omitted.get("tier2_text").as_str(), "100 B");
    assert_eq!(omitted.get("tier1_targets").as_u64(), 0);
    let dist = limited.get("by_rule").get("dist");
    assert_eq!(dist.get("targets").as_u64(), 7);
    assert_eq!(dist.get("bytes").as_u64(), 280);

    let everything = dev_scan(fixture.root(), &["--top", "0"]);
    assert_eq!(everything.get("targets").as_list().len(), 7);
    assert_eq!(everything.get("omitted").get("tier2_targets").as_u64(), 0);

    // The default lists up to 50 per tier.
    assert_eq!(dev_scan(fixture.root(), &[]).get("top").as_u64(), 50);
}

#[test]
fn the_default_depth_reaches_deeply_nested_projects() {
    let fixture = Fixture::new("deep");
    fixture.file("a/b/c/d/e/f/g/h/i/j/k/l/dist/bundle.js", 9);

    let report = dev_scan(fixture.root(), &[]);

    assert_eq!(report.get("max_depth").as_u64(), 64);
    assert_eq!(
        target_sizes(&report, fixture.root()),
        sizes(&[("a/b/c/d/e/f/g/h/i/j/k/l/dist", 9)])
    );
    assert_eq!(report.get("pruned").get("beyond_depth").as_u64(), 0);
}

#[test]
fn a_spent_time_budget_gives_a_partial_report() {
    let fixture = Fixture::new("time-budget");
    fixture.file("package.json", 30);
    fixture.file("node_modules/pkg/index.js", 500);
    fixture.file("apps/site/dist/main.js", 700);

    // A budget of zero seconds is spent once the first folder is listed:
    // the target in the root is found but never measured, and `apps` is
    // never searched.
    let stopped = dev_scan(fixture.root(), &["--max-seconds", "0"]);
    let generous = dev_scan(fixture.root(), &["--max-seconds", "600"]);

    assert_eq!(stopped.get("status").as_str(), "partial");
    assert!(stopped.get("time_limit_reached").as_bool());
    assert!(!stopped.get("entry_limit_reached").as_bool());
    assert_eq!(stopped.get("max_seconds").as_u64(), 0);
    assert_eq!(
        target_sizes(&stopped, fixture.root()),
        sizes(&[("node_modules", 0)])
    );
    let target = &stopped.get("targets").as_list()[0];
    assert!(!target.get("complete").as_bool());
    assert_eq!(target.get("tier").as_u64(), 2);
    assert_eq!(
        stopped.get("errors").get("unvisited_directories").as_u64(),
        2
    );

    assert_eq!(generous.get("status").as_str(), "complete");
    assert!(!generous.get("time_limit_reached").as_bool());
    assert_eq!(
        target_sizes(&generous, fixture.root()),
        sizes(&[("node_modules", 500), ("apps/site/dist", 700)])
    );
}

#[test]
fn a_spent_entry_budget_gives_a_partial_report() {
    let fixture = Fixture::new("entry-budget");
    for part in ["a", "b", "c"] {
        for index in 0..20 {
            fixture.file(&format!("node_modules/{part}/file-{index}.js"), 7);
        }
    }

    // The root holds 1 entry and `node_modules` holds 3: the fourth entry
    // spends a budget of 3 before any of the three parts is read.
    let report = dev_scan(fixture.root(), &["--max-entries", "3", "--workers", "1"]);

    assert_eq!(report.get("status").as_str(), "partial");
    assert!(report.get("entry_limit_reached").as_bool());
    assert_eq!(
        report.get("errors").get("unvisited_directories").as_u64(),
        3
    );
    let target = &report.get("targets").as_list()[0];
    assert_eq!(target.get("size").as_u64(), 0);
    assert!(!target.get("complete").as_bool());
}

#[test]
fn the_report_is_identical_for_any_number_of_workers() {
    let fixture = Fixture::new("workers");
    let mut expected = BTreeMap::new();
    for project in 0..6_u64 {
        fixture.file(&format!("workspace-{project}/app/src/main.ts"), 61);
        for (kind, name) in ["node_modules", "dist", ".turbo"].into_iter().enumerate() {
            let mut total = 0;
            for part in 0..4_u64 {
                for index in 0..5_u64 {
                    let size = 100 + project * 7 + kind as u64 * 3 + part + index;
                    fixture.file(
                        &format!("workspace-{project}/app/{name}/part-{part}/file-{index}.dat"),
                        usize::try_from(size).unwrap(),
                    );
                    total += size;
                }
            }
            expected.insert(format!("workspace-{project}/app/{name}"), total);
        }
    }

    let scan = |workers: &str| {
        cleandrive([
            OsStr::new("dev"),
            OsStr::new("scan"),
            fixture.root().as_os_str(),
            OsStr::new("--json"),
            OsStr::new("--workers"),
            OsStr::new(workers),
            // Two runs are compared byte for byte, so the clock is pinned.
            OsStr::new("--as-of"),
            OsStr::new("2000000000"),
        ])
    };
    let single = scan("1");
    let pooled = scan("8");

    assert_eq!(single.status, Some(0));
    assert_eq!(single.stdout, pooled.stdout);
    let report = parse_json(&single.stdout);
    assert_eq!(target_sizes(&report, fixture.root()), expected);
    assert_eq!(report.get("status").as_str(), "complete");
}

#[test]
fn unicode_names_survive_unchanged() {
    let fixture = Fixture::new("unicode");
    fixture.file("проект ü/node_modules/файл.js", 12);

    let report = dev_scan(fixture.root(), &[]);

    assert_eq!(
        target_sizes(&report, fixture.root()),
        sizes(&[("проект ü/node_modules", 12)])
    );
}

#[test]
fn a_relative_folder_is_resolved_against_the_working_directory() {
    let fixture = Fixture::new("relative");
    fixture.file("app/dist/a.js", 5);

    let run = cleandrive_in(fixture.root(), ["dev", "scan", "app", "--json"]);

    assert_eq!(run.status, Some(0), "stderr: {}", run.stderr);
    let report = parse_json(&run.stdout);
    let root = fixture.path("app");
    assert_eq!(report.get("root").as_str(), root.to_str().unwrap());
    assert_eq!(target_sizes(&report, &root), sizes(&[("dist", 5)]));
}

#[test]
fn invalid_arguments_exit_2_with_empty_stdout() {
    let fixture = Fixture::new("usage");
    let root = fixture.root().to_str().unwrap();
    let invalid: [&[&str]; 14] = [
        &["dev", "scan"],
        &["dev", "scan", "--json"],
        &["dev", "scan", root],
        &["dev", "scan", root, "--json", "--json"],
        &["dev", "scan", root, root, "--json"],
        &["dev", "scan", root, "--json", "--depth"],
        &["dev", "scan", root, "--json", "--depth", "four"],
        &["dev", "scan", root, "--json", "--depth", "65"],
        &["dev", "scan", root, "--json", "--depth", "-1"],
        &["dev", "scan", root, "--json", "--workers", "0"],
        &["dev", "scan", root, "--json", "--max-entries", "0"],
        &["dev", "scan", root, "--json", "--yes"],
        &["dev", "scan", root, "--json", "--top"],
        &["dev", "scan", root, "--json", "--top", "many"],
    ];

    for arguments in invalid {
        let run = cleandrive(arguments);

        assert_eq!(run.status, Some(2), "arguments: {arguments:?}");
        assert_eq!(run.stdout, "", "arguments: {arguments:?}");
        assert!(!run.stderr.is_empty(), "arguments: {arguments:?}");
    }
}

#[test]
fn folders_that_may_not_be_scanned_exit_3_with_empty_stdout() {
    let fixture = Fixture::new("refused");
    fixture.file("real/app/dist/a.js", 5);
    fixture.file("plain.txt", 5);
    fixture.junction("alias", "real");

    let inside = |relative: &str| fixture.path(relative).to_str().unwrap().to_string();
    let refused = [
        inside("missing"),
        inside("plain.txt"),
        inside("alias"),
        inside("alias/app"),
        format!("{}:stream", inside("real")),
        r"\\server\share\projects".to_string(),
        r"\\?\C:\Users".to_string(),
        "C:projects".to_string(),
    ];
    let runs: Vec<_> = refused
        .iter()
        .map(|folder| cleandrive(["dev", "scan", folder.as_str(), "--json"]))
        .collect();
    fixture.remove_junction("alias");

    for (folder, run) in refused.iter().zip(runs) {
        assert_eq!(run.status, Some(3), "folder: {folder}");
        assert_eq!(run.stdout, "", "folder: {folder}");
        assert!(
            run.stderr.starts_with("error: folder refused: "),
            "folder: {folder}"
        );
        assert!(!run.stderr.contains(folder.as_str()), "folder: {folder}");
    }
}
