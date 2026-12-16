//! `repos`: what Git knows about each working copy. Real repositories are
//! made with the `git` executable in generated folders, and CleanDrive's
//! answer is compared with `git status`. Nothing in them may change,
//! `.git` included.

mod support;

use std::fs;
use std::path::Path;
use std::process::Command;

use support::{Fixture, Value, cleandrive, relative, report};

fn git(folder: &Path, arguments: &[&str]) -> String {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "init.defaultBranch=main",
            "-c",
            "core.autocrlf=false",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(arguments)
        .current_dir(folder)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .output()
        .expect("git should start");
    assert!(output.status.success(), "git {arguments:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Counts of `git status --porcelain`: changed, deleted, untracked, from
/// the working-tree column.
fn git_status(folder: &Path) -> (u64, u64, u64) {
    let status = git(
        folder,
        &[
            "status",
            "--porcelain",
            "--untracked-files=all",
            "--no-renames",
        ],
    );
    let mut counts = (0, 0, 0);
    for line in status.lines() {
        let code = line.as_bytes();
        match (code[0], code[1]) {
            (b'?', b'?') => counts.2 += 1,
            (_, b'M') => counts.0 += 1,
            (_, b'D') => counts.1 += 1,
            _ => {}
        }
    }
    counts
}

/// Files that differ between the last commit and the index.
fn git_staged(folder: &Path) -> u64 {
    git(folder, &["diff", "--cached", "--name-only", "--no-renames"])
        .lines()
        .count() as u64
}

fn row<'a>(report: &'a Value, root: &Path, path: &str) -> &'a Value {
    report
        .get("repositories")
        .as_list()
        .iter()
        .find(|row| relative(row.get("path").as_str(), root) == path)
        .unwrap_or_else(|| panic!("no repository {path}"))
}

fn counts(row: &Value) -> (u64, u64, u64) {
    (
        row.get("changed_files").as_u64(),
        row.get("deleted_files").as_u64(),
        row.get("untracked_files").as_u64(),
    )
}

/// A repository with a commit, a remote it was pushed to, and ignore rules.
fn pushed_repository(fixture: &Fixture) {
    fixture.dir("remote.git");
    git(&fixture.path("remote.git"), &["init", "--bare", "-q"]);
    fixture.file("scanned/app/src/main.js", 300);
    fixture.file("scanned/app/README.md", 100);
    fixture.file("scanned/app/notes.txt", 50);
    fixture.file_with("scanned/app/.gitignore", b"node_modules/\n*.log\n");
    let app = fixture.path("scanned/app");
    git(&app, &["init", "-q"]);
    git(&app, &["add", "."]);
    git(&app, &["commit", "-q", "-m", "first"]);
    git(
        &app,
        &[
            "remote",
            "add",
            "origin",
            fixture.path("remote.git").to_str().unwrap(),
        ],
    );
    git(&app, &["push", "-q", "-u", "origin", "main"]);
    // Ignored, so neither untracked nor counted.
    fixture.file("scanned/app/node_modules/x/index.js", 900);
    fixture.file("scanned/app/debug.log", 10);
}

#[test]
fn a_clean_pushed_repository_is_reported_clean_and_nothing_changes() {
    let fixture = Fixture::new("repos-clean");
    pushed_repository(&fixture);
    let root = fixture.path("scanned");
    let before = fixture.snapshot();

    let report = report("repos", &root, &[]);

    assert_eq!(report.get("command").as_str(), "repos");
    assert_eq!(report.get("status").as_str(), "complete");
    let app = row(&report, &root, "app");
    assert_eq!(app.get("kind").as_str(), "repository");
    assert_eq!(app.get("summary").as_str(), "clean-and-pushed");
    assert_eq!(app.get("branch").as_str(), "main");
    assert_eq!(app.get("upstream").as_str(), "origin/main");
    assert_eq!(app.get("remote_state").as_str(), "same");
    assert_eq!(counts(app), (0, 0, 0));
    assert_eq!(counts(app), git_status(&fixture.path("scanned/app")));
    assert_eq!(app.get("tracked_files").as_u64(), 4);
    assert!(app.get("git_bytes").as_u64() > 0);
    assert_eq!(app.get("head").as_str().len(), 12);

    assert_eq!(
        fixture.snapshot(),
        before,
        "repos changed something, .git included"
    );
}

