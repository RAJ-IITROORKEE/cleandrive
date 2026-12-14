//! `plan`: the exact folders that could be removed, for a person to decide
//! on. Generated folder trees in, a JSON plan out, and the tree unchanged:
//! a plan removes nothing.

mod support;

use std::fs;
use std::path::Path;

use support::{Fixture, Run, Value, cleandrive, parse_json, relative, report};

fn text(path: &Path) -> &str {
    path.to_str().expect("a Unicode path")
}

/// An idle project with two tier 1 leftovers, an active project, and a
/// leftover whose name alone says too little.
fn workspace(name: &str) -> Fixture {
    let fixture = Fixture::new(name);
    fixture.dir("shop/.git");
    fixture.file("shop/package.json", 30);
    fixture.file("shop/src/index.js", 1000);
    fixture.file("shop/node_modules/a/index.js", 5000);
    fixture.file("shop/dist/bundle.js", 800);

    fixture.dir("site/.git");
    fixture.file("site/package.json", 30);
    fixture.file("site/node_modules/b/index.js", 3000);

    fixture.file("loose/tmp/x.tmp", 700);

    fixture.age_all(100);
    fixture.age("site/package.json", 1);
    fixture
}

/// Each item as `number path source tier size files`.
fn items(plan: &Value, root: &Path) -> Vec<String> {
    plan.get("items")
        .as_list()
        .iter()
        .map(|item| {
            format!(
                "{} {} {} {} {} {}",
                item.get("number").as_u64(),
                relative(item.get("path").as_str(), root),
                item.get("source").as_str(),
                item.get("tier").as_u64(),
                item.get("size").as_u64(),
                item.get("files").as_u64()
            )
        })
        .collect()
}

fn run_plan(root: &Path, options: &[&str]) -> Run {
    let mut arguments = vec!["plan", text(root), "--json"];
    arguments.extend(options);
    cleandrive(arguments)
}

#[test]
fn a_plan_lists_the_tier_1_leftovers_and_removes_nothing() {
    let fixture = workspace("plan-items");
    let before = fixture.snapshot();

    let plan = report("plan", fixture.root(), &[]);

    assert_eq!(plan.get("command").as_str(), "plan");
    assert_eq!(plan.get("status").as_str(), "complete");
    // Largest first, numbered from 1. The active project and the folder
    // whose name says too little are not in the plan.
    assert_eq!(
        items(&plan, fixture.root()),
        [
            "1 shop/node_modules tier-1 1 5000 1",
            "2 shop/dist tier-1 1 800 1",
        ]
    );
    let totals = plan.get("totals");
    assert_eq!(totals.get("items").as_u64(), 2);
    assert_eq!(totals.get("bytes").as_u64(), 5800);
    assert_eq!(totals.get("bytes_text").as_str(), "5.7 KB");
    assert_eq!(totals.get("files").as_u64(), 2);
    assert_eq!(totals.get("tier1_items").as_u64(), 2);
    assert_eq!(totals.get("named_items").as_u64(), 0);
    let left_out = plan.get("not_planned");
    assert_eq!(left_out.get("tier1_targets").as_u64(), 0);
    assert_eq!(left_out.get("tier2_targets").as_u64(), 2);
    assert_eq!(left_out.get("tier2_bytes").as_u64(), 3700);
    assert!(plan.get("next").as_str().contains("Nothing was removed"));

    assert_eq!(fixture.snapshot(), before, "making a plan changed the tree");
}

#[test]
fn the_plan_has_exactly_the_documented_members() {
    let fixture = workspace("plan-members");

    let plan = report("plan", fixture.root(), &[]);

    assert_eq!(
        plan.keys(),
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
            "plan_id",
            "totals",
            "items",
            "not_planned",
            "visited",
            "pruned",
            "errors",
            "error_samples",
            "entry_limit_reached",
            "time_limit_reached",
            "next",
            "caution",
        ]
    );
    let item = &plan.get("items").as_list()[0];
    assert_eq!(
        item.keys(),
        [
            "number",
            "path",
            "kind",
            "rule",
            "source",
            "tier",
            "why",
            "size",
            "size_text",
            "files",
            "newest_write",
            "idle_days",
            "manifest",
            "description",
            "regenerate",
            "volume_serial",
            "file_id"
        ]
    );
    assert_eq!(item.get("kind").as_str(), "folder");
    assert_eq!(item.get("rule").as_str(), "node_modules");
    assert_eq!(item.get("manifest").as_str(), "package.json");
    assert_eq!(item.get("idle_days").as_u64(), 100);
    assert!(item.get("newest_write").as_u64() > 0);
    assert_eq!(plan.get("top").as_u64(), 50);
}

