//! What the limit in bytes on saved results costs and saves: opening a session, its
//! first tick, and changes near the end, in the middle and near the start.
//!
//! cargo run --release --example limits --features compute,sqlite
//!
//! This measures the shapes in docs/performance.md. For another one, give four numbers:
//! occurrences side by side, layers of them, ticks, and bytes of a value.
#[path = "support/counting.rs"]
mod counting;
#[path = "support/instructions.rs"]
mod instructions;
#[allow(dead_code)]
mod support;

use knotrail::{
    compute::{Call, Codec, Measure, Operations, Options, Refusal, Session, Sessions, Spent},
    ordered2::{
        commit, Body, Durability, EdgeDecl, Edit, Graph, Outgoing, Repository, Store, Verify,
    },
    pin, Id, Pin,
};
use std::{env, fs, path::Path, process, sync::Arc, time::Instant};
use support::{finish, Outcome};

const NAME: &str = "sums";
const BEFORE: &str = "BEFORE";
/// Inputs observed at each tick.
const OBSERVED: u64 = 2;
/// Ticks between two saves.
const SAVE_EVERY: u64 = 50;
/// What a saved result takes besides its value, rounded up: where it holds, its cause
/// and its digests.
const BESIDES: u64 = 250;
/// Long and narrow, wide and short, and with large values.
const SHAPES: [[u64; 4]; 3] = [[10, 10, 5000, 8], [2000, 10, 20, 8], [20, 10, 300, 4096]];