#[test]
fn changed_deleted_and_untracked_files_match_git_status() {
    let fixture = Fixture::new("repos-dirty");
    pushed_repository(&fixture);
    let app = fixture.path("scanned/app");
    // Changed with another size, changed with the same size, deleted,
    // touched but unchanged, and two new files, one in a new folder.
    fixture.file("scanned/app/src/main.js", 301);
    fs::write(app.join("README.md"), vec![b'y'; 100]).unwrap();
    fs::remove_file(app.join("notes.txt")).unwrap();
    fixture.age("scanned/app/.gitignore", 3);
    fixture.file("scanned/app/new.txt", 20);
    fixture.file("scanned/app/docs/guide.md", 30);
    let expected = git_status(&app);
    assert_eq!(expected, (2, 1, 2));
    let root = fixture.path("scanned");

    let report = report("repos", &root, &[]);

    let row = row(&report, &root, "app");
    assert_eq!(counts(row), expected);
    assert_eq!(row.get("untracked_bytes").as_u64(), 50);
    assert_eq!(row.get("summary").as_str(), "uncommitted-work");
    assert_eq!(report.get("totals").get("uncommitted_work").as_u64(), 1);
}

#[test]
fn staged_changes_are_counted_from_loose_and_packed_objects() {
    let fixture = Fixture::new("repos-staged");
    pushed_repository(&fixture);
    let app = fixture.path("scanned/app");
    for index in 0..30 {
        fixture.file(&format!("scanned/app/lib/file{index}.js"), 200 + index);
    }
    git(&app, &["add", "."]);
    git(&app, &["commit", "-q", "-m", "more files"]);
    // Stage a change, a deletion and a new file; leave the tree as staged.
    fixture.file("scanned/app/lib/file3.js", 999);
    fixture.file("scanned/app/staged-new.txt", 12);
    git(&app, &["add", "lib/file3.js", "staged-new.txt"]);
    git(&app, &["rm", "-q", "lib/file4.js"]);
    let root = fixture.path("scanned");
    assert_eq!(git_staged(&app), 3);

    let loose = report("repos", &root, &[]);
    let row_loose = row(&loose, &root, "app");
    assert_eq!(row_loose.get("staged_files").as_u64(), 3);
    assert_eq!(counts(row_loose), git_status(&app));
    assert_eq!(row_loose.get("summary").as_str(), "uncommitted-work");

    // Packed into one pack with deltas, the answer must be the same.
    git(&app, &["gc", "-q", "--aggressive"]);
    assert!(
        !fixture
            .path("scanned/app/.git/objects/pack")
            .read_dir()
            .unwrap()
            .next()
            .is_none()
    );
    let packed = support::report("repos", &root, &[]);
    assert_eq!(row(&packed, &root, "app").get("staged_files").as_u64(), 3);

    // Committed, nothing is staged any more.
    git(&app, &["commit", "-q", "-m", "staged work"]);
    let committed = support::report("repos", &root, &[]);
    assert_eq!(
        row(&committed, &root, "app").get("staged_files").as_u64(),
        0
    );
    assert_eq!(git_staged(&app), 0);
}

#[test]
fn unpushed_stashed_and_local_only_work_is_named() {
    let fixture = Fixture::new("repos-states");
    pushed_repository(&fixture);
    let app = fixture.path("scanned/app");
    fixture.file("scanned/app/src/more.js", 40);
    git(&app, &["add", "."]);
    git(&app, &["commit", "-q", "-m", "not pushed"]);

    fixture.file("scanned/stash/a.txt", 10);
    let stash = fixture.path("scanned/stash");
    git(&stash, &["init", "-q"]);
    git(&stash, &["add", "."]);
    git(&stash, &["commit", "-q", "-m", "first"]);
    fixture.file("scanned/stash/a.txt", 11);
    git(&stash, &["stash", "-q"]);

    fixture.file("scanned/local/a.txt", 10);
    let local = fixture.path("scanned/local");
    git(&local, &["init", "-q"]);
    git(&local, &["add", "."]);
    git(&local, &["commit", "-q", "-m", "first"]);
    let root = fixture.path("scanned");

    let report = report("repos", &root, &[]);

    let app_row = row(&report, &root, "app");
    assert_eq!(app_row.get("summary").as_str(), "unpushed");
    assert_eq!(app_row.get("remote_state").as_str(), "not-known");
    let stash_row = row(&report, &root, "stash");
    assert_eq!(stash_row.get("summary").as_str(), "stashed-work");
    assert_eq!(stash_row.get("stashes").as_u64(), 1);
    assert_eq!(
        row(&report, &root, "local").get("summary").as_str(),
        "local-only"
    );
    // What needs a person comes first.
    let order: Vec<&str> = report
        .get("repositories")
        .as_list()
        .iter()
        .map(|row| row.get("summary").as_str())
        .collect();
    assert_eq!(order, ["stashed-work", "unpushed", "local-only"]);

    // After a push the commit is known to the remote.
    git(&app, &["push", "-q"]);
    let pushed = support::report("repos", &root, &[]);
    assert_eq!(
        row(&pushed, &root, "app").get("summary").as_str(),
        "clean-and-pushed"
    );
}

