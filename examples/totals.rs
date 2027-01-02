//! What saving costs where the history of everything grows. Each total rests on its own
//! value of yesterday, so its provenance is new at every tick, also where nothing
//! arrived and the value stays the same. A save writes a row for each of them.
//!
//! cargo run --release --example totals --features compute,sqlite -- 1000 1000 1500000
//!
//! The numbers are occurrences, ticks and the limit in bytes on saved results, or 0 for
//! none. A fourth one saves after every so many ticks from the beginning, in place of
//! once after all of them.
#[path = "support/counting.rs"]
mod counting;
#[path = "support/instructions.rs"]
mod instructions;
#[path = "support/step.rs"]
mod step;
#[allow(dead_code)]
mod support;

use knotrail::{
    compute::{Call, Codec, Dependence, Operations, Options, Session, Sessions, Spent},
    ordered2::{
        commit, Body, Durability, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Repository, Store,
    },
    pin, Id, Pin,
};
use std::{env, fs, path::Path, process, sync::Arc, time::Instant};
use step::measured;
use support::{finish, percentiles, short, Outcome};

const NAME: &str = "totals";
/// Saves after one more tick each.
const LATER: u64 = 50;

/// Adds what arrives to its own total of yesterday.
struct Totals;
impl Operations for Totals {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn delay(&self, _: &Outgoing<'_>) -> u64 {
        1
    }
    /// Without news a total stays what it was and does not run.
    fn dependence(&self, _: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        Dependence::Value
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, ()> {
        let before = call.inputs.iter().filter_map(|i| i.value()).sum::<u64>();
        Ok(before + call.observed.copied().unwrap_or(0))
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
}
struct Bytes;
impl Codec for Bytes {
    type Value = u64;
    fn version(&self) -> Pin {
        pin(b"u64, little endian")
    }
    fn encode(&self, value: &u64) -> Vec<u8> {
        value.to_le_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<u64> {
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }
}
struct Work {
    occurrences: u64,
    ticks: u64,
    limit: u64,
    every: u64,
}
impl Work {
    fn edits(&self) -> Outcome<Vec<Edit>> {
        let mut edits = vec![];
        for id in 1..=self.occurrences {
            let yesterday = EdgeDecl {
                id,
                target: id,
                port: 0,
                weight: 1.0,
                body: Body::new("YESTERDAY", 1, &[])?,
            };
            edits.push(Edit::PutNode(id, Body::new("Total", 1, &[])?));
            edits.push(Edit::SetRow(id, vec![yesterday]));
        }
        Ok(edits)
    }
    /// The one that something arrives at.
    fn observed(&self, tick: u64) -> Id {
        tick % self.occurrences + 1
    }
}
fn run(dir: &Path, work: &Work) -> Outcome<()> {
    let file = dir.join("graph");
    let mut store = Store::new();
    let mut repo = Repository::create(&file, Durability::Device)?;
    let first = commit(&store, &[], &work.edits()?)?;
    repo.publish("main", &first, &[])?;
    let tip = first.admit(&mut store)?;
    let graph = Graph::open(&store, tip)?;
    let sessions = Arc::new(Sessions::of(&mut repo, Bytes, work.limit)?);
    let ground = counting::live();

    let mut session = Session::new(Totals, &graph, Options::DEFAULT)?;
    let (mut saves, mut rows, mut millis, mut count) = (0, 0, 0.0, Some(0));
    for tick in 0..work.ticks {
        session.observe(&graph, [(work.observed(tick), 1)])?;
        if (tick + 1) % work.every == 0 || tick + 1 == work.ticks {
            let (start, before) = (Instant::now(), instructions::so_far());
            sessions.save(&mut repo, NAME, &mut session)?;
            millis += start.elapsed().as_secs_f64() * 1e3;
            let more = instructions::so_far()
                .zip(before)
                .map(|(now, then)| now - then);
            count = count.zip(more).map(|(sum, more)| sum + more);
            saves += 1;
            rows += sessions.written().rows;
        }
    }
    let millions = count.map_or("?".into(), |n| (n / 1_000_000).to_string());
    println!("saves={saves} rows={rows} minstr={millions} ms={millis:.1}");
    let mut millis = vec![];
    for tick in work.ticks..work.ticks + LATER {
        session.observe(&graph, [(work.observed(tick), 1)])?;
        let start = Instant::now();
        sessions.save(&mut repo, NAME, &mut session)?;
        millis.push(start.elapsed().as_secs_f64() * 1e3);
    }
    percentiles("later_save", millis);
    let (held, size) = (sessions.held(&repo)?, fs::metadata(&file)?.len());
    let last = sessions.written();
    println!(
        "rows={} results={} held={held} file={size}",
        last.rows, last.results
    );
    let ticks = session.ticks();
    drop(session);

    // Every step begins with a session that was just opened.
    let open = || -> Outcome<Session<Totals>> {
        let opened = sessions.open(&repo, NAME, Totals, &store, Options::DEFAULT);
        opened?.ok_or("nothing was saved").map_err(Into::into)
    };
    let mut session = measured(ground, "open", || {
        let session = open()?;
        let spent: Spent = session.spent();
        Ok((session, spent))
    })?;
    measured(ground, "first tick", || {
        session.observe(&graph, [(work.observed(ticks), 1)])?;
        Ok(((), session.spent()))
    })?;
    let answer = |session: &mut Session<Totals>, node| -> Outcome<String> {
        let last = session.ticks() - 1;
        session.demand(&graph, last, [node])?;
        let provenance = session
            .provenance(last, node)
            .ok_or("it has no provenance")?;
        Ok(format!(
            "{:?} {}",
            session.value(last, node),
            short(provenance)
        ))
    };
    let mut answers = vec![answer(&mut session, work.observed(ticks))?];
    drop(session);
    let hundredth = ticks / 100 + 1;
    for (place, tick) in [
        ("near the end", ticks - hundredth),
        ("in the middle", ticks / 2),
        ("near the start", hundredth),
    ] {
        let mut session = open()?;
        let node = work.observed(tick);
        // Without the observation the total is again that of the tick before.
        measured(ground, &format!("withdraw {place}"), || {
            session.withdraw(&graph, tick, node)?;
            Ok(((), session.spent()))
        })?;
        answers.push(answer(&mut session, node)?);
    }
    // The same for every limit.
    println!("answers={answers:?}");
    Ok(())
}
fn main() {
    let dir = env::temp_dir().join(format!("knotrail-totals-{}", process::id()));
    finish((|| {
        let mut sizes = env::args().skip(1).map(|n| n.parse::<u64>());
        let mut size = |default| sizes.next().unwrap_or(Ok(default));
        let (occurrences, ticks) = (size(1000)?.max(1), size(1000)?.max(1));
        let limit = Some(size(1_500_000)?).filter(|limit| *limit > 0);
        let work = Work {
            occurrences,
            ticks,
            limit: limit.unwrap_or(1 << 40),
            every: size(ticks)?.max(1),
        };
        fs::create_dir(&dir)?;
        let outcome = run(&dir, &work);
        fs::remove_dir_all(&dir)?;
        outcome
    })());
}
