//! `archive`: a generated project packed without its leftovers, checked,
//! read back by Windows' own `tar`, and moved to the Recycle Bin and back.

mod support;

use std::fs;
use std::path::Path;
use std::process::Command;

use support::{Fixture, Run, Value, cleandrive, parse_json};

fn text(path: &Path) -> &str {
    path.to_str().expect("a Unicode path")
}

/// A version-controlled project with leftovers and an empty folder.
fn project(name: &str) -> Fixture {
    let fixture = Fixture::new(name);
    fixture.file_with("work/shop/package.json", b"{\"name\":\"shop\"}\n");
    fixture.file_with(
        "work/shop/src/index.js",
        "console.log('hello');\n".repeat(400).as_bytes(),
    );
    fixture.file_with(
        "work/shop/src/notes \u{e9}t\u{e9}.txt",
        b"accents in the name\n",
    );
    let mut state = 99_u32;
    let noise: Vec<u8> = (0..60_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect();
    fixture.file_with("work/shop/assets/photo.jpg", &noise);
    fixture.file_with("work/shop/.git/HEAD", b"ref: refs/heads/main\n");
    fixture.file_with("work/shop/.git/config", b"[core]\n");
    fixture.file("work/shop/node_modules/pkg/index.js", 5000);
    fixture.file("work/shop/dist/bundle.js", 3000);
    fixture.dir("work/shop/empty");
    fixture.age_all(90);
    fixture.dir("out");
    fixture
}

fn archive(fixture: &Fixture, extra: &[&str]) -> Run {
    let shop = fixture.path("work/shop");
    let out = fixture.path("out");
    let log = fixture.path("removals.jsonl");
    let mut arguments = vec![
        "archive",
        text(&shop),
        "--json",
        "--to",
        text(&out),
        "--log",
        text(&log),
    ];
    arguments.extend_from_slice(extra);
    cleandrive(&arguments)
}

fn report(run: &Run) -> Value {
    assert_eq!(run.status, Some(0), "stderr: {}", run.stderr);
    parse_json(&run.stdout)
}

#[test]
fn a_dry_run_lists_what_would_be_packed_and_writes_nothing() {
    let fixture = project("archive-dry");
    let before = fixture.snapshot();
    let planned = report(&archive(&fixture, &[]));
    assert!(planned.get("dry_run").as_bool());
    let packs = planned.get("packs");
    assert_eq!(packs.get("files").as_u64(), 6);
    assert_eq!(packs.get("empty_folders").as_u64(), 1);
    let left_out = planned.get("left_out");
    assert_eq!(left_out.get("leftovers").as_u64(), 2);
    assert_eq!(left_out.get("bytes").as_u64(), 8000);
    assert!(!planned.get("result").get("written").as_bool());
    assert!(planned.get("archive").as_str().ends_with(".zip"));
    assert_eq!(fixture.snapshot(), before);
}

#[test]
fn the_archive_is_checked_and_windows_tar_reads_back_the_same_files() {
    let fixture = project("archive-confirm");
    let done = report(&archive(&fixture, &["--confirm"]));
    let result = done.get("result");
    assert!(result.get("written").as_bool());
    assert!(result.get("verified").as_bool());
    assert_eq!(result.get("verified_entries").as_u64(), 7);
    let zip = done.get("archive").as_str().to_string();
    assert!(Path::new(&zip).is_file());
    assert!(!Path::new(&format!("{zip}.partial")).exists());
    assert!(!done.get("original").get("moved").as_bool());
    assert!(fixture.path("work/shop/node_modules").exists());

    let extracted = fixture.path("extracted");
    fs::create_dir_all(&extracted).unwrap();
    let tar = Command::new("tar")
        .args(["-xf", &zip, "-C", text(&extracted)])
        .output()
        .expect("tar should start");
    assert!(tar.status.success(), "{tar:?}");
    for file in [
        "src/index.js",
        "src/notes \u{e9}t\u{e9}.txt",
        "assets/photo.jpg",
        "package.json",
        ".git/HEAD",
        ".git/config",
    ] {
        let original = fs::read(fixture.path(&format!("work/shop/{file}"))).unwrap();
        let copy = fs::read(fixture.path(&format!("extracted/shop/{file}"))).unwrap();
        assert_eq!(original, copy, "{file}");
    }
    assert!(fixture.path("extracted/shop/empty").is_dir());
    assert!(!fixture.path("extracted/shop/node_modules").exists());
    assert!(!fixture.path("extracted/shop/dist").exists());
    let written = |path: &Path| fs::metadata(path).unwrap().modified().unwrap();
    let difference = written(&fixture.path("work/shop/src/index.js"))
        .duration_since(written(&fixture.path("extracted/shop/src/index.js")))
        .unwrap_or_else(|error| error.duration());
    assert!(difference.as_secs() <= 2, "{difference:?}");

    // A second archive the same day gets a new name.
    let again = report(&archive(&fixture, &["--confirm"]));
    assert_ne!(again.get("archive").as_str(), zip);
}

#[test]
fn leftovers_can_be_packed_too() {
    let fixture = project("archive-leftovers");
    let done = report(&archive(&fixture, &["--confirm", "--include-leftovers"]));
    assert_eq!(done.get("packs").get("files").as_u64(), 8);
    assert_eq!(done.get("left_out").get("leftovers").as_u64(), 0);
}

#[test]
fn the_original_moves_only_when_the_archive_holds_all_of_it() {
    let fixture = project("archive-move");
    fixture.dir("elsewhere");
    fixture.junction("work/shop/linked", "elsewhere");
    let refused = report(&archive(&fixture, &["--confirm", "--move-original"]));
    assert!(refused.get("result").get("written").as_bool());
    let original = refused.get("original");
    assert!(!original.get("moved").as_bool());
    assert!(
        original.get("reason").as_str().contains("lacks"),
        "{original:?}"
    );
    assert_eq!(refused.get("not_packed").get("links").as_u64(), 1);
    assert!(fixture.path("work/shop/src/index.js").exists());
    fixture.remove_junction("work/shop/linked");

    fixture.file_with("work/.cleandrive.toml", b"keep = [\"shop\"]\n");
    let kept = report(&archive(&fixture, &["--confirm", "--move-original"]));
    assert!(
        kept.get("original")
            .get("reason")
            .as_str()
            .contains("policy")
    );
    assert!(fixture.path("work/shop").exists());
    fs::remove_file(fixture.path("work/.cleandrive.toml")).unwrap();

    // Now it moves to the Recycle Bin, and restore puts it back.
    let moved = report(&archive(&fixture, &["--confirm", "--move-original"]));
    let original = moved.get("original");
    assert!(original.get("moved").as_bool(), "{original:?}");
    assert!(!fixture.path("work/shop").exists());
    let entry = original.get("log_entry").as_u64().to_string();
    let log = fixture.path("removals.jsonl");
    let restored = cleandrive([
        "restore",
        "--entry",
        &entry,
        "--json",
        "--log",
        text(&log),
        "--confirm",
    ]);
    assert_eq!(restored.status, Some(0), "{}", restored.stderr);
    assert!(fixture.path("work/shop/node_modules/pkg/index.js").exists());
    assert!(fixture.path("work/shop/src/index.js").exists());
}

#[test]
fn archive_refuses_what_it_should_not_do() {
    let fixture = project("archive-refuse");
    let shop = fixture.path("work/shop");
    let inside = fixture.path("work/shop/src");
    for (arguments, status) in [
        (vec!["archive", text(&shop)], 2),
        (vec!["archive", text(&shop), "--json", "--move-original"], 2),
        (
            vec!["archive", text(&shop), "--json", "--to", text(&inside)],
            3,
        ),
        (vec!["archive", "C:/Windows", "--json"], 3),
    ] {
        let run = cleandrive(&arguments);
        assert_eq!(run.status, Some(status), "{arguments:?}: {}", run.stderr);
        assert_eq!(run.stdout, "");
    }
}
