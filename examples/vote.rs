//! A vote in which only the two most trusted members count. What would change
//! without a voice, with other trust, or with other wiring? Each question is
//! tried on the running session and taken back.
//!
//! cargo run --example vote --features compute
#[allow(dead_code)]
mod support;

use knotrail::{
    compute::{Call, Dependence, Operations, Options, Probe, Session, Trace},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Store},
    snapshot::{pin, Id, Pin},
};
use std::convert::Infallible;
use support::{finish, Outcome};

/// How much a member is trusted.
const TRUST: &str = "Trust";
/// What a member says.
const OPINION: &str = "Opinion";
/// Who counts: the most trusted ones.
const CHOICE: &str = "Choice";
/// What a member adds to the result: nothing, unless chosen.
const VOICE: &str = "Voice";
const RESULT: &str = "Result";
/// How the choice was made, for the minutes.
const MINUTES: &str = "Minutes";
const READS: &str = "READS";

const SEATS: usize = 2;
const MEMBERS: [(&str, i64, i64); 3] = [("Ada", 9, 5), ("Ben", 6, -2), ("Cleo", 4, -8)];
const COUNT: Id = MEMBERS.len() as Id;
/// Occurrences: a trust, an opinion and a voice for each member, then the rest.
const CHOSEN: Id = 1 + 3 * COUNT;
const TOTAL: Id = CHOSEN + 1;
const NOTES: Id = CHOSEN + 2;
const fn trust(member: Id) -> Id {
    1 + member
}
const fn opinion(member: Id) -> Id {
    1 + COUNT + member
}
const fn voice(member: Id) -> Id {
    1 + 2 * COUNT + member
}
const BEN: Id = 1;
const CLEO: Id = 2;
const LIMITS: Options = Options {
    operations: 1000,
    workers: 1,
    remembered: 0,
    ..Options::DEFAULT
};

