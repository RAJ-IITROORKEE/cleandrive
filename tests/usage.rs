//! `usage`: where the space is. Generated folder trees in, a JSON report,
//! stderr, exit status and an unchanged tree out.

mod support;

use std::ffi::OsStr;

use support::{Fixture, Value, cleandrive, relative, report};

/// `relative/path`, size and every other wanted member of each row.
fn rows(report: &Value, list: &str, root: &std::path::Path, members: &[&str]) -> Vec<String> {
    report
        .get(list)
        .as_list()
        .iter()
        .map(|row| {
            let mut text = relative(row.get("path").as_str(), root);
            for member in members {
                match row.get(member) {
                    Value::Number(number) => text.push_str(&format!(" {number}")),
                    Value::Bool(flag) => text.push_str(&format!(" {flag}")),
                    Value::Text(word) => text.push_str(&format!(" {word}")),
                    other => panic!("unexpected member {member}: {other:?}"),
                }
            }
            text
        })
        .collect()
}

fn small_tree(name: &str) -> Fixture {
    let fixture = Fixture::new(name);
    fixture.file("top.txt", 2000);
    fixture.file("a/x.bin", 3000);
    fixture.file("a/b/y.bin", 1000);
    fixture.file("c/z.log", 4000);
    fixture
}

#[test]
fn folders_add_up_everything_below_them_and_changes_nothing() {
    let fixture = small_tree("usage-folders");
    let before = fixture.snapshot();

    let report = report("usage", fixture.root(), &[]);

    assert_eq!(report.get("command").as_str(), "usage");
    assert_eq!(report.get("status").as_str(), "complete");
    assert_eq!(
        report.get("root").as_str(),
        fixture.root().to_str().unwrap()
    );
    let totals = report.get("totals");
    assert_eq!(totals.get("files").as_u64(), 4);
    assert_eq!(totals.get("bytes").as_u64(), 10_000);
    assert_eq!(totals.get("bytes_text").as_str(), "9.8 KB");
    // Largest first, equal sizes in path order: size, files, depth, share.
    assert_eq!(
        rows(
            &report,
            "folders",
            fixture.root(),
            &["size", "files", "depth", "share_percent", "protected"]
        ),
        [
            "a 4000 2 1 40 false",
            "c 4000 1 1 40 false",
            "a/b 1000 1 2 10 false",
        ]
    );
    assert_eq!(report.get("visited").get("directories").as_u64(), 4);
    assert_eq!(report.get("visited").get("entries").as_u64(), 7);

    assert_eq!(fixture.snapshot(), before, "the scan changed the tree");
}

#[test]
fn the_report_has_exactly_the_documented_members() {
    let fixture = small_tree("usage-members");

    let report = report("usage", fixture.root(), &[]);

    assert_eq!(
        report.keys(),
        [
            "schema",
            "command",
            "status",
            "root",
            "stale_days",
            "as_of_unix",
            "top",
            "folder_depth",
            "max_entries",
            "max_seconds",
            "totals",
            "folders",
            "largest_files",
            "stale_files",
            "stale_totals",
            "by_category",
            "visited",
            "pruned",
            "protected_locations",
            "errors",
            "error_samples",
            "entry_limit_reached",
            "time_limit_reached",
            "caution",
        ]
    );
    assert_eq!(report.get("max_seconds"), &Value::Null);
    assert!(!report.get("time_limit_reached").as_bool());
    assert_eq!(
        report.get("folders").as_list()[0].keys(),
        [
            "path",
            "size",
            "size_text",
            "files",
            "depth",
            "idle_days",
            "share_percent",
            "protected"
        ]
    );
    assert_eq!(report.get("schema").as_u64(), 1);
    assert_eq!(report.get("stale_days").as_u64(), 180);
    assert_eq!(report.get("top").as_u64(), 30);
    assert_eq!(report.get("folder_depth").as_u64(), 3);
    assert_eq!(
        report.get("largest_files").as_list()[0].keys(),
        [
            "path",
            "size",
            "size_text",
            "category",
            "idle_days",
            "protected"
        ]
    );
}

#[test]
fn folder_depth_limits_the_rows_and_not_the_sums() {
    let fixture = small_tree("usage-depth");

    let one_level = report("usage", fixture.root(), &["--folder-depth", "1"]);
    let no_levels = report("usage", fixture.root(), &["--folder-depth", "0"]);

    assert_eq!(
        rows(&one_level, "folders", fixture.root(), &["size", "files"]),
        ["a 4000 2", "c 4000 1"]
    );
    assert!(no_levels.get("folders").as_list().is_empty());
    assert_eq!(no_levels.get("totals").get("bytes").as_u64(), 10_000);
    assert_eq!(no_levels.get("totals").get("files").as_u64(), 4);
}

