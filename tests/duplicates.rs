//! `duplicates`: files that hold the same bytes. Generated folder trees in,
//! a JSON report, stderr, exit status and an unchanged tree out.

mod support;

use std::ffi::OsStr;

use support::{Fixture, Value, cleandrive, relative, report};

/// SHA-256 of `pattern(3000, 251)` and of `pattern(300_000, 253)`, computed
/// with another program (Python's hashlib).
const SMALL_DIGEST: &str = "e8ca4bf83f56152c01649f88bd7c91b15ae8137d9a709572e04fae55894ea75e";
const BIG_DIGEST: &str = "4e1a8e43ea922cf1473f6e9cf4734a2cbf55c5a2dddc031ecce80550c857c208";

/// Bytes that count up and wrap at `modulus`, so no two blocks are alike.
fn pattern(length: usize, modulus: usize) -> Vec<u8> {
    (0..length).map(|index| (index % modulus) as u8).collect()
}

/// Each group as `size copies wasted: file, file`.
fn groups(report: &Value, root: &std::path::Path) -> Vec<String> {
    report
        .get("groups")
        .as_list()
        .iter()
        .map(|group| {
            let files: Vec<String> = group
                .get("files")
                .as_list()
                .iter()
                .map(|file| relative(file.get("path").as_str(), root))
                .collect();
            format!(
                "{} {} {}: {}",
                group.get("size").as_u64(),
                group.get("copies").as_u64(),
                group.get("wasted_bytes").as_u64(),
                files.join(", ")
            )
        })
        .collect()
}

/// Three copies of a small file, two of a big one, files that differ from
/// the big one in a single byte, and files that match nothing.
fn copies(name: &str) -> Fixture {
    let fixture = Fixture::new(name);
    let small = pattern(3000, 251);
    fixture.file_with("a/one.bin", &small);
    fixture.file_with("b/two.bin", &small);
    fixture.file_with("c/three.dat", &small);

    let big = pattern(300_000, 253);
    fixture.file_with("big/first.iso", &big);
    fixture.file_with("big/second.iso", &big);
    // Different in one byte that no sample covers: only reading the whole
    // file tells these two apart from the copies.
    let mut near = big.clone();
    near[100_000] ^= 1;
    fixture.file_with("big/near.iso", &near);
    near[110_000] ^= 1;
    fixture.file_with("big/other.iso", &near);
    // Different in its last byte: the samples already tell it apart.
    let mut ending = big.clone();
    ending[299_999] ^= 1;
    fixture.file_with("big/ending.iso", &ending);

    fixture.file_with("unique.bin", &pattern(5000, 241));
    // Identical, but below the smallest size that is compared.
    fixture.file_with("tiny/x.txt", &pattern(500, 7));
    fixture.file_with("tiny/y.txt", &pattern(500, 7));
    fixture
}

#[test]
fn exact_copies_are_grouped_and_nothing_is_changed() {
    let fixture = copies("duplicates-groups");
    let before = fixture.snapshot();

    let report = report("duplicates", fixture.root(), &["--min-size-kb", "1"]);

    assert_eq!(report.get("command").as_str(), "duplicates");
    assert_eq!(report.get("status").as_str(), "complete");
    // Most wasted space first; the files of a group in path order.
    assert_eq!(
        groups(&report, fixture.root()),
        [
            "300000 2 300000: big/first.iso, big/second.iso",
            "3000 3 6000: a/one.bin, b/two.bin, c/three.dat",
        ]
    );
    let listed = report.get("groups").as_list();
    assert_eq!(listed[0].get("sha256").as_str(), BIG_DIGEST);
    assert_eq!(listed[1].get("sha256").as_str(), SMALL_DIGEST);
    assert_eq!(listed[0].get("wasted_text").as_str(), "293.0 KB");
    assert_eq!(listed[0].get("more_files").as_u64(), 0);

    let totals = report.get("totals");
    assert_eq!(totals.get("groups").as_u64(), 2);
    assert_eq!(totals.get("extra_copies").as_u64(), 3);
    assert_eq!(totals.get("wasted_bytes").as_u64(), 306_000);

    // Nine files are at least 1 KB. `unique.bin` shares its size with no
    // file and is never opened; `ending.iso` is told apart by its samples.
    // The other seven are read in full.
    let read = report.get("read");
    assert_eq!(read.get("candidate_files").as_u64(), 9);
    assert_eq!(read.get("hashed_files").as_u64(), 7);
    assert_eq!(read.get("hashed_bytes").as_u64(), 1_209_000);

    assert_eq!(fixture.snapshot(), before, "the search changed the tree");
}

