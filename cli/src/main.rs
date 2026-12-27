//! Local, bounded operations over immutable graph publications.
#![forbid(unsafe_code)]

mod kind;
mod migrate;
mod repository;

use kind::Kind;
use knotrail::{cypher, journal::Journal, pin, snapshot::*, Id, Pin, Projection};
use knotrail_cli::{checked, hex, live, read, Result, CAP};
use repository::Opened;
use serde_json::{json, Value};
use std::{
    env,
    fs::{self, File},
    io::Write,
    path::Path,
};

const HELP: &str = r#"Knotrail · persistent computational graphs

  knotrail demo FILE
  knotrail inspect FILE
  knotrail verify FILE ROOT
  knotrail query FILE VISITS 'MATCH (s {id:1})-[:FEEDS]->(t) RETURN t.id'
  knotrail view FILE OUTPUT.html
  knotrail repoint FILE ROOT SOURCE SLOT TARGET NEW_FILE
  knotrail publish DATABASE FILE PARENT
  knotrail restore DATABASE ROOT NEW_FILE
  knotrail audit DATABASE HEAD STEPS
  knotrail migrate DATABASE HEAD NEW_REPOSITORY  (experimental)
  knotrail live                          (experimental, lists its commands)

Look into an ordered2 repository, which is only read (experimental):

  knotrail inspect REPOSITORY
  knotrail log REPOSITORY COMMIT [MOST]
  knotrail show REPOSITORY COMMIT ID
  knotrail diff REPOSITORY COMMIT COMMIT
  knotrail reach REPOSITORY COMMIT ID
  knotrail why REPOSITORY COMMIT ID INPUT
  knotrail audit REPOSITORY [COMMIT] STEPS