#[test]
fn largest_files_are_ranked_and_every_file_is_counted_by_kind() {
    let fixture = small_tree("usage-largest");
    fixture.file("media/movie.MP4", 6000);
    fixture.file("media/pack.zip", 5000);

    let report = report("usage", fixture.root(), &["--top", "3"]);

    assert_eq!(
        rows(
            &report,
            "largest_files",
            fixture.root(),
            &["size", "category"]
        ),
        [
            "media/movie.MP4 6000 video",
            "media/pack.zip 5000 archive",
            "c/z.log 4000 log-or-dump",
        ]
    );
    // `--top` limits the folder rows as well.
    assert_eq!(report.get("folders").as_list().len(), 3);

    let by_category = report.get("by_category");
    assert_eq!(
        by_category.keys(),
        ["video", "archive", "log-or-dump", "document", "other"]
    );
    let other = by_category.get("other");
    assert_eq!(other.get("files").as_u64(), 2);
    assert_eq!(other.get("bytes").as_u64(), 4000);
    assert_eq!(other.get("bytes_text").as_str(), "3.9 KB");
    let counted: u64 = by_category
        .keys()
        .iter()
        .map(|kind| by_category.get(kind).get("bytes").as_u64())
        .sum();
    assert_eq!(counted, report.get("totals").get("bytes").as_u64());
}

#[test]
fn stale_files_are_the_large_ones_not_written_for_long() {
    let fixture = Fixture::new("usage-stale");
    fixture.file("old.zip", 5000);
    fixture.file("recent.zip", 6000);
    fixture.file("images/mid.iso", 3000);
    fixture.file("fresh.txt", 100);
    fixture.age("old.zip", 400);
    fixture.age("recent.zip", 10);
    fixture.age("images/mid.iso", 200);

    let default_age = report("usage", fixture.root(), &[]);
    let stricter = report("usage", fixture.root(), &["--stale-days", "300"]);

    assert_eq!(
        rows(
            &default_age,
            "stale_files",
            fixture.root(),
            &["size", "category", "idle_days"]
        ),
        [
            "old.zip 5000 archive 400",
            "images/mid.iso 3000 disk-image 200"
        ]
    );
    assert_eq!(
        default_age.get("stale_files").as_list()[0].keys(),
        ["path", "size", "size_text", "category", "idle_days"]
    );
    assert_eq!(
        rows(&stricter, "stale_files", fixture.root(), &["size"]),
        ["old.zip 5000"]
    );
    assert_eq!(stricter.get("stale_days").as_u64(), 300);

    // The totals cover every stale file, not only the listed ones.
    let totals = default_age.get("stale_totals");
    assert_eq!(totals.get("files").as_u64(), 2);
    assert_eq!(totals.get("bytes").as_u64(), 8000);
    let archives = default_age.get("by_category").get("archive");
    assert_eq!(archives.get("files").as_u64(), 2);
    assert_eq!(archives.get("bytes").as_u64(), 11_000);
    assert_eq!(archives.get("stale_files").as_u64(), 1);
    assert_eq!(archives.get("stale_bytes").as_u64(), 5000);
    assert_eq!(archives.get("stale_text").as_str(), "4.9 KB");
}

#[test]
fn stale_totals_count_files_that_did_not_fit_in_the_list() {
    let fixture = Fixture::new("usage-stale-totals");
    for file in 0..9 {
        fixture.file(&format!("old/dump-{file}.dmp"), 1000 + file);
    }
    fixture.age_all(365);

    let report = report("usage", fixture.root(), &["--top", "2"]);

    assert_eq!(report.get("stale_files").as_list().len(), 2);
    assert_eq!(report.get("stale_totals").get("files").as_u64(), 9);
    assert_eq!(report.get("stale_totals").get("bytes").as_u64(), 9036);
}

#[test]
fn as_of_moves_the_moment_ages_are_measured_from() {
    let fixture = Fixture::new("usage-as-of");
    fixture.file("report.pdf", 2000);
    // The file was written just now; seen from the year 2999 it is stale.
    let report = report("usage", fixture.root(), &["--as-of", "32472144000"]);

    assert_eq!(report.get("as_of_unix").as_u64(), 32_472_144_000);
    let stale = report.get("stale_files").as_list();
    assert_eq!(stale.len(), 1);
    assert!(stale[0].get("idle_days").as_u64() > 300_000);
}