/// Room for everything that holds now, and for all that changed in the last ticks.
/// A change further back than that computes some of the past again.
fn limit(value: u64, occurrences: u64, changed_each_tick: u64, ticks_back: u64) -> u64 {
    (value + BESIDES) * (occurrences + changed_each_tick * ticks_back)
}
/// Each adds up what it reads. A value has as many words as its size asks for.
struct Sums {
    words: usize,
}
impl Operations for Sums {
    type Value = Vec<u64>;
    type Error = ();
    fn version(&self) -> Pin {
        pin(&self.words.to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == BEFORE).into()
    }
    fn run(&self, call: Call<'_, Vec<u64>>) -> Result<Vec<u64>, ()> {
        let mut sum = vec![0_u64; self.words];
        let inputs = call.inputs.iter().filter_map(|input| input.value());
        for value in inputs.chain(call.observed) {
            let words = sum.iter_mut().zip(value);
            words.for_each(|(sum, word)| *sum = sum.wrapping_mul(3).wrapping_add(*word));
        }
        Ok(sum)
    }
    fn identity(&self, value: &Vec<u64>) -> Pin {
        pin(&Words.encode(value))
    }
}
struct Words;
impl Codec for Words {
    type Value = Vec<u64>;
    fn version(&self) -> Pin {
        pin(b"words of 64 bits, little endian")
    }
    fn encode(&self, value: &Vec<u64>) -> Vec<u8> {
        value.iter().flat_map(|word| word.to_le_bytes()).collect()
    }
    fn decode(&self, bytes: &[u8]) -> Option<Vec<u64>> {
        let words = bytes.chunks(8).map(|word| word.try_into().ok());
        words.map(|word| word.map(u64::from_le_bytes)).collect()
    }
}
#[derive(Clone, Copy)]
struct Shape {
    width: u64,
    layers: u64,
    ticks: u64,
    words: usize,
}
impl Shape {
    fn occurrences(&self) -> u64 {
        self.width * self.layers
    }
    /// Each reads two of the layer below. Those at the top also read themselves one tick
    /// before, so a change goes on to the last tick.
    fn edits(&self) -> Outcome<Vec<Edit>> {
        let mut edits = vec![];
        for id in 1..=self.occurrences() {
            let mut reads = vec![];
            if let Some(below) = id.checked_sub(self.width).filter(|id| *id > 0) {
                let is_last = below.is_multiple_of(self.width);
                let beside = if is_last {
                    below + 1 - self.width
                } else {
                    below + 1
                };
                reads.extend([(below, "READS"), (beside, "READS")]);
            }
            if id > self.occurrences() - self.width {
                reads.push((id, BEFORE));
            }
            let mut row = vec![];
            for (slot, (target, label)) in (0..).zip(reads) {
                row.push(EdgeDecl {
                    id: 3 * id + slot,
                    target,
                    port: 0,
                    weight: 1.0,
                    body: Body::new(label, 1, &[])?,
                });
            }
            edits.push(Edit::PutNode(id, Body::new("Sum", 1, &[])?));
            edits.push(Edit::SetRow(id, row));
        }
        Ok(edits)
    }
    fn observed(&self, tick: u64) -> Vec<(Id, Vec<u64>)> {
        let mut nodes: Vec<Id> = (0..OBSERVED)
            .map(|k| 1 + (tick * OBSERVED + k * 7) % self.width)
            .collect();
        nodes.dedup();
        let value = |id| vec![1000 * tick + id; self.words];
        nodes.into_iter().map(|id| (id, value(id))).collect()
    }
    fn sums(&self) -> Sums {
        Sums { words: self.words }
    }
}
/// Work of one step, the most memory it had at once, and what is held after it. Both
/// are beyond what the graph takes, which is `ground`.
fn measured<T>(ground: usize, step: &str, run: impl FnOnce() -> Outcome<(T, Spent)>) -> Outcome<T> {
    counting::take_peak();
    let before = instructions::so_far();
    let start = Instant::now();
    let (done, spent) = run()?;
    let ms = start.elapsed().as_secs_f64() * 1e3;
    let count = instructions::so_far().zip(before);
    let millions = count.map_or("?".into(), |(now, then)| {
        ((now - then) / 1_000_000).to_string()
    });
    let [peak, kept] =
        [counting::take_peak(), counting::live()].map(|bytes| bytes.saturating_sub(ground) / 1000);
    let (own, again) = (spent.logical.operations, spent.restoring.operations);
    println!(
        "  {step}: own={own} again={again} minstr={millions} ms={ms:.1} peak_kb={peak} kept_kb={kept}"
    );
    Ok(done)
}
/// Change something without being surprised by what it brings back. A call that has to
/// compute more than `most` operations again is refused and changes nothing. Settling
/// does that work in calls that each keep what they did. `most` has to be enough for
/// one tick. Returns how many calls it took.
fn change_in_steps(
    session: &mut Session<Sums>,
    graph: &Graph<'_>,
    (tick, node): (u64, Id),
    value: Vec<u64>,
    most: u64,
) -> Outcome<u64> {
    let is_restoring =
        |refusal: &Refusal<()>| matches!(refusal, Refusal::Budget(Measure::Restoring, _));
    session.change_options(|options| options.restoring.operations = most);
    let mut settled = 0;
    match session.intervene(graph, tick, node, Some(value.clone())) {
        Err(refusal) if is_restoring(&refusal) => {}
        done => return done.map(|_| settled).map_err(Into::into),
    }
    loop {
        settled += 1;
        match session.settle(graph) {
            Ok(_) => break,
            Err(refusal) if is_restoring(&refusal) => {}
            Err(refusal) => return Err(refusal.into()),
        }
    }
    session.intervene(graph, tick, node, Some(value))?;
    Ok(settled)
}
/// Save the whole history under this limit, some ticks at a time.
fn save(file: &Path, shape: Shape, limit: u64) -> Outcome<(Pin, u64, u64)> {
    let mut repo = Repository::create(file, Durability::System)?;
    let mut store = Store::new();
    let first = commit(&store, &[], &shape.edits()?)?;
    repo.publish("main", &first, &[])?;
    let tip = first.admit(&mut store)?;
    let graph = Graph::open(&store, tip)?;
    let sessions = Sessions::of(&mut repo, Words, limit)?;
    let mut session = Session::new(shape.sums(), &graph, Options::DEFAULT)?;
    let mut written = 0;
    for tick in 0..shape.ticks {
        session.observe(&graph, shape.observed(tick))?;
        if (tick + 1) % SAVE_EVERY == 0 || tick + 1 == shape.ticks {
            sessions.save(&mut repo, NAME, &mut session)?;
            written += sessions.written().results;
        }
    }
    Ok((tip, sessions.held(&repo)?, written))
}
/// Every step begins with what the file holds. Returns what they led to.
fn steps(file: &Path, shape: Shape, tip: Pin, limit: u64) -> Outcome<Vec<Option<Pin>>> {
    let mut repo = Repository::open(file, Durability::System)?;
    let store = repo.load(Verify::OnRead)?;
    let graph = Graph::open(&store, tip)?;
    let sessions = Arc::new(Sessions::of(&mut repo, Words, limit)?);
    let open = |repo: &Repository| -> Outcome<Session<Sums>> {
        let opened = sessions.open(repo, NAME, shape.sums(), &store, Options::DEFAULT);
        opened?.ok_or("nothing was saved").map_err(Into::into)
    };
    // The cause of the last result covers all that it rests on. It can be lost still.
    let last = |s: &mut Session<Sums>| -> Outcome<Option<Pin>> {
        let (tick, node) = (s.ticks() - 1, shape.occurrences());
        s.demand(&graph, tick, [node])?;
        Ok(s.cause(tick, node))
    };
    let mut seen = vec![];
    let ground = counting::live();
    let hundredth = shape.ticks / 100 + 1;
    let near_the_end = shape.ticks - hundredth;
    for (step, tick) in [
        ("change near the end", near_the_end),
        ("change in the middle", shape.ticks / 2),
        ("change near the start", hundredth),
    ] {
        let mut session = open(&repo)?;
        let (node, _) = shape.observed(tick)[0];
        for (step, word) in [(step, 5), ("  and another there", 6)] {
            measured(ground, step, || {
                session.intervene(&graph, tick, node, Some(vec![word; shape.words]))?;
                Ok(((), session.spent()))
            })?;
            seen.push(last(&mut session)?);
        }
        measured(ground, "  release all but the end", || {
            session.release(&graph, near_the_end)?;
            Ok(((), Spent::default()))
        })?;
    }
    {
        let mut session = open(&repo)?;
        let (node, _) = shape.observed(near_the_end)[0];
        let at = (near_the_end, node);
        let calls = measured(ground, "the first one in steps", || {
            let (value, most) = (vec![5; shape.words], 100 * shape.occurrences());
            let calls = change_in_steps(&mut session, &graph, at, value, most)?;
            Ok((calls, session.spent()))
        })?;
        println!("  it settled in {calls} calls");
        seen.push(last(&mut session)?);
    }
    let mut session = measured(ground, "open", || {
        let session = open(&repo)?;
        let spent = session.spent();
        Ok((session, spent))
    })?;
    measured(ground, "first tick", || {
        session.observe(&graph, shape.observed(shape.ticks))?;
        Ok(((), session.spent()))
    })?;
    seen.push(last(&mut session)?);
    measured(ground, "first save", || {
        sessions.save(&mut repo, NAME, &mut session)?;
        Ok(((), Spent::default()))
    })?;
    Ok(seen)
}
fn run(dir: &Path, [width, layers, ticks, bytes]: [u64; 4]) -> Outcome<()> {
    let shape = Shape {
        width: width.max(2),
        layers: layers.max(1),
        ticks: ticks.max(4),
        words: bytes.div_ceil(8) as usize,
    };
    let (occurrences, value) = (shape.occurrences(), 8 * shape.words as u64);
    println!(
        "occurrences={occurrences} ticks={} value_bytes={value}",
        shape.ticks
    );
    // Everything can change at a tick here. This is the last one, with a margin.
    let smallest = limit(value, occurrences, occurrences, 1);
    let mut limits = vec![1 << 40, smallest, 0];
    let mut first = None;
    let mut number = 0;
    while number < limits.len() {
        let file = dir.join(number.to_string());
        let (tip, held, written) = save(&file, shape, limits[number])?;
        let size = fs::metadata(&file)?.len();
        println!(
            "limit={} held={held} file={size} results_written={written}",
            limits[number]
        );
        if number == 0 {
            limits.splice(1..1, [held / 10, held / 100]);
        }
        let seen = steps(&file, shape, tip, limits[number])?;
        // The limit changes what is done again, and no answer.
        assert_eq!(first.get_or_insert_with(|| seen.clone()), &seen);
        fs::remove_file(&file)?;
        number += 1;
    }
    Ok(())
}
fn main() {
    let dir = env::temp_dir().join(format!("knotrail-limits-{}", process::id()));
    finish((|| {
        let given = env::args().skip(1).map(|n| n.parse::<u64>());
        let given = given.collect::<Result<Vec<_>, _>>()?;
        let shapes = match given.is_empty() {
            true => SHAPES.to_vec(),
            false => vec![given.try_into()?],
        };
        fs::create_dir(&dir)?;
        let outcome = shapes.into_iter().try_for_each(|shape| run(&dir, shape));
        fs::remove_dir_all(&dir)?;
        outcome
    })());
}
