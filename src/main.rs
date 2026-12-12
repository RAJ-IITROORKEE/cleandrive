//! CleanDrive: read-only disk evidence for people and their agents.
//!
//! The Rust preview only reads directory listings. It has no command that
//! deletes, moves or changes anything.
//!
//! Module owners:
//! - `cli`: arguments, exit status, stdout and stderr.
//! - `scope`: which folder may be scanned at all.
//! - `entry`: what a directory entry is (file, folder, link, placeholder).
//! - `rules`: which folder names are development leftovers.
//! - `walk`: the bounded traversal.
//! - `report`: the JSON document.

#[cfg(not(windows))]
compile_error!("the CleanDrive Rust preview currently supports Windows only");

mod cli;
mod entry;
mod report;
mod rules;
mod scope;
mod walk;

use std::process::ExitCode;

fn main() -> ExitCode {
    cli::run(std::env::args_os().skip(1).collect())
}
