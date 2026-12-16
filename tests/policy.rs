//! Policy files: `.cleandrive.toml` of the user and of folders, and the
//! `policy` command.

mod support;

use std::path::Path;

use support::{Fixture, Value, cleandrive, cleandrive_in, cleandrive_with_environment, parse_json};

const OLD: u64 = 400;

fn text(path: &Path) -> &str {
    path.to_str().expect("a Unicode path")
}

/// An idle, version-controlled project whose leftovers are tier 1.
fn project(fixture: &Fixture, name: &str) {
    fixture.dir(&format!("{name}/.git"));
    fixture.file(&format!("{name}/package.json"), 30);
    fixture.file(&format!("{name}/src/index.js"), 50);
    fixture.file(&format!("{name}/node_modules/pkg/index.js"), 700);
    fixture.file(&format!("{name}/dist/bundle.js"), 300);
}

fn scan(root: &Path, extra: &[&str]) -> Value {
    let mut arguments = vec!["dev", "scan", text(root), "--json"];
    arguments.extend_from_slice(extra);
    let run = cleandrive(&arguments);
    assert_eq!(run.status, Some(0), "stderr: {}", run.stderr);
    parse_json(&run.stdout)
}

/// Each target as `relative-path tier why...`.
fn tiers(report: &Value, root: &Path) -> Vec<String> {
    let mut rows: Vec<String> = report
        .get("targets")
        .as_list()
        .iter()
        .map(|target| {
            let path = target.get("path").as_str();
            let relative = path
                .strip_prefix(text(root))
                .unwrap_or(path)
                .trim_start_matches('\\')
                .replace('\\', "/");
            let why: Vec<&str> = target
                .get("why")
                .as_list()
                .iter()
                .map(Value::as_str)
                .collect();
            format!(
                "{relative} {} {}",
                target.get("tier").as_u64(),
                why.join(",")
            )
        })
        .collect();
    rows.sort();
    rows
}

#[test]
fn a_projects_own_policy_keeps_its_leftovers_out_of_tier_1() {
    let fixture = Fixture::new("policy-keep");
    project(&fixture, "shop");
    project(&fixture, "site");
    fixture.file_with(
        "shop/.cleandrive.toml",
        b"# the dist folder is published by hand\nkeep = [\"dist\"]\n",
    );
    fixture.age_all(OLD);

    let report = scan(fixture.root(), &[]);
    assert_eq!(
        tiers(&report, fixture.root()),
        [
            "shop/dist 2 kept-by-policy",
            "shop/node_modules 1 regenerable,version-controlled,idle",
            "site/dist 1 regenerable,version-controlled,idle",
            "site/node_modules 1 regenerable,version-controlled,idle",
        ]
    );
    let policy = report.get("policy");
    let files: Vec<&str> = policy
        .get("files")
        .as_list()
        .iter()
        .map(Value::as_str)
        .collect();
    assert_eq!(files, [text(&fixture.path("shop/.cleandrive.toml"))]);

    // A plan leaves it out, and refuses it when it is named.
    let plan = cleandrive(["plan", text(fixture.root()), "--json"]);
    assert_eq!(plan.status, Some(0), "{}", plan.stderr);
    let planned: Vec<String> = parse_json(&plan.stdout)
        .get("items")
        .as_list()
        .iter()
        .map(|item| item.get("path").as_str().to_string())
        .collect();
    assert!(!planned.contains(&text(&fixture.path("shop/dist")).to_string()));
    assert_eq!(planned.len(), 3);
    let named = cleandrive([
        "plan",
        text(fixture.root()),
        "--json",
        "--include",
        text(&fixture.path("shop/dist")),
    ]);
    assert_eq!(named.status, Some(3));
    assert!(
        named.stderr.contains("kept by a policy file"),
        "{}",
        named.stderr
    );
}

#[test]
fn the_users_policy_keeps_folders_anywhere() {
    let fixture = Fixture::new("policy-user");
    project(&fixture, "work/legacy-app");
    project(&fixture, "work/new-app");
    fixture.age_all(OLD);
    fixture.file_with(
        "home/.cleandrive.toml",
        b"keep = [\"legacy-app\", '**/new-app/dist']\n",
    );
    let user_policy = fixture.path("home/.cleandrive.toml");

    let run = cleandrive_with_environment(
        ["dev", "scan", text(&fixture.path("work")), "--json"],
        &[("CLEANDRIVE_USER_POLICY", &user_policy)],
        &[],
    );
    assert_eq!(run.status, Some(0), "{}", run.stderr);
    let report = parse_json(&run.stdout);
    assert_eq!(
        tiers(&report, &fixture.path("work")),
        [
            "legacy-app/dist 2 kept-by-policy",
            "legacy-app/node_modules 2 kept-by-policy",
            "new-app/dist 2 kept-by-policy",
            "new-app/node_modules 1 regenerable,version-controlled,idle",
        ]
    );
    assert_eq!(report.get("policy").get("keep").as_u64(), 2);
}