#[test]
fn worktrees_are_found_and_a_missing_one_is_reported() {
    let fixture = Fixture::new("repos-worktree");
    pushed_repository(&fixture);
    let app = fixture.path("scanned/app");
    git(
        &app,
        &["worktree", "add", "-q", "-b", "feature", "../feature"],
    );
    git(&app, &["worktree", "add", "-q", "-b", "gone", "../gone"]);
    fixture.file("scanned/feature/wip.txt", 15);
    fs::remove_dir_all(fixture.path("scanned/gone")).unwrap();
    let root = fixture.path("scanned");

    let report = report("repos", &root, &[]);

    let feature = row(&report, &root, "feature");
    assert_eq!(feature.get("kind").as_str(), "worktree");
    assert_eq!(feature.get("branch").as_str(), "feature");
    assert_eq!(
        relative(feature.get("main_repository").as_str(), &root),
        "app"
    );
    assert_eq!(
        counts(feature),
        git_status(&fixture.path("scanned/feature"))
    );
    assert_eq!(feature.get("untracked_files").as_u64(), 1);
    let listed = row(&report, &root, "app").get("worktrees").as_list();
    let exists: Vec<(String, bool)> = listed
        .iter()
        .map(|worktree| {
            (
                relative(worktree.get("path").as_str(), &root),
                worktree.get("exists").as_bool(),
            )
        })
        .collect();
    assert_eq!(
        exists,
        [("feature".to_string(), true), ("gone".to_string(), false)]
    );
    assert_eq!(
        report.get("totals").get("stale_worktree_entries").as_u64(),
        1
    );
    assert_eq!(report.get("totals").get("worktrees").as_u64(), 1);
}

#[test]
fn line_endings_count_as_a_change_only_without_conversion() {
    let fixture = Fixture::new("repos-crlf");
    fixture.file_with("scanned/app/a.txt", b"one\ntwo\n");
    let app = fixture.path("scanned/app");
    git(&app, &["init", "-q"]);
    git(&app, &["add", "."]);
    git(&app, &["commit", "-q", "-m", "first"]);
    // CRLF in the file, LF in Git.
    fs::write(app.join("a.txt"), b"one\r\ntwo\r\n").unwrap();
    let root = fixture.path("scanned");

    // The repository says not to convert: Git sees a change.
    git(&app, &["config", "core.autocrlf", "false"]);
    let without = report("repos", &root, &[]);
    assert_eq!(counts(row(&without, &root, "app")), (1, 0, 0));
    assert_eq!(counts(row(&without, &root, "app")), git_status(&app));

    // With conversion, as a checkout on Windows usually has, it is the same file.
    git(&app, &["config", "core.autocrlf", "true"]);
    let with = support::report("repos", &root, &[]);
    assert_eq!(counts(row(&with, &root, "app")), (0, 0, 0));
}

#[test]
fn invalid_arguments_and_refused_folders_give_no_report() {
    let fixture = Fixture::new("repos-arguments");
    let root = fixture.root().to_str().unwrap().to_string();
    for arguments in [
        vec!["repos"],
        vec!["repos", &root],
        vec!["repos", &root, "--json", "--stale-days", "3"],
    ] {
        let run = cleandrive(&arguments);
        assert_eq!(run.status, Some(2), "{arguments:?}");
        assert_eq!(run.stdout, "");
    }
    let missing = fixture.path("not-here");
    let run = cleandrive(["repos", missing.to_str().unwrap(), "--json"]);
    assert_eq!(run.status, Some(3));
}
