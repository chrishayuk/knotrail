//! What a long training run takes: one graph that learns at every tick, saved as it goes,
//! with corrections now and then. Shows whether a tick, a save, the memory and opening
//! again depend on how long it has been running.
//!
//! cargo run --release --example long_run --features compute,sqlite -- 2000
//!
//! After the number of ticks these can follow, each as name=number: `seen`, how many
//! cells are observed at a tick; `save`, ticks from one save to the next; `ticks_held`,
//! `evidence`, `graph` and `results`, the budgets, where 0 stands for no limit and all
//! but the first are in KB.
#[path = "support/counting.rs"]
mod counting;
#[path = "support/instructions.rs"]
mod instructions;
#[allow(dead_code)]
mod support;

use knotrail::{
    compute::{Call, Codec, Evolution, Evolve, Operations, Options, Sessions},
    ordered2::{
        commit, Body, Durability, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Repository, Store,
        Value, Verify,
    },
    pin, Id, Pin,
};
use std::{env, fs, path::Path, process, sync::Arc, time::Instant};
use support::{finish, scatter, Outcome};

const NAME: &str = "run";
const CELL: &str = "Cell";
const TERM: &str = "Term";
const TOTAL: &str = "Total";
const LEARN: &str = "Learn";
const READS: &str = "READS";
const BEFORE: &str = "BEFORE";

const CELLS: u64 = 720;
const TERMS: u64 = 90;
/// Cells that a term reads.
const EACH_READS: u64 = 8;
const TOTAL_ID: Id = CELLS + TERMS + 1;
const LEARNER: Id = TOTAL_ID + 1;
/// Nothing reads it, so a correction of it reaches nothing else.
const UNREAD: Id = LEARNER + 1;
/// Ticks from one correction to the next, and how far each goes back.
const CORRECT_EVERY: u64 = 10;
const PARTS: u64 = 4;

