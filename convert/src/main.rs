//! Turns ordered1 files into repositories. The command line reads only those.
#![forbid(unsafe_code)]

mod carry;
mod old;

use knotrail_cli::{Result, FORMAT};
use old::Old;
use std::env;

const HELP: &str = r#"Turn an older Knotrail file into a repository

  knotrail-convert FILE NEW_REPOSITORY [ROOT]

FILE is an ordered1 snapshot or journal. It is only read. Every revision becomes
a commit on the branch main, up to ROOT or else to the head of the journal."#;

fn run(args: &[&str]) -> Result<serde_json::Value> {
    let (file, to, root) = match args {
        [file, to] => (file, to, None),
        [file, to, root] => (file, to, Some(old::digest(root)?)),
        _ => return Err(HELP.into()),
    };
    let mut report = carry::carry_over(&Old::open(file)?, root, to)?;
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