struct Council;
impl Operations for Council {
    /// One number, or the members chosen.
    type Value = Vec<i64>;
    type Error = Infallible;
    fn version(&self) -> Pin {
        pin(b"council 1")
    }
    fn identity(&self, value: &Vec<i64>) -> Pin {
        pin(&value
            .iter()
            .flat_map(|n| n.to_le_bytes())
            .collect::<Vec<_>>())
    }
    /// A voice needs to know who was chosen, and the result what the voices add.
    /// Neither needs to know why. The minutes do.
    fn dependence(&self, _: &Outgoing<'_>, target: &Occurrence<'_>) -> Dependence {
        match target.record.label {
            CHOICE | VOICE => Dependence::Value,
            _ => Dependence::History,
        }
    }
    fn run(&self, call: Call<'_, Vec<i64>>) -> Result<Vec<i64>, Infallible> {
        let first = call.inputs.first().and_then(|input| input.value());
        let read = || call.inputs.iter().filter_map(|input| input.value());
        Ok(match call.node.record.label {
            TRUST | OPINION => call.observed.cloned().unwrap_or(vec![0]),
            CHOICE => {
                let mut ranked: Vec<(i64, i64)> =
                    (0..).zip(read()).map(|(m, t)| (-t[0], m)).collect();
                ranked.sort_unstable();
                let mut chosen: Vec<i64> = ranked.iter().take(SEATS).map(|(_, m)| *m).collect();
                chosen.sort_unstable();
                chosen
            }
            VOICE => {
                // The opinion of a member who was not chosen is not looked at,
                // so a change of it never runs this.
                let member = (call.node.id - voice(0)) as i64;
                let is_chosen = first.is_some_and(|chosen| chosen.contains(&member));
                let spoken = call.inputs.last().filter(|_| is_chosen);
                spoken
                    .and_then(|input| input.value().cloned())
                    .unwrap_or(vec![0])
            }
            _ => vec![read().flatten().sum()],
        })
    }
}
fn row(owner: Id, targets: impl IntoIterator<Item = Id>) -> Outcome<Edit> {
    let mut uses = vec![];
    for (slot, target) in (0..).zip(targets) {
        uses.push(EdgeDecl {
            id: 100 * owner + slot,
            target,
            port: 0,
            weight: 1.0,
            body: Body::new(READS, 1, &[])?,
        });
    }
    Ok(Edit::SetRow(owner, uses))
}
fn council() -> Outcome<Vec<Edit>> {
    let mut edits = vec![];
    let mut put = |id, label| -> Outcome<()> {
        edits.push(Edit::PutNode(id, Body::new(label, 1, &[])?));
        Ok(())
    };
    for member in 0..COUNT {
        put(trust(member), TRUST)?;
        put(opinion(member), OPINION)?;
        put(voice(member), VOICE)?;
    }
    put(CHOSEN, CHOICE)?;
    put(TOTAL, RESULT)?;
    put(NOTES, MINUTES)?;
    for member in 0..COUNT {
        edits.push(row(voice(member), [CHOSEN, opinion(member)])?);
    }
    edits.push(row(CHOSEN, (0..COUNT).map(trust))?);
    edits.push(row(TOTAL, (0..COUNT).map(voice))?);
    edits.push(row(NOTES, (0..COUNT).map(trust))?);
    Ok(edits)
}
/// What ran, and which results differ from before.
fn report(question: &str, probe: &Probe<'_, Council>, trace: &Trace) -> (usize, i64) {
    let total = probe.value(0, TOTAL).map_or(0, |total| total[0]);
    let changed = probe.effects().len();
    println!(
        "{question}\n  {} ran, {changed} values changed, result {total}",
        trace.ran()
    );
    (trace.ran(), total)
}
fn run() -> Outcome<()> {
    let mut store = Store::new();
    let tip = commit(&store, &[], &council()?)?.admit(&mut store)?;
    let graph = Graph::open(&store, tip)?;
    let mut session = Session::new(Council, &graph, LIMITS)?;
    let members = (0..).zip(MEMBERS);
    let given = members.flat_map(|(m, (_, t, o))| [(trust(m), vec![t]), (opinion(m), vec![o])]);
    session.observe(&graph, given)?;
    println!(
        "Ada and Ben count, result {}",
        session.value(0, TOTAL).map_or(0, |v| v[0])
    );

    // Ben stays chosen, but adds nothing. Only the result is added up again.
    let silent = session.probe(|probe| -> Outcome<_> {
        let trace = probe.intervene(&graph, 0, voice(BEN), Some(vec![0]))?;
        Ok(report("Ben is chosen and silent", probe, &trace))
    })?;
    assert_eq!(silent, (1, 5));

    // Ben is no longer eligible, so Cleo takes the seat.
    let replaced = session.probe(|probe| -> Outcome<_> {
        let trace = probe.intervene(&graph, 0, trust(BEN), Some(vec![1]))?;
        Ok(report("Ben is not trusted", probe, &trace))
    })?;
    assert_eq!(replaced.1, -3);

    // More trust for Ben chooses the same two. Only the choice and the minutes run.
    let same = session.probe(|probe| -> Outcome<_> {
        let trace = probe.intervene(&graph, 0, trust(BEN), Some(vec![8]))?;
        Ok(report("Ben is trusted more", probe, &trace))
    })?;
    assert_eq!(same, (2, 3));

    // Nobody listens to Cleo, and the engine noticed that without being told.
    let ignored = session.probe(|probe| -> Outcome<_> {
        let trace = probe.intervene(&graph, 0, opinion(CLEO), Some(vec![100]))?;
        Ok(report("Cleo thinks otherwise", probe, &trace))
    })?;
    assert_eq!(ignored, (0, 3));

    // Cleo's opinion is spoken by Ben's voice. No opinion changed.
    let swap = [
        row(voice(BEN), [CHOSEN, opinion(CLEO)])?,
        row(voice(CLEO), [CHOSEN, opinion(BEN)])?,
    ];
    let swapped = commit(&store, &[tip], &swap)?.admit(&mut store)?;
    let swapped = Graph::open(&store, swapped)?;
    let exchanged = session.probe(|probe| -> Outcome<_> {
        let trace = probe.revise(&swapped)?;
        Ok(report("Ben and Cleo exchange opinions", probe, &trace))
    })?;
    assert_eq!(exchanged.1, -3);

    assert_eq!(session.revision(), tip);
    println!(
        "After all that, result {}",
        session.value(0, TOTAL).map_or(0, |v| v[0])
    );
    assert_eq!(session.value(0, TOTAL), Some(&vec![3]));
    Ok(())
}
fn main() {
    finish(run());
}