#[test]
fn every_item_carries_what_identifies_its_folder_on_disk() {
    let fixture = workspace("plan-identity");

    let plan = report("plan", fixture.root(), &["--as-of", "2000000000"]);

    let listed = plan.get("items").as_list();
    let file_id = |item: &Value| item.get("file_id").as_str().to_string();
    for item in listed {
        assert!(item.get("volume_serial").as_u64() > 0);
        assert!(
            !file_id(item).is_empty() && file_id(item).bytes().all(|byte| byte.is_ascii_digit()),
            "file_id is not a number written as text: {}",
            file_id(item)
        );
    }
    // Two folders on one volume are two different files on disk.
    assert_eq!(
        listed[0].get("volume_serial"),
        listed[1].get("volume_serial")
    );
    assert_ne!(file_id(&listed[0]), file_id(&listed[1]));

    let id = plan.get("plan_id").as_str();
    assert_eq!(id.len(), 64);
    assert!(id.bytes().all(|byte| byte.is_ascii_hexdigit()));
}

#[test]
fn the_plan_id_changes_when_a_planned_folder_changes() {
    let fixture = workspace("plan-id");
    let id = |fixture: &Fixture| {
        let plan = report("plan", fixture.root(), &["--as-of", "2000000000"]);
        plan.get("plan_id").as_str().to_string()
    };

    let first = id(&fixture);
    let again = id(&fixture);
    // A change outside the planned folders leaves the plan as it was.
    fixture.file("loose/notes.txt", 50);
    fixture.age("loose/notes.txt", 100);
    let after_unrelated_change = id(&fixture);
    // One more file inside a planned folder is another plan.
    fixture.file("shop/dist/extra.js", 10);
    fixture.age("shop/dist/extra.js", 100);
    let after_change_inside = id(&fixture);
    // So is the same folder made anew: same path and size, another folder.
    fs::remove_dir_all(fixture.path("shop/dist")).expect("the test removes its own folder");
    fixture.file("shop/dist/bundle.js", 800);
    fixture.file("shop/dist/extra.js", 10);
    fixture.age("shop/dist/bundle.js", 100);
    fixture.age("shop/dist/extra.js", 100);
    let after_replacement = id(&fixture);

    assert_eq!(first, again);
    assert_eq!(first, after_unrelated_change);
    assert_ne!(first, after_change_inside);
    assert_ne!(after_change_inside, after_replacement);
}

#[test]
fn a_named_tier_2_leftover_joins_the_plan() {
    let fixture = workspace("plan-named");
    let named = fixture.path("site/node_modules");
    // Letter case and the kind of slash do not matter.
    let written = text(&named).replace('\\', "/").to_uppercase();

    let run = run_plan(fixture.root(), &["--include", &written]);

    assert_eq!(run.status, Some(0), "stderr: {}", run.stderr);
    let plan = parse_json(&run.stdout);
    assert_eq!(
        items(&plan, fixture.root()),
        [
            "1 shop/node_modules tier-1 1 5000 1",
            "2 site/node_modules named 2 3000 1",
            "3 shop/dist tier-1 1 800 1",
        ]
    );
    let named_item = &plan.get("items").as_list()[1];
    assert_eq!(
        named_item.get("why").as_list(),
        [Value::Text("active".to_string())]
    );
    assert_eq!(plan.get("totals").get("named_items").as_u64(), 1);
    assert_eq!(plan.get("totals").get("tier1_items").as_u64(), 2);
    assert_eq!(plan.get("not_planned").get("tier2_targets").as_u64(), 1);

    // Naming a folder that is tier 1 anyway changes nothing but its source.
    let tier1 = fixture.path("shop/dist");
    let both = run_plan(
        fixture.root(),
        &["--include", text(&tier1), "--include", text(&named)],
    );
    assert_eq!(parse_json(&both.stdout).get("items").as_list().len(), 3);
}