#[test]
fn a_root_policy_sets_the_idle_period_and_ignores_folders() {
    let fixture = Fixture::new("policy-root");
    project(&fixture, "work/shop");
    project(&fixture, "work/archive/old-shop");
    fixture.age_all(40);
    fixture.file_with(
        "work/.cleandrive.toml",
        b"inactive_days = 60\nignore = [\"archive\"]\nunknown_key = 1\n",
    );
    let work = fixture.path("work");

    let report = scan(&work, &[]);
    assert_eq!(report.get("inactive_days").as_u64(), 60);
    assert_eq!(
        tiers(&report, &work),
        ["shop/dist 2 active", "shop/node_modules 2 active"]
    );
    assert_eq!(report.get("pruned").get("ignored_by_policy").as_u64(), 1);
    let warnings = report.get("policy").get("warnings").as_list();
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].as_str().contains("unknown_key"), "{warnings:?}");

    // An option still wins over the policy.
    let report = scan(&work, &["--inactive-days", "30"]);
    assert_eq!(report.get("inactive_days").as_u64(), 30);
    assert_eq!(
        tiers(&report, &work),
        [
            "shop/dist 1 regenerable,version-controlled,idle",
            "shop/node_modules 1 regenerable,version-controlled,idle",
        ]
    );

    // A scan of a folder below still finds the policy above it.
    let report = scan(&fixture.path("work/shop"), &[]);
    assert_eq!(report.get("inactive_days").as_u64(), 60);
}

#[test]
fn usage_takes_its_stale_period_from_the_policy() {
    let fixture = Fixture::new("policy-usage");
    fixture.file("data/old.bin", 4096);
    fixture.file_with("data/.cleandrive.toml", b"stale_days = 365\n");
    let run = cleandrive(["usage", text(&fixture.path("data")), "--json"]);
    assert_eq!(run.status, Some(0), "{}", run.stderr);
    let report = parse_json(&run.stdout);
    assert_eq!(report.get("stale_days").as_u64(), 365);
    assert!(report.find("policy").is_some());
}

#[test]
fn a_broken_policy_stops_a_scan_or_keeps_what_lies_below_it() {
    let fixture = Fixture::new("policy-broken");
    project(&fixture, "work/shop");
    project(&fixture, "work/site");
    fixture.file_with("work/site/.cleandrive.toml", b"keep = [\"dist\"\n");
    fixture.age_all(OLD);

    // A broken file in a project keeps everything below it.
    let report = scan(&fixture.path("work"), &[]);
    let rows = tiers(&report, &fixture.path("work"));
    assert!(
        rows.contains(&"site/dist 2 policy-unreadable".to_string()),
        "{rows:?}"
    );
    assert!(rows.contains(&"site/node_modules 2 policy-unreadable".to_string()));
    assert!(rows.contains(&"shop/dist 1 regenerable,version-controlled,idle".to_string()));

    // A broken file at or above the root stops the scan, naming the line.
    fixture.file_with(
        "work/.cleandrive.toml",
        b"inactive_days = 30\nkeep = 'dist'\n",
    );
    let run = cleandrive(["dev", "scan", text(&fixture.path("work")), "--json"]);
    assert_eq!(run.status, Some(2));
    assert_eq!(run.stdout, "");
    assert!(run.stderr.contains("line 2"), "{}", run.stderr);
    assert!(run.stderr.contains(".cleandrive.toml"), "{}", run.stderr);
}