/// Adds what it reads to what was observed. The total goes on from tick to tick.
struct Rules;
impl Operations for Rules {
    type Value = f64;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn identity(&self, value: &f64) -> Pin {
        pin(&value.to_bits().to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == BEFORE).into()
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, ()> {
        let read = call.inputs.iter().filter_map(|input| input.value());
        Ok(call.observed.copied().unwrap_or(0.0) + read.sum::<f64>())
    }
}
impl Evolve for Rules {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.record.label == LEARN
    }
    /// Declares one cell anew, and says how many ticks there were.
    fn edits(&self, _: &Occurrence<'_>, value: &f64) -> Vec<Edit> {
        let tick = *value as u64;
        let body = Body::new(CELL, 1, &[("count", Value::Uint(tick + 1))]);
        body.map_or(vec![], |body| {
            vec![Edit::PutNode(scatter(tick, CELLS), body)]
        })
    }
}
struct Bits;
impl Codec for Bits {
    type Value = f64;
    fn version(&self) -> Pin {
        [2; 32]
    }
    fn encode(&self, value: &f64) -> Vec<u8> {
        value.to_bits().to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        Some(f64::from_bits(u64::from_le_bytes(bytes.try_into().ok()?)))
    }
}
fn edits() -> Outcome<Vec<Edit>> {
    let mut edits = vec![];
    let single = [(TOTAL_ID, TOTAL), (LEARNER, LEARN), (UNREAD, CELL)];
    let cells = (1..=CELLS).map(|id| (id, CELL));
    let terms = (CELLS + 1..=CELLS + TERMS).map(|id| (id, TERM));
    for (id, label) in cells.chain(terms).chain(single) {
        edits.push(Edit::PutNode(id, Body::new(label, 1, &[])?));
    }
    let row = |id: Id, reads: Vec<(Id, &str)>| -> Outcome<Edit> {
        let mut row = vec![];
        for (slot, (target, label)) in (0..).zip(reads) {
            row.push(EdgeDecl {
                id: 1000 * id + slot,
                target,
                port: 0,
                weight: 1.0,
                body: Body::new(label, 1, &[])?,
            });
        }
        Ok(Edit::SetRow(id, row))
    };
    for term in 0..TERMS {
        let reads = (0..EACH_READS).map(|k| (1 + (term * EACH_READS + k) % CELLS, READS));
        edits.push(row(CELLS + 1 + term, reads.collect())?);
    }
    let terms = (CELLS + 1..=CELLS + TERMS).map(|id| (id, READS));
    edits.push(row(TOTAL_ID, terms.chain([(TOTAL_ID, BEFORE)]).collect())?);
    Ok(edits)
}
/// What the command line says.
#[derive(Clone, Copy, Debug)]
struct Plan {
    ticks: u64,
    seen: u64,
    save: u64,
    ticks_held: u64,
    evidence: u64,
    graph: u64,
    results: u64,
}
impl Plan {
    fn read(ticks: u64, args: impl Iterator<Item = String>) -> Outcome<Self> {
        let mut plan = Self {
            ticks,
            seen: CELLS,
            save: 10,
            ticks_held: 50,
            evidence: 4_000,
            graph: 4_000,
            results: 64_000,
        };
        for arg in args {
            let (name, number) = arg.split_once('=').ok_or("name=number is expected")?;
            let field = match name {
                "seen" => &mut plan.seen,
                "save" => &mut plan.save,
                "ticks_held" => &mut plan.ticks_held,
                "evidence" => &mut plan.evidence,
                "graph" => &mut plan.graph,
                "results" => &mut plan.results,
                _ => return Err(format!("{name} is not known").into()),
            };
            *field = number.parse()?;
        }
        plan.save = plan.save.max(1);
        plan.seen = plan.seen.min(CELLS);
        Ok(plan)
    }
    fn args(&self) -> Vec<String> {
        let all = [
            ("seen", self.seen),
            ("save", self.save),
            ("ticks_held", self.ticks_held),
            ("evidence", self.evidence),
            ("graph", self.graph),
            ("results", self.results),
        ];
        all.map(|(name, number)| format!("{name}={number}")).into()
    }
    fn options(&self) -> Options {
        Options {
            held_ticks: if self.ticks_held == 0 {
                u64::MAX
            } else {
                self.ticks_held
            },
            held_evidence: bytes(self.evidence),
            ..Options::DEFAULT
        }
    }
    fn room(&self) -> u64 {
        bytes(self.results) as u64
    }
    fn seen_at(&self, tick: u64) -> impl Iterator<Item = (Id, f64)> {
        let cells = (1..=self.seen).map(move |cell| (cell, scatter(tick + cell, 5) as f64));
        cells.chain([(LEARNER, tick as f64), (UNREAD, tick as f64)])
    }
}
fn bytes(kilobytes: u64) -> usize {
    match kilobytes {
        // What a file can count.
        0 => i64::MAX as usize,
        some => some as usize * 1000,
    }
}
fn now() -> u64 {
    instructions::so_far().unwrap_or(0)
}
fn megabytes(bytes: u64) -> f64 {
    bytes as f64 / 1e6
}
fn footprint() -> [f64; 3] {
    instructions::footprint().unwrap_or_default().map(megabytes)
}
/// One step, with what it took and the most memory it had at once.
fn step<T>(name: &str, run: impl FnOnce() -> Outcome<T>) -> Outcome<T> {
    let (start, begun) = (now(), Instant::now());
    counting::take_peak();
    let out = run()?;
    let peak = counting::take_peak();
    println!(
        "{name} million_instructions={:.1} peak_mb={:.1} live_mb={:.1} ms={:.0}",
        (now() - start) as f64 / 1e6,
        megabytes(peak as u64),
        megabytes(counting::live() as u64),
        begun.elapsed().as_secs_f64() * 1e3
    );
    Ok(out)
}
fn train(file: &Path, plan: Plan) -> Outcome<()> {
    let mut repo = Repository::create(file, Durability::System)?;
    let first = commit(&Store::new(), &[], &edits()?)?;
    repo.publish("main", &first, &[])?;
    let mut store = repo.load(Verify::OnRead)?;
    store.hold_at_most(if plan.graph == 0 {
        usize::MAX
    } else {
        bytes(plan.graph)
    });
    let graph = Graph::open(&store, first.pin())?;
    let mut evolution = Evolution::new(Rules, &graph, plan.options())?;
    let sessions = Arc::new(Sessions::of(&mut repo, Bits, plan.room())?);
    let begun = Instant::now();
    let mut tick = 0;
    for part in 1..=PARTS {
        let from = tick;
        let (mut observing, mut correcting, mut saving) = (0, 0, 0);
        let (mut corrections, mut saves, mut written) = (0, 0, 0);
        let on_disk = footprint()[2];
        let since = Instant::now();
        counting::take_peak();
        while tick < plan.ticks * part / PARTS {
            let start = now();
            evolution.observe(&mut store, plan.seen_at(tick))?;
            tick += 1;
            let observed = now();
            observing += observed - start;
            if tick % CORRECT_EVERY == 0 {
                let value = Some(tick as f64 + 0.5);
                let node = scatter(tick, CELLS);
                evolution.intervene(&mut store, tick - CORRECT_EVERY, node, value)?;
                correcting += now() - observed;
                corrections += 1;
            }
            if tick % plan.save == 0 {
                let start = now();
                sessions.save_evolution(&mut repo, NAME, &mut evolution)?;
                saving += now() - start;
                saves += 1;
                written += sessions.written().bytes;
            }
        }
        let per = |sum: u64, count: u64| sum as f64 / count.max(1) as f64 / 1e6;
        println!(
            "part={part} ticks={tick} tick_million={:.2} correction_million={:.2} \
             save_million={:.2} save_kb={:.0} disk_mb={:.0} live_mb={:.1} peak_mb={:.1} \
             graph_mb={:.1} footprint_mb={:.1} seconds={:.1}",
            per(observing, tick - from),
            per(correcting, corrections),
            per(saving, saves),
            per(written, saves) * 1e3,
            footprint()[2] - on_disk,
            megabytes(counting::live() as u64),
            megabytes(counting::take_peak() as u64),
            megabytes(store.in_memory() as u64),
            footprint()[0],
            since.elapsed().as_secs_f64()
        );
    }
    println!(
        "trained seconds={:.1} footprint_most_mb={:.1} file_mb={:.1}",
        begun.elapsed().as_secs_f64(),
        footprint()[1],
        megabytes(fs::metadata(file)?.len())
    );
    let mut save = |evolution: &mut Evolution<Rules>, name: &str| {
        step(&format!("{name}_save"), || {
            Ok(sessions.save_evolution(&mut repo, NAME, evolution)?)
        })?;
        let written = sessions.written();
        let (rows, kb) = (written.rows, written.bytes / 1000);
        println!(
            "{name}_save rows={rows} results={} kb={kb}",
            written.results
        );
        Outcome::Ok(())
    };
    // Those that reach every later tick come last, as they leave the most behind.
    for (what, node) in [("unread", UNREAD), ("read", 1)] {
        for back in [20, tick / 2, tick - 1] {
            let name = format!("correct_{what}_{back}");
            let value = Some(back as f64 + 0.25);
            step(&name, || {
                Ok(evolution.intervene(&mut store, tick - 1 - back, node, value)?)
            })?;
            save(&mut evolution, &name)?;
        }
    }
    println!("corrected footprint_most_mb={:.1}", footprint()[1]);
    Ok(())
}
/// In a process of its own, so that its memory is not that of the training.
fn open(file: &Path, plan: Plan) -> Outcome<()> {
    let mut repo = Repository::open(file, Durability::System)?;
    let mut store = repo.load(Verify::OnRead)?;
    store.hold_at_most(if plan.graph == 0 {
        usize::MAX
    } else {
        bytes(plan.graph)
    });
    let sessions = Arc::new(Sessions::of(&mut repo, Bits, plan.room())?);
    let mut evolution = step("open", || {
        let opened = sessions.open_evolution(&repo, NAME, Rules, &mut store, plan.options())?;
        opened.ok_or("nothing was saved").map_err(Into::into)
    })?;
    println!("opened footprint_most_mb={:.1}", footprint()[1]);
    for name in ["first_tick", "second_tick"] {
        let tick = evolution.session().ticks();
        step(name, || {
            Ok(evolution.observe(&mut store, plan.seen_at(tick))?)
        })?;
        step(&format!("{name}_save"), || {
            Ok(sessions.save_evolution(&mut repo, NAME, &mut evolution)?)
        })?;
    }
    println!("went_on footprint_most_mb={:.1}", footprint()[1]);
    Ok(())
}
fn run() -> Outcome<()> {
    let mut args = env::args().skip(1).peekable();
    let opens = args.next_if(|arg| arg == "open").and_then(|_| args.next());
    let ticks = args.next().ok_or("how many ticks?")?.parse()?;
    let plan = Plan::read(ticks, args)?;
    if let Some(file) = opens {
        return open(Path::new(&file), plan);
    }
    println!("{plan:?}");
    let dir = env::temp_dir().join(format!("knotrail-long-run-{}", process::id()));
    fs::create_dir(&dir)?;
    let file = dir.join("graph");
    let done = train(&file, plan).and_then(|()| {
        let again = process::Command::new(env::current_exe()?)
            .arg("open")
            .arg(&file)
            .arg(plan.ticks.to_string())
            .args(plan.args())
            .status()?;
        match again.success() {
            true => Ok(()),
            false => Err("opening again failed".into()),
        }
    });
    fs::remove_dir_all(&dir)?;
    done
}
fn main() {
    finish(run());
}