#[test]
fn the_report_has_exactly_the_documented_members() {
    let fixture = copies("duplicates-members");

    let report = report("duplicates", fixture.root(), &["--min-size-kb", "1"]);

    assert_eq!(
        report.keys(),
        [
            "schema",
            "command",
            "status",
            "root",
            "min_size",
            "min_size_text",
            "top",
            "max_read_bytes",
            "as_of_unix",
            "max_entries",
            "max_seconds",
            "totals",
            "groups",
            "omitted",
            "read",
            "skipped",
            "visited",
            "pruned",
            "errors",
            "error_samples",
            "read_limit_reached",
            "candidate_limit_reached",
            "entry_limit_reached",
            "time_limit_reached",
            "caution",
        ]
    );
    assert_eq!(
        report.get("skipped").keys(),
        [
            "hard_links",
            "changed_files",
            "unverified_sets",
            "unverified_bytes",
            "unverified_text",
            "out_of_time_files"
        ]
    );
    assert_eq!(report.get("min_size").as_u64(), 1024);
    assert_eq!(report.get("top").as_u64(), 30);
    assert_eq!(
        report.get("max_read_bytes").as_u64(),
        20 * 1024 * 1024 * 1024
    );
    assert_eq!(
        report.get("groups").as_list()[0].keys(),
        [
            "size",
            "size_text",
            "copies",
            "wasted_bytes",
            "wasted_text",
            "sha256",
            "files",
            "more_files"
        ]
    );
}

#[test]
fn files_below_the_smallest_size_are_not_compared() {
    let fixture = copies("duplicates-min-size");

    let four_kb = report("duplicates", fixture.root(), &["--min-size-kb", "4"]);
    let default_size = report("duplicates", fixture.root(), &[]);

    assert_eq!(
        groups(&four_kb, fixture.root()),
        ["300000 2 300000: big/first.iso, big/second.iso"]
    );
    assert_eq!(four_kb.get("min_size").as_u64(), 4096);
    // By default only files of 1 MB or more are compared.
    assert!(default_size.get("groups").as_list().is_empty());
    assert_eq!(default_size.get("min_size_text").as_str(), "1.0 MB");
    assert_eq!(default_size.get("read").get("candidate_files").as_u64(), 0);
    assert_eq!(default_size.get("status").as_str(), "complete");
}

#[test]
fn two_names_of_one_file_are_not_duplicates() {
    let fixture = Fixture::new("duplicates-hard-link");
    fixture.file_with("data/model.bin", &pattern(4000, 251));
    fixture.hard_link("data/model.bin", "links/model-again.bin");

    let linked_only = report("duplicates", fixture.root(), &["--min-size-kb", "1"]);

    assert!(linked_only.get("groups").as_list().is_empty());
    assert_eq!(linked_only.get("skipped").get("hard_links").as_u64(), 1);
    assert_eq!(linked_only.get("status").as_str(), "complete");

    // A real copy is found, and the linked file counts once.
    fixture.file_with("copy/model.bin", &pattern(4000, 251));
    let with_copy = report("duplicates", fixture.root(), &["--min-size-kb", "1"]);

    assert_eq!(
        groups(&with_copy, fixture.root()),
        ["4000 2 4000: copy/model.bin, data/model.bin"]
    );
    assert_eq!(with_copy.get("skipped").get("hard_links").as_u64(), 1);
}

