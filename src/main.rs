//! CleanDrive: read-only disk evidence for people and their agents.
//!
//! The Rust preview only reads: directory listings, volume facts and, for
//! the duplicate search alone, file contents. It has no command that
//! deletes, moves or changes anything. The one thing it can write is a new
//! file for a report, when `--save` names it.
//!
//! Module owners:
//! - `cli`: arguments, exit status, stdout and stderr.
//! - `scope`: which folder may be scanned at all.
//! - `entry`: what a directory entry is (file, folder, link, placeholder).
//! - `rules`: which folder names are development leftovers, and which
//!   locations are protected.
//! - `manifest`: which files show that a project can rebuild a target.
//! - `budget`: the time limit of one run.
//! - `walk`: the bounded traversal and the evidence it notes on the way.
//! - `tier`: turns that evidence into a review priority.
//! - `survey`: the walk of a whole tree for folder, file and category sizes.
//! - `caches`: where tools keep their caches, and the tool folders of a
//!   user profile.
//! - `category`: which kind of file an extension stands for.
//! - `duplicates`: which files hold the same bytes.
//! - `sha256`: the digest that proves two files are the same.
//! - `plan`: which leftovers go into a removal plan. Making a plan removes
//!   nothing.
//! - `report`: the JSON documents.
//! - `json`: reading JSON, for saved reports and for MCP requests.
//! - `diff`: what changed between two saved reports.
//! - `mcp`: the same commands as tools of a Model Context Protocol server.
//! - `volume`: drive kinds, free space and file identity. The only module
//!   that calls Windows directly, and the only one allowed to use `unsafe`.

#[cfg(not(windows))]
compile_error!("the CleanDrive Rust preview currently supports Windows only");

mod budget;
mod caches;
mod category;
mod cli;
mod diff;
mod duplicates;
mod entry;
mod json;
mod manifest;
mod mcp;
mod plan;
mod report;
mod rules;
mod scope;
mod sha256;
mod survey;
mod tier;
mod volume;
mod walk;

use std::process::ExitCode;

fn main() -> ExitCode {
    cli::run(std::env::args_os().skip(1).collect())
}