#[test]
fn windows_and_installed_software_are_measured_and_flagged() {
    let fixture = Fixture::new("usage-protected");
    fixture.file("Windows/System32/big.dll", 9000);
    fixture.file("Users/alice/AppData/Local/cache.bin", 7000);
    fixture.file("Users/alice/projects/old.zip", 5000);
    fixture.file("work/new.txt", 100);
    fixture.age_all(900);
    let drive = fixture.as_drive();
    let root = drive.root();

    let report = report("usage", &root, &["--folder-depth", "1"]);

    assert_eq!(report.get("totals").get("bytes").as_u64(), 21_100);
    assert_eq!(
        rows(&report, "folders", &root, &["size", "protected"]),
        ["Users 12000 false", "Windows 9000 true", "work 100 false"]
    );
    assert_eq!(
        rows(&report, "largest_files", &root, &["size", "protected"]),
        [
            "Windows/System32/big.dll 9000 true",
            "Users/alice/AppData/Local/cache.bin 7000 true",
            "Users/alice/projects/old.zip 5000 false",
            "work/new.txt 100 false",
        ]
    );
    // Every file is 900 days old, but only the unprotected ones are offered.
    assert_eq!(
        rows(&report, "stale_files", &root, &["size"]),
        ["Users/alice/projects/old.zip 5000", "work/new.txt 100"]
    );
    assert_eq!(report.get("stale_totals").get("bytes").as_u64(), 5100);
    // `Windows` at the top of the drive and `AppData` in the profile.
    assert_eq!(report.get("protected_locations").as_u64(), 2);
    assert_eq!(report.get("status").as_str(), "complete");
}

#[test]
fn a_file_windows_marks_as_its_own_is_never_offered_as_stale() {
    let fixture = Fixture::new("usage-os-file");
    fixture.file("swapfile.sys", 8000);
    fixture.file("old.zip", 5000);
    fixture.age_all(900);
    let _os_owned = fixture.mark_os_owned("swapfile.sys");

    let report = report("usage", fixture.root(), &[]);

    assert_eq!(
        rows(
            &report,
            "largest_files",
            fixture.root(),
            &["size", "protected"]
        ),
        ["swapfile.sys 8000 true", "old.zip 5000 false"]
    );
    assert_eq!(
        rows(&report, "stale_files", fixture.root(), &["size"]),
        ["old.zip 5000"]
    );
}

#[test]
fn links_are_counted_and_never_followed() {
    let fixture = Fixture::new("usage-links");
    fixture.file("scanned/real/a.bin", 1000);
    fixture.file("elsewhere/huge.bin", 50_000);
    fixture.junction("scanned/shortcut", "elsewhere");
    let root = fixture.path("scanned");

    let report = report("usage", &root, &[]);

    assert_eq!(report.get("totals").get("bytes").as_u64(), 1000);
    assert_eq!(report.get("pruned").get("links").as_u64(), 1);
    assert_eq!(rows(&report, "folders", &root, &["size"]), ["real 1000"]);
    assert_eq!(report.get("status").as_str(), "complete");

    fixture.remove_junction("scanned/shortcut");
}

#[test]
fn a_folder_that_cannot_be_listed_makes_the_report_partial() {
    let fixture = Fixture::new("usage-denied");
    fixture.file("open/a.bin", 1000);
    fixture.file("closed/b.bin", 2000);
    let _ban = fixture.deny_listing("closed");

    let report = report("usage", fixture.root(), &[]);

    assert_eq!(report.get("status").as_str(), "partial");
    assert_eq!(report.get("errors").get("access_denied").as_u64(), 1);
    assert_eq!(report.get("totals").get("bytes").as_u64(), 1000);
    let samples = report.get("error_samples").as_list();
    assert_eq!(samples.len(), 1);
    assert_eq!(
        relative(samples[0].get("path").as_str(), fixture.root()),
        "closed"
    );
    assert_eq!(samples[0].get("error").as_str(), "access_denied");
}

#[test]
fn the_entry_budget_stops_the_walk_and_says_so() {
    let fixture = Fixture::new("usage-budget");
    for folder in 0..40 {
        for file in 0..10 {
            fixture.file(&format!("f{folder:02}/sub/n{file}.txt"), 10);
        }
    }

    let report = report(
        "usage",
        fixture.root(),
        &["--max-entries", "100", "--workers", "1"],
    );

    assert_eq!(report.get("status").as_str(), "partial");
    assert!(report.get("entry_limit_reached").as_bool());
    assert!(report.get("errors").get("unvisited_directories").as_u64() > 0);
    assert!(report.get("totals").get("files").as_u64() < 400);
}

