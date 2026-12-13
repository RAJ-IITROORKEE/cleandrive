//! Observable contract of the tiers: what evidence puts a target in tier 1,
//! and what keeps it in tier 2.

mod support;

use std::path::Path;

use support::{Fixture, Value, dev_scan};

/// Far beyond the default idle period of 30 days.
const OLD: u64 = 400;

/// The target whose path, relative to `root`, is `relative`.
fn target<'a>(report: &'a Value, root: &Path, relative: &str) -> &'a Value {
    let wanted = relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part));
    let wanted = wanted.to_str().unwrap();
    report
        .get("targets")
        .as_list()
        .iter()
        .find(|target| target.get("path").as_str() == wanted)
        .unwrap_or_else(|| panic!("no target {relative}"))
}

fn why(target: &Value) -> Vec<&str> {
    target
        .get("why")
        .as_list()
        .iter()
        .map(Value::as_str)
        .collect()
}

fn assert_tier(target: &Value, tier: u64, reasons: &[&str]) {
    assert_eq!(target.get("tier").as_u64(), tier, "{target:?}");
    assert_eq!(why(target), reasons, "{target:?}");
}

#[test]
fn an_idle_project_with_a_manifest_is_tier_1() {
    let fixture = Fixture::new("tier-idle");
    fixture.file("shop/package.json", 30);
    fixture.file("shop/src/index.js", 50);
    fixture.file("shop/node_modules/pkg/index.js", 700);
    fixture.file("shop/dist/bundle.js", 300);
    fixture.age_all(OLD);

    let report = dev_scan(fixture.root(), &[]);

    for name in ["shop/node_modules", "shop/dist"] {
        let found = target(&report, fixture.root(), name);
        assert_tier(found, 1, &["regenerable", "idle"]);
        assert_eq!(found.get("manifest").as_str(), "package.json");
        let idle = found.get("idle_days").as_u64();
        assert!((399..=401).contains(&idle), "idle_days was {idle}");
    }
    assert_eq!(report.get("inactive_days").as_u64(), 30);
    let totals = report.get("totals");
    assert_eq!(totals.get("tier1_targets").as_u64(), 2);
    assert_eq!(totals.get("tier1_bytes").as_u64(), 1000);
    assert_eq!(totals.get("tier2_targets").as_u64(), 0);
    assert_eq!(totals.get("tier2_bytes").as_u64(), 0);
}

#[test]
fn a_recent_write_anywhere_in_the_project_keeps_it_in_tier_2() {
    let fixture = Fixture::new("tier-active");
    // Recent source file.
    fixture.file("edited/package.json", 30);
    fixture.file("edited/node_modules/pkg/index.js", 700);
    // Recent file only inside the target, as after a reinstall or a build.
    fixture.file("rebuilt/package.json", 30);
    fixture.file("rebuilt/src/index.js", 50);
    fixture.file("rebuilt/node_modules/pkg/index.js", 700);
    fixture.age_all(OLD);
    fixture.file("edited/src/deep/new.js", 10);
    fixture.file("rebuilt/node_modules/pkg/new.js", 10);

    let report = dev_scan(fixture.root(), &[]);

    for name in ["edited/node_modules", "rebuilt/node_modules"] {
        let found = target(&report, fixture.root(), name);
        assert_tier(found, 2, &["active"]);
        assert_eq!(found.get("idle_days").as_u64(), 0);
    }
}

#[test]
fn dependencies_and_build_output_need_a_matching_manifest() {
    let fixture = Fixture::new("tier-manifest");
    fixture.file("bare/node_modules/pkg/index.js", 100);
    fixture.file("bare/readme.txt", 5);
    // A manifest of the wrong ecosystem does not count.
    fixture.file("mixed/package.json", 30);
    fixture.file("mixed/target/debug/app.exe", 100);
    fixture.file("crate/Cargo.toml", 30);
    fixture.file("crate/target/debug/app.exe", 100);
    // A manifest matched by its ending, in any letter case.
    fixture.file("dotnet/App.CSPROJ", 30);
    fixture.file("dotnet/obj/app.dll", 100);
    fixture.age_all(OLD);

    let report = dev_scan(fixture.root(), &[]);
    let root = fixture.root();

    let bare = target(&report, root, "bare/node_modules");
    assert_tier(bare, 2, &["no-manifest"]);
    assert_eq!(bare.get("manifest"), &Value::Null);
    assert_tier(target(&report, root, "mixed/target"), 2, &["no-manifest"]);

    let rust = target(&report, root, "crate/target");
    assert_tier(rust, 1, &["regenerable", "idle"]);
    assert_eq!(rust.get("manifest").as_str(), "Cargo.toml");
    let dotnet = target(&report, root, "dotnet/obj");
    assert_tier(dotnet, 1, &["regenerable", "idle"]);
    assert_eq!(dotnet.get("manifest").as_str(), "*.csproj");
}

