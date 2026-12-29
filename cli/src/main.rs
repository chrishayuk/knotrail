//! Local, bounded commands over the graphs of a repository.
#![forbid(unsafe_code)]

mod view;

use knotrail_cli::{
    answer,
    change::{self, Repoint},
    live,
    repository::{count, Opened},
    Result, FORMAT,
};
use serde_json::Value;
use std::env;

const HELP: &str = r#"Knotrail · persistent computational graphs

  knotrail demo NEW_REPOSITORY
  knotrail inspect REPOSITORY [COMMIT]
  knotrail verify REPOSITORY COMMIT
  knotrail query REPOSITORY COMMIT VISITS 'MATCH (s {id:1})-[:FEEDS]->(t) RETURN t.id'
  knotrail view REPOSITORY COMMIT OUTPUT.html
  knotrail repoint REPOSITORY COMMIT SOURCE SLOT TARGET BRANCH
  knotrail log REPOSITORY COMMIT [MOST]
  knotrail show REPOSITORY COMMIT ID
  knotrail diff REPOSITORY COMMIT COMMIT
  knotrail reach REPOSITORY COMMIT ID
  knotrail why REPOSITORY COMMIT ID INPUT
  knotrail audit REPOSITORY [COMMIT] STEPS
  knotrail forget-results REPOSITORY [--i-have-a-copy]
  knotrail live                          (experimental, lists its commands)

COMMIT is a branch, or a commit by at least its first four digits.
verify needs all 64 digits. Only demo, repoint, forget-results and live write.
forget-results drops all saved results and says first what that means. repoint publishes on a branch that ends at
COMMIT, or begins a new one there. Slots start at zero. knotrail-convert turns
the snapshots and journals of earlier versions into repositories. See docs/cli.md."#;

fn run(args: &[&str]) -> Result<Value> {
    match args {
        ["demo", file] => change::demo(file),
        ["inspect", file] => Opened::read(file)?.inspect(),
        ["inspect", file, at] => answer::summary(&Opened::read(file)?.at(at)?),
        ["verify", file, at] => Opened::read(file)?.verify_one(at),
        ["query", file, at, visits, text] => {
            answer::query(&Opened::read(file)?.at(at)?, visits, text)
        }
        ["view", file, at, out] => view::view(file, at, out),
        ["repoint", file, at, source, slot, target, branch] => {
            let edit = Repoint {
                source,
                slot,
                target,
            };
            edit.publish(file, at, branch)
        }
        ["log", file, at] => Opened::read(file)?.log(at, None),
        ["log", file, at, most] => Opened::read(file)?.log(at, Some(count(most)?)),
        ["show", file, at, node] => Opened::read(file)?.show(at, node),
        ["diff", file, from, to] => Opened::read(file)?.diff(from, to),
        ["reach", file, at, node] => Opened::read(file)?.reach(at, node),
        ["why", file, at, node, input] => Opened::read(file)?.why(at, node, input),
        ["audit", file, steps] => {
            let most = count(steps)?;
            Opened::audited(file, most, |all| all.audit_all(most))
        }
        ["audit", file, at, steps] => {
            let most = count(steps)?;
            Opened::audited(file, most, |all| all.audit(at, most))
        }
        ["forget-results", file] => change::forget_results(file, false),
        ["forget-results", file, change::COPIED] => change::forget_results(file, true),
        ["live", rest @ ..] => live::run(rest),
        _ => Err(HELP.into()),
    }
}
fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [] | ["--help" | "-h" | "help"] => println!("{HELP}"),
        ["live"] | ["live", "--help" | "-h" | "help"] => println!("{}", live::HELP),
        ["--version" | "-V"] => println!("knotrail {}", env!("CARGO_PKG_VERSION")),
        _ => match run(&args) {
            Ok(mut said) => {
                said["format"] = FORMAT.into();
                println!("{said}");
            }
            Err(e) => {
                eprintln!("knotrail: {e}");
                std::process::exit(1);
            }
        },
    }
}