#[test]
fn the_policy_command_shows_the_policy_and_checks_budgets() {
    let fixture = Fixture::new("policy-command");
    fixture.file("work/big/blob.bin", 3000);
    fixture.file("work/small/note.txt", 10);
    fixture.file_with(
        "work/.cleandrive.toml",
        b"inactive_days = 45\nkeep = [\"keep-me\"]\n\n[budgets]\n\"big\" = \"1 KB\"\nsmall = \"1 GB\"\nmissing = 100\n",
    );
    let work = fixture.path("work");

    let shown = cleandrive(["policy", "--json", text(&work)]);
    assert_eq!(shown.status, Some(0), "{}", shown.stderr);
    let report = parse_json(&shown.stdout);
    assert!(report.get("valid").as_bool());
    assert_eq!(report.get("inactive_days").get("value").as_u64(), 45);
    assert_eq!(report.get("inactive_days").get("from").as_str(), "policy");
    assert_eq!(report.get("stale_days").get("value").as_u64(), 180);
    assert_eq!(report.get("stale_days").get("from").as_str(), "default");
    assert_eq!(
        report.get("keep").as_list()[0].get("pattern").as_str(),
        "keep-me"
    );
    let budgets = report.get("budgets").as_list();
    assert_eq!(budgets.len(), 3);
    assert!(!budgets[0].get("checked").as_bool());
    assert_eq!(
        budgets[0].get("folder").as_str(),
        text(&fixture.path("work/big"))
    );

    let checked = cleandrive(["policy", "--json", text(&work), "--check-budgets"]);
    assert_eq!(checked.status, Some(4), "{}", checked.stderr);
    let report = parse_json(&checked.stdout);
    assert_eq!(report.get("over_budget").as_u64(), 1);
    assert_eq!(report.get("status").as_str(), "partial");
    let budgets = report.get("budgets").as_list();
    assert_eq!(budgets[0].get("bytes").as_u64(), 3000);
    assert!(budgets[0].get("over").as_bool());
    assert_eq!(budgets[0].get("over_by_bytes").as_u64(), 3000 - 1024);
    assert!(!budgets[1].get("over").as_bool());
    assert_eq!(budgets[2].get("status").as_str(), "refused");

    // Without a folder, the current folder is used.
    let here = cleandrive_in(&fixture.path("work/small"), ["policy", "--json"]);
    assert_eq!(here.status, Some(0), "{}", here.stderr);
    let report = parse_json(&here.stdout);
    let files = report.get("files").as_list();
    assert_eq!(
        files[0].as_str(),
        text(&fixture.path("work/.cleandrive.toml"))
    );

    // A broken file is reported, with exit status 3.
    fixture.file_with("work/.cleandrive.toml", b"inactive_days = 0\n");
    let broken = cleandrive(["policy", "--json", text(&work)]);
    assert_eq!(broken.status, Some(3));
    let report = parse_json(&broken.stdout);
    assert!(!report.get("valid").as_bool());
    assert!(
        report.get("error").as_str().contains("line 1"),
        "{report:?}"
    );
}

#[test]
fn apply_skips_a_folder_that_a_policy_now_keeps() {
    let fixture = Fixture::new("policy-apply");
    project(&fixture, "scanned/shop");
    fixture.age_all(OLD);
    fixture.dir("holding");
    let plan_file = fixture.path("plan.json");
    let made = cleandrive([
        "plan",
        text(&fixture.path("scanned")),
        "--json",
        "--save",
        text(&plan_file),
    ]);
    assert_eq!(made.status, Some(0), "{}", made.stderr);
    let plan = parse_json(&made.stdout);
    let plan_id = plan.get("plan_id").as_str().to_string();
    let numbers: Vec<String> = plan
        .get("items")
        .as_list()
        .iter()
        .filter(|item| item.get("path").as_str().ends_with("node_modules"))
        .map(|item| item.get("number").as_u64().to_string())
        .collect();
    assert_eq!(numbers.len(), 1);

    // After the plan was made, the project keeps its node_modules.
    fixture.file_with(
        "scanned/shop/.cleandrive.toml",
        b"keep = [\"node_modules\"]\n",
    );
    let run = cleandrive([
        "apply",
        text(&plan_file),
        "--plan-id",
        &plan_id,
        "--items",
        &numbers[0],
        "--json",
        "--holding",
        text(&fixture.path("holding")),
        "--log",
        text(&fixture.path("log.jsonl")),
        "--confirm",
    ]);
    assert_eq!(run.status, Some(0), "{}", run.stderr);
    assert!(
        run.stdout
            .contains("a policy file (.cleandrive.toml) keeps this folder"),
        "{}",
        run.stdout
    );
    assert!(
        fixture
            .path("scanned/shop/node_modules/pkg/index.js")
            .exists()
    );
}
