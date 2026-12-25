//! A memory-mapped `ordered2` graph: cold and warm reads, then a sustained
//! history with compaction.
//!
//! cargo run --release --all-features --example scale -- synthetic 1000000
//! cargo run --release --all-features --example scale -- git path/to/repository
mod support;

use knotrail::{
    ordered2::*,
    snapshot::{self, Pin, Snapshot},
    visit,
};
use memmap2::Mmap;
use std::{
    collections::HashMap,
    env,
    fs::{self, File},
    hint::black_box,
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
    time::Instant,
};
use support::*;

const MAIN: &str = "main";
const WALKS: u64 = 100_000;
const COLD_ROWS: u64 = 200;
const REVISIONS: u64 = 1_000;
/// `ordered1` cannot address more than this many nodes and edges.
const COMPARABLE: u64 = 80_000_000;

type Row = Result<Declared, snapshot::Error>;

fn edge(
    id: u64,
    target: u64,
    role: &str,
    properties: &[(&str, Value)],
) -> Result<EdgeDecl, snapshot::Error> {
    Ok(EdgeDecl {
        id,
        target,
        port: 0,
        weight: 0.5,
        body: Body::new(role, 1, properties)?,
    })
}
/// Two uses per node with scattered targets, as in the `evolve` example.
fn synthetic(n: u64) -> impl Iterator<Item = Row> {
    (1..=n).map(move |id| {
        let use_at = |k| {
            edge(
                2 * (id - 1) + k + 1,
                scatter(2 * (id - 1) + k, n),
                "FEEDS",
                &[],
            )
        };
        let body = Body::new("Switch", id, &[("value", Value::Int(1))])?;
        Ok((id, body, vec![use_at(0)?, use_at(1)?]))
    })
}
/// A repository's own objects: commits, directories and files, with names and
/// modes on the uses. Degrees and sizes vary by orders of magnitude.
fn git(repository: &str) -> Outcome<Vec<Declared>> {
    let run = |args: &[&str]| {
        let mut command = Command::new("git");
        command.args(["-C", repository]).args(args);
        command.stdout(Stdio::piped()).stderr(Stdio::null());
        command
    };
    let listing = run(&["rev-list", "--objects", "--all", "--no-object-names"]).output()?;
    let names: Vec<&str> = std::str::from_utf8(&listing.stdout)?.lines().collect();
    let ids: HashMap<&str, u64> = names.iter().zip(1..).map(|(n, i)| (*n, i)).collect();
    let mut types = HashMap::new();
    let ask = |batch: &str| -> Outcome<process::Child> {
        let mut child = run(&["cat-file", batch]).stdin(Stdio::piped()).spawn()?;
        let mut input = child.stdin.take().ok_or("no input")?;
        let request = names.join("\n") + "\n";
        std::thread::spawn(move || input.write_all(request.as_bytes()));
        Ok(child)
    };
    let mut check = ask("--batch-check")?;
    for line in BufReader::new(check.stdout.take().ok_or("no output")?).lines() {
        let line = line?;
        let mut fields = line.split(' ');
        let (name, kind, size) = (fields.next(), fields.next(), fields.next());
        let size: i64 = size.ok_or("size")?.parse()?;
        types.insert(
            name.ok_or("name")?.to_owned(),
            (kind.ok_or("kind")?.to_owned(), size),
        );
    }
    check.wait()?;
    // Only commits and trees have structure, so skip file contents.
    let structured: Vec<&str> = names
        .iter()
        .copied()
        .filter(|n| types[*n].0 != "blob")
        .collect();
    let mut child = run(&["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().ok_or("no input")?;
    let request = structured.join("\n") + "\n";
    let writer = std::thread::spawn(move || input.write_all(request.as_bytes()));
    let mut output = BufReader::new(child.stdout.take().ok_or("no output")?);
    let mut next_edge = 0;
    let mut rows = Vec::with_capacity(names.len());
    for name in &names {
        let (kind, size) = &types[*name];
        let mut uses = vec![];
        if kind != "blob" {
            let mut header = String::new();
            output.read_line(&mut header)?;
            let mut body = vec![0; *size as usize + 1];
            output.read_exact(&mut body)?;
            body.pop();
            let mut add = |target: &str, role: &str, properties: &[(&str, Value)]| -> Outcome<()> {
                // Submodules and shallow parents point outside the repository.
                if let Some(target) = ids.get(target) {
                    next_edge += 1;
                    uses.push(edge(next_edge, *target, role, properties)?);
                }
                Ok(())
            };
            if kind == "tree" {
                let mut rest = &body[..];
                while !rest.is_empty() {
                    let space = rest.iter().position(|b| *b == b' ').ok_or("mode")?;
                    let end = rest.iter().position(|b| *b == 0).ok_or("name")?;
                    let mode = String::from_utf8_lossy(&rest[..space]);
                    let entry = String::from_utf8_lossy(&rest[space + 1..end]);
                    let target: String = rest[end + 1..end + 21]
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect();
                    let mode = Value::Uint(u64::from_str_radix(&mode, 8)?);
                    add(
                        &target,
                        "ENTRY",
                        &[("name", Value::Text(&entry)), ("mode", mode)],
                    )?;
                    rest = &rest[end + 21..];
                }
            } else {
                for line in String::from_utf8_lossy(&body)
                    .lines()
                    .take_while(|l| !l.is_empty())
                {
                    if let Some((role @ ("tree" | "parent" | "object"), target)) =
                        line.split_once(' ')
                    {
                        add(target, role, &[])?;
                    }
                }
            }
        }
        let id = ids[name];
        let body = Body::new(kind, 1, &[("value", Value::Int(*size))])?;
        rows.push((id, body, uses));
    }
    writer.join().map_err(|_| "writer")??;
    child.wait()?;
    Ok(rows)
}
/// Safety: packs are written once under a new name and never modified, and
/// this process removes them only after its mappings are gone.
fn map(path: PathBuf) -> io::Result<Mmap> {
    unsafe { Mmap::map(&File::open(path)?) }
}
/// Drop a file's pages from memory and return the share still resident.
#[cfg(unix)]
fn evict(path: &Path) -> io::Result<f64> {
    let file = File::open(path)?;
    let map = unsafe { Mmap::map(&file)? };
    let start = map.as_ptr() as *mut libc::c_void;
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as usize;
    unsafe { libc::msync(start, map.len(), libc::MS_INVALIDATE) };
    #[cfg(target_os = "linux")]
    unsafe {
        use std::os::fd::AsRawFd;
        libc::posix_fadvise(file.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED)
    };
    let mut resident = vec![0u8; map.len().div_ceil(page)];
    if unsafe { libc::mincore(start, map.len(), resident.as_mut_ptr().cast()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let count = resident.iter().filter(|r| *r & 1 == 1).count();
    Ok(count as f64 / resident.len() as f64)
}
/// Two-hop walks from scattered starts, skipping the rows of large hubs.
fn walk<'a>(rows: &Rows<'a>, n: u64, from: u64, walks: u64) -> Outcome<u64> {
    let mut seen = 0;
    for i in from..from + walks {
        visit(
            &[scatter(i, n)],
            Some(0.5),
            |id| rows.row(id),
            |u| u.target,
            |_, _, _, w| {
                black_box(w);
                seen += 1;
                Ok(())
            },
        )?;
    }
    Ok(seen)
}
fn compare(store: &Store, tip: Pin, n: u64) -> Outcome<()> {
    // Drop what ordered1 cannot express so that both hold the same graph.
    let g = Graph::open(store, tip)?;
    let start = Instant::now();
    let nodes = g.nodes()?;
    let rows = g.rows()?;
    let wires = nodes
        .iter()
        .map(|node| {
            let row = rows.row(node.id)?;
            let edge = |u: &Outgoing| {
                Ok(snapshot::Edge {
                    target: u.target,
                    port: u.port,
                    role: "USES",
                    weight: u.weight,
                    origin: 1,
                })
            };
            row.uses()
                .iter()
                .map(edge)
                .collect::<Result<Vec<_>, snapshot::Error>>()
        })
        .collect::<Result<Vec<_>, _>>()?;
    let plain = |id| snapshot::Node {
        id,
        label: "Item",
        origin: 1,
        value: 1,
    };
    let pairs: Vec<_> = nodes
        .iter()
        .map(|x| plain(x.id))
        .zip(wires.iter().map(|w| &w[..]))
        .collect();
    let bytes = snapshot::encode(&pairs, [0; 32], usize::MAX)?;
    report("ordered1 build", start, 1);
    println!("ordered1 bytes={}", bytes.len());
    let start = Instant::now();
    let old = Snapshot::identify(&bytes, usize::MAX)?;
    report("ordered1 admit", start, 1);
    let blank = Store::new();
    let same = import(&blank, old)?;
    println!(
        "ordered2 same_content_bytes={}",
        same.segment().bytes().len()
    );
    let mut store = Store::new();
    let tip = same.admit(&mut store)?;
    let rows = Graph::open(&store, tip)?.rows()?;
    for round in 0..3 {
        let start = Instant::now();
        let mut seen = 0;
        for i in 0..WALKS {
            visit(
                &[scatter(i, n)],
                Some(0.5),
                |id| old.row(id),
                |u| u.edge.target,
                |_, _, _, w| {
                    black_box(w);
                    seen += 1;
                    Ok(())
                },
            )?;
        }
        report(&format!("ordered1 walks_{WALKS} round={round}"), start, 1);
        let start = Instant::now();
        assert_eq!(walk(&rows, n, 0, WALKS)?, seen);
        report(&format!("ordered2 walks_{WALKS} round={round}"), start, 1);
    }
    Ok(())
}
fn sustained(file: &Path, n: u64, durability: Durability) -> Outcome<()> {
    let mut repository = Repository::open_with(file, durability)?;
    let mut store = repository.load_mapped(map)?;
    let mut tip = repository.head(MAIN)?.ok_or("no head")?;
    let (mut times, mut bytes) = (vec![], 0);
    for i in 0..REVISIONS {
        let g = Graph::open(&store, tip)?;
        let mut from = scatter(i, n);
        while g.row(from)?.uses().is_empty() {
            from = from % n + 1;
        }
        let mut edge = g.row(from)?.uses()[0].declaration();
        edge.weight += 1.0;
        let start = Instant::now();
        let next = commit(&store, &[tip], &[Edit::ReplaceEdge(edge)])?;
        tip = repository.publish(MAIN, &next)?;
        bytes += next.segment().bytes().len() as u64;
        next.admit(&mut store)?;
        times.push(start.elapsed().as_secs_f64() * 1e3);
    }
    percentiles(&format!("{durability:?} revision"), times);
    println!("revision_bytes={}", bytes / REVISIONS);
    let rows = Graph::open(&store, tip)?.rows()?;
    walk(&rows, n, 0, WALKS)?;
    let start = Instant::now();
    walk(&rows, n, 0, WALKS)?;
    report(
        &format!("walks_{WALKS} after_revisions={REVISIONS}"),
        start,
        1,
    );
    Ok(())
}
fn run() -> Outcome<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let [kind, source] = &args[..] else {
        return Err("usage: scale synthetic NODES | scale git REPOSITORY".into());
    };
    let dir = env::temp_dir().join(format!("knotrail-scale-{}", process::id()));
    fs::create_dir(&dir)?;
    let outcome = measure(kind, source, &dir.join("graph"));
    fs::remove_dir_all(dir)?;
    outcome
}
fn measure(kind: &str, source: &str, file: &Path) -> Outcome<()> {
    let mut repository = Repository::open(file)?;
    let empty = Store::new();
    let origin = [1; 32];
    let start = Instant::now();
    let first = match kind {
        "synthetic" => load(&empty, origin, synthetic(source.parse()?))?,
        "git" => load(&empty, origin, git(source)?.into_iter().map(Ok))?,
        _ => return Err("unknown graph".into()),
    };
    report("build", start, 1);
    let start = Instant::now();
    let tip = repository.publish_packed(MAIN, &first)?;
    report("write_pack", start, 1);
    println!("pack_bytes={}", first.segment().bytes().len());
    drop(first);
    let pack = repository.packs()?.remove(0);

    let (n, edges) = read(&repository, &pack, tip)?;
    drop(repository);
    evolve(file, tip, n, edges)
}
fn read(repository: &Repository, pack: &Pack, tip: Pin) -> Outcome<(u64, u64)> {
    println!("resident_after_evict={:.4}", evict(&pack.path)?);
    let start = Instant::now();
    let store = repository.load_mapped(map)?;
    let g = Graph::open(&store, tip)?;
    let (n, edges) = g.counts()?;
    report("cold_open", start, 1);
    println!("nodes={n} edges={edges} commit={}", short(tip));
    let mut times = vec![];
    for i in 0..COLD_ROWS {
        let start = Instant::now();
        black_box(g.row(scatter(i, n))?);
        times.push(start.elapsed().as_secs_f64() * 1e3);
    }
    percentiles("cold_row", times);
    let start = Instant::now();
    let rows = g.rows()?;
    report("open_rows", start, 1);
    for round in ["first", "second", "third"] {
        let start = Instant::now();
        let seen = walk(&rows, n, 0, WALKS)?;
        report(
            &format!("walks_{WALKS} round={round} contributions={seen}"),
            start,
            1,
        );
    }
    let start = Instant::now();
    audit(&store, tip)?;
    report("audit", start, 1);
    if n + edges <= COMPARABLE {
        compare(&store, tip, n)?;
    }
    Ok((n, edges))
}
fn evolve(file: &Path, tip: Pin, n: u64, edges: u64) -> Outcome<()> {
    sustained(file, n, Durability::Device)?;
    sustained(file, n, Durability::System)?;
    let mut repository = Repository::open(file)?;
    let start = Instant::now();
    let store = repository.load_mapped(map)?;
    report("reopen_with_history", start, 1);
    let start = Instant::now();
    let pack = repository.compact(&store, usize::MAX)?;
    report("compact", start, 1);
    println!("compacted_bytes={}", fs::metadata(&pack.path)?.len());
    drop(store);
    for path in repository.unreferenced()? {
        fs::remove_file(path)?;
    }
    let store = repository.load_mapped(map)?;
    let head = repository.head(MAIN)?.ok_or("no head")?;
    let start = Instant::now();
    let g = Graph::open(&store, head)?;
    assert_eq!(g.counts()?, (n, edges));
    let original = Graph::open(&store, tip)?;
    let changed = diff(&original, &g)?.edges.len();
    report("diff_first_and_last", start, 1);
    println!("changed_edges={changed}");
    Ok(())
}
fn main() {
    finish(run());
}