COMMIT is a branch, or a commit by at least its first four digits.
Roots are 64 hex digits. Use genesis for the first parent. Slots start at zero.
Snapshots are capped at 64 MiB. Output files must be new. See docs/cli.md."#;
/// In place of the parent of a first revision.
const GENESIS: &str = "genesis";
fn digest(text: &str) -> Result<Pin> {
    if text.len() != 64 || !text.bytes().all(|x| x.is_ascii_hexdigit()) {
        return Err("expected a 64-digit hex root".into());
    }
    let mut pin = [0; 32];
    for (i, b) in pin.iter_mut().enumerate() {
        *b = checked(u8::from_str_radix(&text[2 * i..2 * i + 2], 16))?;
    }
    Ok(pin)
}
fn save(path: &str, data: &[u8]) -> Result<()> {
    let mut f = checked(File::create_new(path))?;
    checked(f.write_all(data))?;
    checked(f.sync_all())
}
type Rows<'a> = Vec<(Node<'a>, Vec<Edge<'a>>)>;
fn encode_rows(rows: &Rows<'_>, parent: Pin) -> Result<Vec<u8>> {
    let borrows: Vec<_> = rows.iter().map(|(n, e)| (*n, e.as_slice())).collect();
    checked(encode(&borrows, parent, CAP))
}
fn demo() -> Result<Vec<u8>> {
    let wiring: &[(&str, &[Id])] = &[
        ("Generator", &[4, 4, 5]),
        ("Generator", &[5]),
        ("Battery", &[4, 5]),
        ("Switch", &[6, 7]),
        ("Switch", &[7, 8]),
        ("Relay", &[9, 10]),
        ("Relay", &[10, 11]),
        ("Relay", &[11, 12]),
        ("Meter", &[]),
        ("Meter", &[]),
        ("Meter", &[]),
        ("Meter", &[]),
    ];
    let rows = wiring
        .iter()
        .enumerate()
        .map(|(i, (label, targets))| {
            let id = 1 + i as u64;
            let edges = targets
                .iter()
                .enumerate()
                .map(|(j, &target)| Edge {
                    target,
                    role: "FEEDS",
                    origin: id,
                    port: j as u32,
                    weight: if j % 2 == 0 { 1.0 } else { 0.5 },
                })
                .collect();
            (
                Node {
                    id,
                    label,
                    value: [120, 80, 45, 60, 50, 40, 35, 30, 18, 22, 12, 9][i],
                    origin: id,
                },
                edges,
            )
        })
        .collect();
    encode_rows(&rows, [0; 32])
}
fn describe(g: Snapshot<'_>) -> Value {
    let (nodes, edges) = g.counts();
    json!({"root":hex(g.root()),"parent":hex(g.parent()),"nodes":nodes,"edges":edges,"profile":"ordered1"})
}
fn write_graph(file: &str, bytes: &[u8], root: Pin) -> Result<Value> {
    let g = checked(Snapshot::open(bytes, root, CAP))?;
    save(file, bytes)?;
    Ok(describe(g))
}
fn node(n: Node<'_>) -> Value {
    json!({"id":n.id.to_string(),"label":n.label,"origin":n.origin.to_string(),"value":n.value.to_string()})
}
fn view(g: Snapshot<'_>, file: &str) -> Result<Value> {
    let (n, e) = g.counts();
    if !(1..=512).contains(&n) || e > 4096 {
        return Err("viewer requires 1..512 nodes and at most 4096 uses".into());
    }
    let mut nodes = Vec::with_capacity(n);
    for item in g.nodes() {
        let mut data = node(item);
        let edges=checked(g.row(item.id))?.uses().map(|u|{
            let e=u.edge;
            json!({"target":e.target.to_string(),"role":e.role,"port":e.port,"weight":e.weight.to_string(),"origin":e.origin.to_string()})
        }).collect();
        data["edges"] = Value::Array(edges);
        nodes.push(data);
    }
    let data = json!({"root":hex(g.root()),"parent":hex(g.parent()),"nodes":nodes});
    let html = include_str!("../ui/index.html").replace(
        "__KNOTRAIL_DATA__",
        &data.to_string().replace('<', "\\u003c"),
    );
    save(file, html.as_bytes())?;
    Ok(describe(g))
}
fn query(g: Snapshot<'_>, visits: &str, text: &str) -> Result<Value> {
    let budget = checked(visits.parse::<usize>())?;
    if budget > 100_000 {
        return Err("at most 100000 visits".into());
    }
    let r = checked(checked(cypher::parse(text))?.inspect(g, budget))?;
    let result = match r.result {
        Projection::Count(n) => json!(n),
        Projection::Ids(ids) => Value::Array(ids.iter().map(|id| json!(id.to_string())).collect()),
        Projection::Nodes(nodes) => Value::Array(nodes.into_iter().map(node).collect()),
    };
    Ok(json!({"root":hex(r.root),"query":text,"visits":r.visits,"result":result}))
}
fn repoint(g: Snapshot<'_>, source: Id, slot: usize, target: Id, out: &str) -> Result<Value> {
    let b = checked(g.repoint(source, slot, target, CAP))?;
    write_graph(out, &b, pin(&b))
}
fn existing(file: &str, command: &str) -> Result<Journal> {
    Kind::Journal.expect(file, command)?;
    checked(Journal::read_only(Path::new(file), CAP))
}
fn opened(file: &str, command: &str) -> Result<Opened> {
    Kind::Repository.expect(file, command)?;
    Opened::read(file)
}
/// A snapshot whose content is not checked yet.
fn snapshot(file: &str, command: &str) -> Result<Vec<u8>> {
    Kind::Snapshot.expect(file, command)?;
    read(file)
}
fn run(args: &[&str]) -> Result<Value> {
    match args {
        ["inspect", file] if Kind::of(file)? == Kind::Repository => Opened::read(file)?.inspect(),
        ["log", file, at] => opened(file, "log")?.log(at, None),
        ["log", file, at, most] => opened(file, "log")?.log(at, Some(repository::count(most)?)),
        ["show", file, at, node] => opened(file, "show")?.show(at, node),
        ["diff", file, from, to] => opened(file, "diff")?.diff(from, to),
        ["reach", file, at, node] => opened(file, "reach")?.reach(at, node),
        ["why", file, at, node, input] => opened(file, "why")?.why(at, node, input),
        ["audit", file, steps] => {
            opened(file, "audit without a head")?.audit_all(repository::count(steps)?)
        }
        ["audit", file, at, steps] if Kind::of(file)? == Kind::Repository => {
            Opened::read(file)?.audit(at, repository::count(steps)?)
        }
        ["live", rest @ ..] => live::run(rest),
        ["demo", out] => {
            let b = demo()?;
            write_graph(out, &b, pin(&b))
        }
        ["restore", file, id, out] => {
            let root = digest(id)?;
            write_graph(out, &checked(existing(file, "restore")?.read(root))?, root)
        }
        ["audit", file, id, steps] => {
            let mut journal = existing(file, "audit")?;
            let root = digest(id)?;
            let revisions = checked(journal.audit(root, checked(steps.parse())?))?;
            Ok(json!({"root":hex(root),"revisions":revisions}))
        }
        ["migrate", file, id, to] => migrate::migrate(&existing(file, "migrate")?, digest(id)?, to),
        ["publish", db, file, parent] => {
            let p = if *parent == GENESIS {
                [0; 32]
            } else {
                digest(parent)?
            };
            let b = snapshot(file, "publish")?;
            // An empty file holds nothing that a journal could be added to.
            if fs::metadata(db).is_ok_and(|info| info.len() > 0 || info.is_dir()) {
                Kind::Journal.expect(db, "publish")?;
            }
            let g = checked(Snapshot::identify(&b, CAP))?;
            if g.parent() != p {
                return Err("parent mismatch".into());
            }
            // Only a first revision begins a journal, so a mistyped path makes none.
            let is_new = !Path::new(db).exists();
            if is_new && *parent != GENESIS {
                return Err("missing journal".into());
            }
            let published = checked(Journal::open(Path::new(db), CAP))
                .and_then(|mut journal| checked(journal.publish(p, &b)));
            if published.is_err() && is_new {
                for suffix in ["", "-wal", "-shm"] {
                    // A refusal leaves nothing behind that was not there.
                    _ = fs::remove_file(format!("{db}{suffix}"));
                }
            }
            published?;
            Ok(describe(g))
        }
        [command @ ("verify" | "repoint"), file, root, ..] => {
            let b = snapshot(file, command)?;
            let g = checked(Snapshot::open(&b, digest(root)?, CAP))?;
            match args {
                ["verify", _, _] => Ok(describe(g)),
                ["repoint", _, _, source, slot, target, out] => repoint(
                    g,
                    checked(source.parse())?,
                    checked(slot.parse())?,
                    checked(target.parse())?,
                    out,
                ),
                _ => Err(HELP.into()),
            }
        }
        [command @ ("inspect" | "view" | "query"), file, ..] => {
            let b = snapshot(file, command)?;
            let g = checked(Snapshot::identify(&b, CAP))?;
            match args {
                ["inspect", _] => Ok(describe(g)),
                ["view", _, out] => view(g, out),
                ["query", _, budget, text] => query(g, budget, text),
                _ => Err(HELP.into()),
            }
        }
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
            Ok(v) => println!("{v}"),
            Err(e) => {
                eprintln!("knotrail: {e}");
                std::process::exit(1);
            }
        },
    }
}