#[test]
fn the_time_budget_stops_the_walk_and_says_so() {
    let fixture = small_tree("usage-time");

    // A budget of zero seconds is spent once the first folder is listed.
    let stopped = report("usage", fixture.root(), &["--max-seconds", "0"]);
    let generous = report("usage", fixture.root(), &["--max-seconds", "600"]);

    assert_eq!(stopped.get("status").as_str(), "partial");
    assert!(stopped.get("time_limit_reached").as_bool());
    assert!(!stopped.get("entry_limit_reached").as_bool());
    assert_eq!(stopped.get("max_seconds").as_u64(), 0);
    // Only `top.txt` in the root was seen; `a` and `c` were never listed.
    assert_eq!(stopped.get("totals").get("bytes").as_u64(), 2000);
    assert_eq!(
        stopped.get("errors").get("unvisited_directories").as_u64(),
        2
    );

    assert_eq!(generous.get("status").as_str(), "complete");
    assert!(!generous.get("time_limit_reached").as_bool());
    assert_eq!(generous.get("max_seconds").as_u64(), 600);
    assert_eq!(generous.get("totals").get("bytes").as_u64(), 10_000);
}

#[test]
fn a_folder_reports_the_age_of_its_newest_file() {
    let fixture = Fixture::new("usage-folder-age");
    fixture.file("old/a.bin", 100);
    fixture.file("old/deep/b.bin", 100);
    fixture.file("mixed/c.bin", 100);
    fixture.file("mixed/deep/d.bin", 100);
    fixture.age_all(300);
    fixture.age("mixed/deep/d.bin", 12);
    fixture.dir("empty");

    let report = report("usage", fixture.root(), &["--folder-depth", "1"]);

    let age = |name: &str| {
        report
            .get("folders")
            .as_list()
            .iter()
            .find(|folder| relative(folder.get("path").as_str(), fixture.root()) == name)
            .unwrap_or_else(|| panic!("no folder {name}"))
            .get("idle_days")
            .clone()
    };
    assert_eq!(age("old"), Value::Number(300));
    // The newest file anywhere below the folder decides.
    assert_eq!(age("mixed"), Value::Number(12));
    assert_eq!(age("empty"), Value::Null);
}

#[test]
fn the_report_does_not_depend_on_the_number_of_threads() {
    let fixture = Fixture::new("usage-threads");
    for folder in 0..30 {
        for file in 0..8 {
            // Many equal sizes, so the order must come from the paths.
            fixture.file(
                &format!("p{folder:02}/d{}/f{file}.bin", folder % 3),
                500 + file % 3,
            );
        }
    }
    let arguments = |workers: &'static str| {
        vec![
            OsStr::new("usage"),
            fixture.root().as_os_str(),
            OsStr::new("--json"),
            OsStr::new("--as-of"),
            OsStr::new("2000000000"),
            OsStr::new("--top"),
            OsStr::new("12"),
            OsStr::new("--workers"),
            OsStr::new(workers),
        ]
    };

    let one = cleandrive(arguments("1"));
    let many = cleandrive(arguments("8"));

    assert_eq!(one.status, Some(0));
    assert_eq!(one.stdout, many.stdout);
}

#[test]
fn invalid_arguments_are_refused_with_empty_stdout() {
    let fixture = small_tree("usage-arguments");
    let root = fixture.root().to_str().unwrap();
    let refused: [&[&str]; 13] = [
        &["usage"],
        &["usage", "--json"],
        &["usage", root],
        &["usage", root, "--json", "--json"],
        &["usage", root, root, "--json"],
        &["usage", root, "--json", "--top", "0"],
        &["usage", root, "--json", "--top", "1001"],
        &["usage", root, "--json", "--stale-days", "0"],
        &["usage", root, "--json", "--folder-depth", "17"],
        &["usage", root, "--json", "--folder-depth"],
        &["usage", root, "--json", "--top", "5", "--top", "6"],
        // An option of another command.
        &["usage", root, "--json", "--depth", "3"],
        &["usage", root, "--json", "--max-seconds", "86401"],
    ];

    for arguments in refused {
        let run = cleandrive(arguments);

        assert_eq!(run.status, Some(2), "arguments: {arguments:?}");
        assert_eq!(run.stdout, "", "arguments: {arguments:?}");
        assert!(!run.stderr.is_empty(), "arguments: {arguments:?}");
        assert!(!run.stderr.contains(root), "arguments: {arguments:?}");
    }
}

#[test]
fn a_missing_folder_is_refused_without_a_report() {
    let fixture = Fixture::new("usage-missing");
    let missing = fixture.path("not-here");

    let run = cleandrive([
        OsStr::new("usage"),
        missing.as_os_str(),
        OsStr::new("--json"),
    ]);

    assert_eq!(run.status, Some(3));
    assert_eq!(run.stdout, "");
    assert!(run.stderr.starts_with("error: folder refused: "));
}
