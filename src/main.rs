//! CleanDrive: read-only disk evidence for people and their agents.
//!
//! Every command but two only reads: directory listings, volume facts and,
//! for the duplicate search alone, file contents. `apply` and `restore`
//! move approved folders into the Recycle Bin or a holding folder and back,
//! and only when told to with `--confirm`. Nothing deletes anything. Besides
//! those moves and their log, the one thing written is a report that
//! `--save` names.
//!
//! Module owners:
//! - `cli`: arguments, exit status, stdout and stderr.
//! - `scope`: which folder may be scanned at all.
//! - `entry`: what a directory entry is (file, folder, link, placeholder).
//! - `rules`: which folder names are development leftovers, and which
//!   locations are protected.
//! - `manifest`: which files show that a project can rebuild a target.
//! - `agents`: what coding agents keep in the user profile.
//! - `budget`: the time limit of one run.
//! - `walk`: the bounded traversal and the evidence it notes on the way.
//! - `toolchains`: installed versions of compilers, runtimes and extensions.
//! - `tier`: turns that evidence into a review priority.
//! - `survey`: the walk of a whole tree for folder, file and category sizes.
//! - `caches`: where tools keep their caches, and the tool folders of a
//!   user profile.
//! - `category`: which kind of file an extension stands for.
//! - `duplicates`: which files hold the same bytes.
//! - `sha256`: the digest that proves two files are the same.
//! - `plan`: which leftovers go into a removal plan. Making a plan removes
//!   nothing.
//! - `removal`: moving approved plan items into the Recycle Bin or a
//!   holding folder, the log of moves, and putting them back.
//! - `system`: the current user's identity and the programs holding files
//!   open. Like `volume`, it calls Windows directly and may use `unsafe`.
//! - `repos`: what Git knows about a working copy, read from `.git`.
//! - `gitobject`: Git's object store, read to compare the index with the
//!   last commit.
//! - `sha1`: Git's name for a file's content, to tell whether it changed.
//! - `report`: the JSON documents.
//! - `json`: reading JSON, for saved reports and for MCP requests.
//! - `diff`: what changed between two saved reports.
//! - `mcp`: the same commands as tools of a Model Context Protocol server.
//! - `virtualdisks`: WSL and Docker virtual disks, and Docker's own usage.
//! - `volume`: drive kinds, free space and file identity. The only module
//!   that calls Windows directly, and the only one allowed to use `unsafe`.

#[cfg(not(windows))]
compile_error!("the CleanDrive Rust preview currently supports Windows only");

mod agents;
mod archive;
mod budget;
mod caches;
mod category;
mod cli;
mod compress;
mod diff;
mod duplicates;
mod entry;
mod explain;
mod gitobject;
mod guard;
mod history;
mod json;
mod manifest;
mod mcp;
mod plan;
mod policy;
mod removal;
mod report;
mod repos;
mod rules;
mod scope;
mod setup;
mod sha1;
mod sha256;
mod survey;
mod system;
mod tier;
mod toolchains;
mod virtualdisks;
mod volume;
mod walk;
mod winspace;
mod zip;

use std::process::ExitCode;

fn main() -> ExitCode {
    cli::run(std::env::args_os().skip(1).collect())
}
