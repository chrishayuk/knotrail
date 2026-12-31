//! INVENT-001. Public research CLI. No task names, multiplication or power primitive.
use knotrail::{ordered2::*, Id, Pin};
use knotrail_learn::replay::reopen;
use serde::Deserialize;
use serde_json::{json, Value as J};
use std::{
    io::{self, BufRead},
    path::Path,
};
#[path = "invent/language.rs"]
mod language;
#[path = "invent/search.rs"]
mod search;
use language::*;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const BRANCH: &str = "invent";
fn hex(p: Pin) -> String {
    p.iter().map(|b| format!("{b:02x}")).collect()
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Search {
        pin: Option<String>,
        lessons: Vec<[i64; 3]>,
        pool: Vec<[i64; 2]>,
        depth: usize,
        loops: bool,
        guard: bool,
        small: bool,
        commit: bool,
    },
    Promote {
        pin: String,
        id: Id,
        enabled: bool,
    },
    Predict {
        pin: String,
        id: Id,
        inputs: Vec<[i64; 2]>,
    },
    Read {
        pin: String,
    },
}
fn process(path: &Path, req: Request) -> Result<J> {
    let pin = match &req {
        Request::Search { pin, .. } => pin.as_ref(),
        Request::Predict { pin, .. } | Request::Read { pin } | Request::Promote { pin, .. } => {
            Some(pin)
        }
    };
    let mut file = None;
    let mut store = if pin.is_some() {
        let r = Repository::open(path, Durability::Device)?;
        let s = r.load(Verify::Now)?;
        file = Some(r);
        s
    } else {
        if path.exists() {
            return Err("pin required".into());
        }
        Store::new()
    };
    let (parent, lib) = if let Some(p) = pin {
        let g = reopen(&store, p)?;
        (Some(g.commit()), library(&g)?)
    } else {
        (None, vec![])
    };
    let mut report = json!({"ok":true,"parent":pin});
    let edits = match req {
        Request::Search {
            lessons,
            pool,
            depth,
            loops,
            guard,
            small,
            commit,
            ..
        } => {
            let (chosen, stats) =
                search::discover(&lib, &lessons, &pool, loops, guard, depth, small)?;
            report["search"] = stats;
            if !commit {
                return Ok(report);
            }
            let term = chosen.ok_or("no unanimous total candidate")?;
            acquire(&term, &lib, &lessons)?
        }
        Request::Predict { id, inputs, .. } => {
            let t = &lib
                .get(id.checked_sub(1).ok_or("invalid id")? as usize)
                .ok_or("unknown definition")?
                .term;
            report["answers"] = json!(inputs
                .iter()
                .map(|&[x, y]| execute(t, x, y))
                .collect::<Vec<_>>());
            return Ok(report);
        }
        Request::Read { .. } => {
            report["definitions"] = json!(lib
                .iter()
                .map(
                    |e| json!({"body":e.term.display(),"eligible":e.promoted,"lessons":e.evidence})
                )
                .collect::<Vec<_>>());
            return Ok(report);
        }
        Request::Promote { id, enabled, .. } => {
            let old = lib
                .get(id.checked_sub(1).ok_or("invalid id")? as usize)
                .ok_or("unknown definition")?;
            if old.promoted == enabled {
                return Err("no change".into());
            }
            vec![definition(id, old.evidence.len() as Id, enabled)?]
        }
    };
    if let Some(f) = &file {
        if f.head(BRANCH)? != parent {
            return Err("stale pin".into());
        }
    }
    let next = commit(&store, parent.as_slice(), &edits)?;
    let current = next.clone().admit(&mut store)?;
    let g = reopen(&store, &hex(current))?;
    report["size"] = json!(library(&g)?.len());
    report["pin"] = json!(hex(current));
    report["content"] = json!(hex(g.state()));
    let mut f = match file {
        Some(f) => f,
        None => Repository::create(path, Durability::Device)?,
    };
    f.publish(BRANCH, &next, &[])?;
    Ok(report)
}
fn main() -> Result<()> {
    let path = std::env::args_os().nth(1).ok_or("invent PATH")?;
    for line in io::stdin().lock().lines() {
        let r = serde_json::from_str(&line?)
            .map_err(Into::into)
            .and_then(|req| process(Path::new(&path), req));
        println!(
            "{}",
            r.unwrap_or_else(|e| json!({"ok":false,"error":e.to_string()}))
        );
    }
    Ok(())
}
