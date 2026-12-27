//! Turns older files into repositories. The command line reads only those.
#![forbid(unsafe_code)]

mod carry;
mod old;
mod repository;

use knotrail::ordered2::{Recognised, Repository};
use knotrail_cli::{Result, FORMAT};
use old::Old;
use std::{env, path::Path};

const HELP: &str = r#"Turn an older Knotrail file into a repository

  knotrail-convert FILE NEW_REPOSITORY [ROOT]

FILE is only read. It can be an ordered1 snapshot or journal. Then every revision
becomes a commit on the branch main, up to ROOT or else to the head of the
journal.

Or it is a repository that v0.4 to v0.8 wrote. Then the new one has the same
commits, branches and notes. No other program may write to the old one meanwhile.
Saved sessions are not converted. They stay in the old file, and are listed."#;

fn is_older(file: &str) -> bool {
    Repository::recognise(Path::new(file)).is_ok_and(|what| what == Recognised::Older)
}

fn run(args: &[&str]) -> Result<serde_json::Value> {
    let (file, to, root) = match args {
        [file, to] => (file, to, None),
        [file, to, root] => (file, to, Some(old::digest(root)?)),
        _ => return Err(HELP.into()),
    };
    // A journal can have the tables of a repository too, and is one of ordered1.
    let mut report = match (Old::open(file), root) {
        (Err(_), None) if is_older(file) => repository::convert(file, to)?,
        (old, root) => carry::carry_over(&old?, root, to)?,
    };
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