#[test]
fn a_named_folder_that_is_not_a_leftover_is_refused() {
    let fixture = workspace("plan-refused");
    let refused = [
        // A source folder.
        fixture.path("shop/src"),
        // A project, not a leftover in it.
        fixture.path("shop"),
        // A folder inside a leftover.
        fixture.path("shop/node_modules/a"),
        fixture.path("not-here"),
        fixture.root().to_path_buf(),
    ];

    for folder in refused {
        let run = run_plan(fixture.root(), &["--include", text(&folder)]);

        assert_eq!(run.status, Some(3), "{}", folder.display());
        assert_eq!(run.stdout, "", "{}", folder.display());
        assert!(
            run.stderr.starts_with("error: the plan was not made: "),
            "{}",
            run.stderr
        );
        assert!(
            !run.stderr.contains("plan-refused"),
            "an argument was echoed: {}",
            run.stderr
        );
    }
}

#[test]
fn top_plans_the_largest_tier_1_leftovers_and_counts_the_rest() {
    let fixture = workspace("plan-top");
    let named = fixture.path("loose/tmp");

    let one = report("plan", fixture.root(), &["--top", "1"]);
    let one_and_named = run_plan(fixture.root(), &["--top", "1", "--include", text(&named)]);

    assert_eq!(
        items(&one, fixture.root()),
        ["1 shop/node_modules tier-1 1 5000 1"]
    );
    let left_out = one.get("not_planned");
    assert_eq!(left_out.get("tier1_targets").as_u64(), 1);
    assert_eq!(left_out.get("tier1_bytes").as_u64(), 800);
    // A named folder is planned whatever the limit.
    assert_eq!(
        items(&parse_json(&one_and_named.stdout), fixture.root()),
        [
            "1 shop/node_modules tier-1 1 5000 1",
            "2 loose/tmp named 2 700 1",
        ]
    );
}

#[test]
fn a_plan_can_be_saved_and_is_never_overwritten() {
    let fixture = workspace("plan-save");
    fixture.dir("saved");
    let scanned = fixture.path("shop");
    let file = fixture.path("saved/plan.json");

    let first = run_plan(&scanned, &["--save", text(&file)]);
    let again = run_plan(&scanned, &["--save", text(&file)]);

    assert_eq!(first.status, Some(0), "stderr: {}", first.stderr);
    assert_eq!(fs::read(&file).unwrap(), first.stdout.as_bytes());
    assert_eq!(again.status, Some(1));
    assert_eq!(again.stdout, "");
}

#[test]
fn a_scan_cut_short_plans_only_what_it_fully_read() {
    let fixture = workspace("plan-time");

    let plan = report("plan", fixture.root(), &["--max-seconds", "0"]);

    assert_eq!(plan.get("status").as_str(), "partial");
    assert!(plan.get("time_limit_reached").as_bool());
    assert!(plan.get("items").as_list().is_empty());
}

#[test]
fn invalid_arguments_are_refused_with_empty_stdout() {
    let fixture = workspace("plan-arguments");
    let root = text(fixture.root());
    let refused: [&[&str]; 7] = [
        &["plan"],
        &["plan", root],
        &["plan", root, root, "--json"],
        &["plan", root, "--json", "--include"],
        &["plan", root, "--json", "--stale-days", "3"],
        // Only `plan` takes --include.
        &["dev", "scan", root, "--json", "--include", root],
        // There is no command that acts on a plan.
        &["apply", root, "--json"],
    ];

    for arguments in refused {
        let run = cleandrive(arguments);

        assert_eq!(run.status, Some(2), "arguments: {arguments:?}");
        assert_eq!(run.stdout, "", "arguments: {arguments:?}");
        assert!(!run.stderr.is_empty(), "arguments: {arguments:?}");
    }
}