#[test]
fn the_read_budget_leaves_large_sets_unverified_and_says_so() {
    let fixture = Fixture::new("duplicates-budget");
    let large = pattern(700 * 1024, 251);
    fixture.file_with("large/a.bin", &large);
    fixture.file_with("large/b.bin", &large);
    let medium = pattern(300 * 1024, 241);
    fixture.file_with("medium/a.bin", &medium);
    fixture.file_with("medium/b.bin", &medium);

    let report = report(
        "duplicates",
        fixture.root(),
        &["--min-size-kb", "1", "--max-read-mb", "1"],
    );

    // The large pair would need 1.4 MB; the medium pair still fits.
    assert_eq!(
        groups(&report, fixture.root()),
        ["307200 2 307200: medium/a.bin, medium/b.bin"]
    );
    let skipped = report.get("skipped");
    assert_eq!(skipped.get("unverified_sets").as_u64(), 1);
    assert_eq!(skipped.get("unverified_bytes").as_u64(), 1_433_600);
    assert_eq!(skipped.get("unverified_text").as_str(), "1.4 MB");
    assert!(report.get("read_limit_reached").as_bool());
    assert_eq!(report.get("status").as_str(), "partial");
    assert_eq!(report.get("read").get("hashed_bytes").as_u64(), 614_400);
}

#[test]
fn the_time_budget_leaves_files_uncompared_and_says_so() {
    let fixture = Fixture::new("duplicates-time");
    let content = pattern(3000, 251);
    fixture.file_with("a.bin", &content);
    fixture.file_with("b.bin", &content);

    // A budget of zero seconds is spent before any file is opened.
    let stopped = report(
        "duplicates",
        fixture.root(),
        &["--min-size-kb", "1", "--max-seconds", "0"],
    );
    let generous = report(
        "duplicates",
        fixture.root(),
        &["--min-size-kb", "1", "--max-seconds", "600"],
    );

    assert!(stopped.get("groups").as_list().is_empty());
    assert_eq!(stopped.get("status").as_str(), "partial");
    assert!(stopped.get("time_limit_reached").as_bool());
    assert_eq!(stopped.get("skipped").get("out_of_time_files").as_u64(), 2);
    assert_eq!(stopped.get("read").get("hashed_files").as_u64(), 0);

    assert_eq!(
        groups(&generous, fixture.root()),
        ["3000 2 3000: a.bin, b.bin"]
    );
    assert_eq!(generous.get("status").as_str(), "complete");
    assert!(!generous.get("time_limit_reached").as_bool());
}

#[test]
fn top_lists_the_most_wasteful_groups_and_sums_the_rest() {
    let fixture = copies("duplicates-top");

    let one = report(
        "duplicates",
        fixture.root(),
        &["--min-size-kb", "1", "--top", "1"],
    );
    let all = report(
        "duplicates",
        fixture.root(),
        &["--min-size-kb", "1", "--top", "0"],
    );

    assert_eq!(
        groups(&one, fixture.root()),
        ["300000 2 300000: big/first.iso, big/second.iso"]
    );
    assert_eq!(one.get("omitted").get("groups").as_u64(), 1);
    assert_eq!(one.get("omitted").get("wasted_bytes").as_u64(), 6000);
    // The totals cover the omitted group as well.
    assert_eq!(one.get("totals").get("groups").as_u64(), 2);
    assert_eq!(one.get("totals").get("wasted_bytes").as_u64(), 306_000);

    assert_eq!(all.get("groups").as_list().len(), 2);
    assert_eq!(all.get("omitted").get("groups").as_u64(), 0);
}

#[test]
fn a_group_lists_at_most_twenty_files_and_counts_the_rest() {
    let fixture = Fixture::new("duplicates-many");
    let content = pattern(2000, 251);
    for copy in 0..22 {
        fixture.file_with(&format!("set/copy-{copy:02}.bin"), &content);
    }
    fixture.age("set/copy-00.bin", 50);

    let report = report("duplicates", fixture.root(), &["--min-size-kb", "1"]);

    let group = &report.get("groups").as_list()[0];
    assert_eq!(group.get("copies").as_u64(), 22);
    assert_eq!(group.get("wasted_bytes").as_u64(), 42_000);
    assert_eq!(group.get("files").as_list().len(), 20);
    assert_eq!(group.get("more_files").as_u64(), 2);
    let first = &group.get("files").as_list()[0];
    assert_eq!(first.keys(), ["path", "idle_days"]);
    assert_eq!(first.get("idle_days").as_u64(), 50);
}

