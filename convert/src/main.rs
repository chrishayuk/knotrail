//! Turns older files into repositories. The command line reads only those.
#![forbid(unsafe_code)]

mod carry;
mod copy;
mod old;
mod repository;

use copy::Copy;
use knotrail::ordered2::{Failure, Recognised, Repository};
use knotrail_cli::{Result, FORMAT};
use old::Old;
use serde_json::Value;
use std::{env, io::ErrorKind::Interrupted, path::Path};

const HELP: &str = r#"Turn an older Knotrail file into a repository

  knotrail-convert [--journal | --repository] FILE NEW_REPOSITORY [ROOT]

FILE is only read, and no other program may write to it meanwhile. It can be an
ordered1 snapshot or journal. Then every revision becomes a commit on the branch
main, up to ROOT or else to the head of the journal.

Or it is a repository that v0.4 to v0.8 wrote. Then the new one has the same
branches and notes, and every commit that a branch reaches.

If a file holds both, say which to convert. What stays in the old file only is
listed: saved sessions, commits that no branch reaches, and other tables."#;

/// Which part to convert if a file holds both.
const JOURNAL: &str = "--journal";
const REPOSITORY: &str = "--repository";

/// Whether there is a repository of an older version in the file.
fn is_older(file: &str) -> Result<bool> {
    if copy::lacks_index(file) {
        return Err(copy::stopped(file));
    }
    match Repository::recognise(Path::new(file)) {
        Err(Failure::Io(e)) if e.kind() == Interrupted => Err(copy::stopped(file)),
        found => Ok(found.is_ok_and(|what| what == Recognised::Older)),
    }
}
/// The ordered1 file to convert, or None if it is to be the repository.
fn choose(file: &str, part: Option<&str>) -> Result<Option<Old>> {
    let has_repository = is_older(file)?;
    match (part, Old::open(file)) {
        (None, Ok(_)) if has_repository => Err(format!(
            "{file} holds an ordered1 journal and a repository. Convert each into a new \
             repository of its own, one with {JOURNAL} and one with {REPOSITORY} before {file}"
        )),
        (None, Err(_)) | (Some(REPOSITORY), _) if has_repository => Ok(None),
        (Some(REPOSITORY), _) => Err(format!("{file} holds no repository of v0.4 to v0.8")),
        (_, old) => old.map(Some),
    }
}
/// What stays only in the old file, for the report. The other part is known by a
/// table that it always has.
fn left(copy: &Copy, (table, part): (&str, &str)) -> Result<[(&'static str, Value); 3]> {
    Ok([
        (
            "part_left_in_old_file",
            copy.has(table)?.then_some(part).into(),
        ),
        ("sessions_left_in_old_file", copy.sessions()?.into()),
        ("tables_left_in_old_file", copy.foreign()?.into()),
    ])
}
fn run(args: &[&str]) -> Result<Value> {
    let (part, args) = match args {
        [part @ (JOURNAL | REPOSITORY), args @ ..] => (Some(*part), args),
        args => (None, args),
    };
    let (file, to, root) = match args {
        [file, to] => (file, to, None),
        [file, to, root] => (file, to, Some(old::digest(root)?)),
        _ => return Err(HELP.into()),
    };
    let old = choose(file, part)?;
    if Path::new(to).exists() {
        return Err(carry::EXISTS.into());
    }
    // All that can fail comes before the new repository gets its name.
    let (mut report, left) = match old {
        None if root.is_some() => {
            return Err("a repository is converted as a whole, so leave ROOT out".into())
        }
        None => {
            let copy = Copy::of(file, to)?;
            let left = left(&copy, ("qgraph_v1", "journal"))?;
            (repository::convert(file, &copy, to)?, Some(left))
        }
        Some(old) => {
            let left = match old {
                Old::Journal(_) => {
                    let copy = Copy::of(file, to)?;
                    Some(left(&copy, ("ordered2_head", "repository"))?)
                }
                // This is no database.
                Old::Snapshot(_) => None,
            };
            (carry::carry_over(&old, root, to)?, left)
        }
    };
    for (key, value) in left.into_iter().flatten() {
        report[key] = value;
    }
    report["format"] = FORMAT.into();
    Ok(report)
}
fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [] | ["--help" | "-h" | "help"] => println!("{HELP}"),
        _ => match run(&args) {
            Ok(report) => println!("{report}"),
            Err(e) => {
                eprintln!("knotrail-convert: {e}");
                std::process::exit(1);
            }
        },
    }
}