#[test]
fn caches_need_no_manifest_and_review_rules_never_reach_tier_1() {
    let fixture = Fixture::new("tier-categories");
    fixture.file("tool/module.py", 20);
    fixture.file("tool/__pycache__/module.pyc", 90);
    fixture.file("tool/bin/run.cmd", 40);
    fixture.file("tool/site-backup/index.html", 60);
    fixture.dir("tool/coverage");
    fixture.age_all(OLD);

    let report = dev_scan(fixture.root(), &[]);
    let root = fixture.root();

    let cache = target(&report, root, "tool/__pycache__");
    assert_tier(cache, 1, &["regenerable", "idle"]);
    assert_eq!(cache.get("manifest"), &Value::Null);
    assert_tier(target(&report, root, "tool/bin"), 2, &["review-rule"]);
    assert_tier(
        target(&report, root, "tool/site-backup"),
        2,
        &["review-rule"],
    );
    // An empty cache folder in an idle project is still tier 1.
    assert_tier(
        target(&report, root, "tool/coverage"),
        1,
        &["regenerable", "idle"],
    );
}

#[test]
fn a_target_with_no_file_anywhere_near_it_has_an_unknown_age() {
    let fixture = Fixture::new("tier-unknown-age");
    fixture.dir("empty/coverage");

    let report = dev_scan(fixture.root(), &[]);

    let found = target(&report, fixture.root(), "empty/coverage");
    assert_tier(found, 2, &["unknown-age"]);
    assert_eq!(found.get("idle_days"), &Value::Null);
}

#[test]
fn activity_counts_for_the_folders_above_it_but_not_for_its_siblings() {
    let fixture = Fixture::new("tier-nested");
    fixture.file("mono/package.json", 30);
    fixture.file("mono/node_modules/pkg/index.js", 100);
    fixture.file("mono/packages/busy/package.json", 30);
    fixture.file("mono/packages/busy/node_modules/pkg/index.js", 100);
    fixture.file("mono/packages/quiet/package.json", 30);
    fixture.file("mono/packages/quiet/node_modules/pkg/index.js", 100);
    fixture.age_all(OLD);
    fixture.file("mono/packages/busy/src/new.js", 10);

    let report = dev_scan(fixture.root(), &[]);
    let root = fixture.root();

    assert_tier(
        target(&report, root, "mono/packages/busy/node_modules"),
        2,
        &["active"],
    );
    // The workspace root contains the busy package, so it is active too.
    assert_tier(target(&report, root, "mono/node_modules"), 2, &["active"]);
    // The quiet package holds nothing recent.
    assert_tier(
        target(&report, root, "mono/packages/quiet/node_modules"),
        1,
        &["regenerable", "idle"],
    );
}

#[test]
fn the_idle_period_and_the_clock_can_be_set() {
    let fixture = Fixture::new("tier-clock");
    fixture.file("app/package.json", 30);
    fixture.file("app/node_modules/pkg/index.js", 100);
    fixture.age_all(10);
    let root = fixture.root();

    let default = dev_scan(root, &[]);
    assert_tier(target(&default, root, "app/node_modules"), 2, &["active"]);

    let shorter = dev_scan(root, &["--inactive-days", "5"]);
    assert_eq!(shorter.get("inactive_days").as_u64(), 5);
    assert_tier(
        target(&shorter, root, "app/node_modules"),
        1,
        &["regenerable", "idle"],
    );

    // 2100-01-01 UTC: far enough ahead that everything is idle.
    let later = dev_scan(root, &["--as-of", "4102444800"]);
    assert_eq!(later.get("as_of_unix").as_u64(), 4_102_444_800);
    let found = target(&later, root, "app/node_modules");
    assert_tier(found, 1, &["regenerable", "idle"]);
    assert!(found.get("idle_days").as_u64() > 20_000);

    // A clock before the files were written: nothing is idle.
    let earlier = dev_scan(root, &["--as-of", "0"]);
    assert_tier(target(&earlier, root, "app/node_modules"), 2, &["active"]);
}

#[test]
fn evidence_that_was_not_fully_read_keeps_a_target_in_tier_2() {
    let fixture = Fixture::new("tier-incomplete");
    // With --depth 1 the sources below `app/src` are never looked at, so a
    // recent file there would go unseen.
    fixture.file("app/package.json", 30);
    fixture.file("app/node_modules/pkg/index.js", 100);
    fixture.file("app/src/lib/code.js", 20);
    // A folder inside the target that cannot be read.
    fixture.file("locked/package.json", 30);
    fixture.file("locked/node_modules/open/a.js", 40);
    fixture.file("locked/node_modules/private/b.js", 60);
    fixture.age_all(OLD);

    let report = {
        let _ban = fixture.deny_listing("locked/node_modules/private");
        dev_scan(fixture.root(), &["--depth", "1"])
    };
    let root = fixture.root();

    assert_tier(
        target(&report, root, "app/node_modules"),
        2,
        &["incomplete-evidence"],
    );
    assert_tier(
        target(&report, root, "locked/node_modules"),
        2,
        &["incomplete-evidence"],
    );
}