#[test]
fn files_of_windows_and_installed_software_are_left_out() {
    let fixture = Fixture::new("duplicates-protected");
    let content = pattern(3000, 251);
    fixture.file_with("Windows/System32/a.dll", &content);
    fixture.file_with("Windows/System32/b.dll", &content);
    fixture.file_with("Program Files/App/c.dll", &content);
    fixture.file_with("work/a.bin", &content);
    fixture.file_with("work/b.bin", &content);
    let drive = fixture.as_drive();
    let root = drive.root();

    let report = report("duplicates", &root, &["--min-size-kb", "1"]);

    assert_eq!(
        groups(&report, &root),
        ["3000 2 3000: work/a.bin, work/b.bin"]
    );
    assert_eq!(report.get("read").get("candidate_files").as_u64(), 2);
    assert_eq!(report.get("pruned").get("protected").as_u64(), 2);
}

#[test]
fn links_are_never_followed() {
    let fixture = Fixture::new("duplicates-links");
    let content = pattern(3000, 251);
    fixture.file_with("scanned/real/a.bin", &content);
    fixture.file_with("elsewhere/a.bin", &content);
    fixture.junction("scanned/shortcut", "elsewhere");
    let root = fixture.path("scanned");

    let report = report("duplicates", &root, &["--min-size-kb", "1"]);

    assert!(report.get("groups").as_list().is_empty());
    assert_eq!(report.get("pruned").get("links").as_u64(), 1);

    fixture.remove_junction("scanned/shortcut");
}

#[test]
fn a_folder_that_cannot_be_listed_makes_the_report_partial() {
    let fixture = Fixture::new("duplicates-denied");
    let content = pattern(3000, 251);
    fixture.file_with("open/a.bin", &content);
    fixture.file_with("open/b.bin", &content);
    fixture.file_with("closed/c.bin", &content);
    let _ban = fixture.deny_listing("closed");

    let report = report("duplicates", fixture.root(), &["--min-size-kb", "1"]);

    assert_eq!(report.get("status").as_str(), "partial");
    assert_eq!(report.get("errors").get("access_denied").as_u64(), 1);
    assert_eq!(
        groups(&report, fixture.root()),
        ["3000 2 3000: open/a.bin, open/b.bin"]
    );
    assert_eq!(report.get("error_samples").as_list().len(), 1);
}

#[test]
fn the_report_does_not_depend_on_the_number_of_threads() {
    let fixture = copies("duplicates-threads");
    let arguments = |workers: &'static str| {
        vec![
            OsStr::new("duplicates"),
            fixture.root().as_os_str(),
            OsStr::new("--json"),
            OsStr::new("--min-size-kb"),
            OsStr::new("1"),
            OsStr::new("--as-of"),
            OsStr::new("2000000000"),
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
    let fixture = Fixture::new("duplicates-arguments");
    fixture.file("a.bin", 10);
    let root = fixture.root().to_str().unwrap();
    let refused: [&[&str]; 10] = [
        &["duplicates"],
        &["duplicates", "--json"],
        &["duplicates", root],
        &["duplicates", root, root, "--json"],
        &["duplicates", root, "--json", "--min-size-kb", "0"],
        &["duplicates", root, "--json", "--min-size-kb", "1.5"],
        &["duplicates", root, "--json", "--max-read-mb", "0"],
        &["duplicates", root, "--json", "--max-read-mb"],
        &["duplicates", root, "--json", "--top", "-1"],
        // An option of another command.
        &["duplicates", root, "--json", "--stale-days", "3"],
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
    let fixture = Fixture::new("duplicates-missing");
    let missing = fixture.path("not-here");

    let run = cleandrive([
        OsStr::new("duplicates"),
        missing.as_os_str(),
        OsStr::new("--json"),
    ]);

    assert_eq!(run.status, Some(3));
    assert_eq!(run.stdout, "");
    assert!(run.stderr.starts_with("error: folder refused: "));
}
