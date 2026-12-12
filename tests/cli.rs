//! Observable contract of the scaffold: argv in, stdout/stderr/exit status out.

use std::process::{Command, Output};

fn cleandrive(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cleandrive"))
        .args(arguments)
        .output()
        .expect("the cleandrive binary should start")
}

fn stdout_text(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("stdout should be UTF-8")
}

#[test]
fn version_is_one_stdout_line_and_nothing_on_stderr() {
    let output = cleandrive(&["--version"]);

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        stdout_text(&output),
        format!("cleandrive {}\n", env!("CARGO_PKG_VERSION"))
    );
    assert!(output.stderr.is_empty());
}

#[test]
fn help_goes_to_stdout_and_states_that_nothing_is_deleted() {
    let output = cleandrive(&["--help"]);

    assert_eq!(output.status.code(), Some(0));
    assert!(stdout_text(&output).contains("never deletes or changes files"));
    assert!(output.stderr.is_empty());
}

#[test]
fn every_other_invocation_is_refused_with_empty_stdout() {
    let refused: [&[&str]; 8] = [
        &[],
        &["scan"],
        &["clean"],
        &["clean", "--tier", "1", "--yes"],
        &["dev", "clean"],
        &["apply"],
        &["--version", "--yes"],
        &["--unknown"],
    ];

    for arguments in refused {
        let output = cleandrive(arguments);

        assert_eq!(output.status.code(), Some(2), "arguments: {arguments:?}");
        assert!(output.stdout.is_empty(), "arguments: {arguments:?}");
        assert!(!output.stderr.is_empty(), "arguments: {arguments:?}");
    }
}

#[test]
fn a_refused_argument_is_not_echoed_back() {
    let marker = "do-not-echo-7f3a";
    let output = cleandrive(&[marker]);

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).expect("stderr should be UTF-8");
    assert!(!stderr.contains(marker));
}
