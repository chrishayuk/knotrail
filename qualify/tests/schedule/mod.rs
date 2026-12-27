//! A building schedule, which has nothing to do with numbers in a model. A task
//! ends some days after the last of those it waits for. Much of what changes
//! leaves the end of the project as it was.
use knotrail::{
    compute::{Call, Codec, Dependence, Operations, Options},
    ordered2::{Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Value},
    pin, Id, Pin,
};
use knotrail_qualify::{
    exchanged, Change, Dice, Expect, Outcome, Qualification, Step, Subject, Way,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicU64, Ordering::Relaxed},
    sync::Mutex,
};

pub const GIVEN: &str = "Given";
const TASK: &str = "Task";
/// A task that is over. Whoever records its end needs no history of it.
const SETTLED: &str = "Settled";
/// Days between the ends of two tasks, so the order of its uses matters.
const SLACK: &str = "Slack";
/// Which task the last one waited for.
const BLAME: &str = "Blame";
/// Keeps a record of how the end came about.
const RECORD: &str = "Record";
const DAYS: &str = "days";
const AFTER: &str = "AFTER";
const STARTS: Id = 2;
const TASKS: Id = 40;
pub const LAST: Id = STARTS + TASKS;
const SLACKS: Id = 8;
pub const BLAMED: Id = LAST + SLACKS + 1;
pub const RECORDED: Id = BLAMED + 1;

/// When something ends, and which input was the last to end.
#[derive(Clone, Debug, PartialEq)]
pub struct End {
    pub day: u64,
    pub last: Id,
}
/// Mistakes that a consumer can make.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    None,
    /// The identity covers the day only, but blame reads the other half and
    /// says that it depends on the value alone.
    HalfIdentity,
    /// A task keeps its first answer.
    Stale,
    /// Slack takes its second input from a table on the side instead of the
    /// use, so the engine does not know that it was read.
    MissedUse,
    /// Every fifth run is a day late.
    Impure,
}
pub struct Site {
    fault: Fault,
    first: Mutex<BTreeMap<Id, End>>,
    table: Mutex<BTreeMap<Id, u64>>,
    runs: AtomicU64,
}
impl Site {
    pub fn new(fault: Fault) -> Self {
        Self {
            fault,
            first: Mutex::default(),
            table: Mutex::default(),
            runs: AtomicU64::new(0),
        }
    }
}
impl Operations for Site {
    type Value = End;
    type Error = String;
    fn version(&self) -> Pin {
        [4; 32]
    }
    fn identity(&self, end: &End) -> Pin {
        match self.fault {
            Fault::HalfIdentity => pin(&end.day.to_le_bytes()),
            _ => pin(&Ends.encode(end)),
        }
    }
    fn dependence(&self, edge: &Outgoing<'_>, target: &Occurrence<'_>) -> Dependence {
        match edge.owner {
            RECORDED if target.record.label != SETTLED => Dependence::History,
            _ => Dependence::Value,
        }
    }
    fn run(&self, call: Call<'_, End>) -> Result<End, String> {
        let end = |slot: usize| call.inputs.get(slot).and_then(|input| input.value());
        let id = call.node.id;
        let day = |day| End { day, last: 0 };
        let out = match call.node.record.label {
            GIVEN => call.observed.cloned().ok_or("no start")?,
            TASK | SETTLED => {
                let Some(Value::Uint(days)) = call.node.record.get(DAYS) else {
                    return Err("no days".into());
                };
                let ends = call
                    .inputs
                    .iter()
                    .map(|i| Some((i.value()?.day, i.edge.target)));
                let ends = ends.collect::<Option<Vec<_>>>().ok_or("no end")?;
                let (day, last) = ends.into_iter().max().unwrap_or_default();
                End {
                    day: day + days,
                    last,
                }
            }
            SLACK => {
                let second = match self.fault {
                    Fault::MissedUse => {
                        let target = call.inputs[1].edge.target;
                        let known = self.table.lock().unwrap().get(&target).copied();
                        known.or_else(|| end(1).map(|e| e.day))
                    }
                    _ => end(1).map(|e| e.day),
                };
                let first = end(0).ok_or("no first")?.day;
                day(first.saturating_sub(second.ok_or("no second")?))
            }
            BLAME => day(end(0).ok_or("no end")?.last),
            RECORD => {
                let history = call.inputs[0].history();
                day(history.map_or(0, |h| u64::from_le_bytes(h[..8].try_into().unwrap())))
            }
            other => return Err(format!("nobody does {other}")),
        };
        let runs = self.runs.fetch_add(1, Relaxed);
        self.table.lock().unwrap().insert(id, out.day);
        Ok(match self.fault {
            Fault::Stale => self.first.lock().unwrap().entry(id).or_insert(out).clone(),
            Fault::Impure if runs % 5 == 4 => day(out.day + 1),
            _ => out,
        })
    }
}
pub struct Ends;
impl Codec for Ends {
    type Value = End;
    fn version(&self) -> Pin {
        pin(b"day and last, u64, little endian")
    }
    fn encode(&self, end: &End) -> Vec<u8> {
        [end.day, end.last].map(u64::to_le_bytes).concat()
    }
    fn decode(&self, bytes: &[u8]) -> Option<End> {
        let (day, last) = bytes.split_first_chunk::<8>()?;
        Some(End {
            day: u64::from_le_bytes(*day),
            last: u64::from_le_bytes(last.try_into().ok()?),
        })
    }
}
/// A small number for an identity or for days.
fn roll(dice: &mut Dice, most: u64) -> u64 {
    dice.below(most as usize) as u64
}
fn body(label: &str, days: u64) -> Body {
    Body::new(label, 1, &[(DAYS, Value::Uint(days))]).unwrap()
}
fn after(owner: Id, targets: &[Id]) -> Edit {
    let uses = (1..).zip(targets).map(|(n, target)| EdgeDecl {
        id: owner * 100 + n,
        target: *target,
        port: 0,
        weight: 1.0,
        body: Body::new(AFTER, 1, &[]).unwrap(),
    });
    Edit::SetRow(owner, uses.collect())
}
/// Two or three earlier ones.
fn earlier(dice: &mut Dice, id: Id) -> Vec<Id> {
    let recent = id.saturating_sub(8).max(1);
    let count = 2 + roll(dice, 2);
    (0..count)
        .map(|_| recent + roll(dice, id - recent))
        .collect()
}
fn site(dice: &mut Dice) -> Vec<Edit> {
    let mut edits: Vec<Edit> = (1..=STARTS)
        .map(|id| Edit::PutNode(id, body(GIVEN, 0)))
        .collect();
    for id in STARTS + 1..=LAST {
        edits.push(Edit::PutNode(id, body(TASK, 1 + roll(dice, 9))));
        edits.push(after(id, &earlier(dice, id)));
    }
    for id in LAST + 1..=LAST + SLACKS {
        edits.push(Edit::PutNode(id, body(SLACK, 0)));
        let one = STARTS + 1 + roll(dice, TASKS);
        edits.push(after(id, &[LAST, one]));
    }
    edits.push(Edit::PutNode(BLAMED, body(BLAME, 0)));
    edits.push(after(BLAMED, &[LAST]));
    edits
}
pub fn subject<'s>(make: &'s dyn Fn() -> Site, seed: u64) -> Subject<'s, Site, Ends> {
    Subject {
        operations: make,
        codec: &|| Ends,
        graph: site(&mut Dice(seed)),
        observed: (1..=STARTS)
            .map(|id| (id, End { day: id, last: 0 }))
            .collect(),
        options: Options {
            operations: 1 << 16,
            workers: 1,
            remembered: if seed.is_multiple_of(2) { 0 } else { 1 << 12 },
            ..Options::DEFAULT
        },
    }
}
/// Put the record at the end, or take it away.
pub fn record(is_kept: bool) -> Vec<Edit> {
    match is_kept {
        true => vec![
            Edit::PutNode(RECORDED, body(RECORD, 0)),
            after(RECORDED, &[LAST]),
        ],
        false => vec![Edit::SetRow(RECORDED, vec![]), Edit::RemoveNode(RECORDED)],
    }
}
/// Say that a task is over, or that it is not. Its end stays the same.
pub fn settle(graph: &Graph<'_>, task: Id, is_over: bool) -> Outcome<Edit> {
    let label = if is_over { SETTLED } else { TASK };
    let node = graph.get(task)?;
    let Some(Value::Uint(days)) = node.record.get(DAYS) else {
        return Err("no days".into());
    };
    Ok(Edit::PutNode(task, body(label, days)))
}
/// New tasks, each after the one before, the first after some old one. If the
/// last task waits for them as well, they can matter.
pub fn more_tasks(first: Id, last_reads: &[Id]) -> Vec<Edit> {
    let mut edits = vec![];
    for id in first..first + 3 {
        edits.push(Edit::PutNode(id, body(TASK, 2)));
        let before = if id == first { STARTS + 1 } else { id - 1 };
        edits.push(after(id, &[before]));
    }
    edits.push(after(LAST, last_reads));
    edits
}
/// Random changes of all kinds.
pub fn wander(
    site: &mut Qualification<'_, Site, Ends>,
    dice: &mut Dice,
    steps: usize,
) -> Outcome<()> {
    let mut replaced = BTreeSet::new();
    for n in 0..steps {
        let task = STARTS + 1 + roll(dice, TASKS);
        let days = 1 + roll(dice, 9);
        let way = match dice.below(4) {
            0 => Way::Try,
            1 => Way::Interrupted,
            _ => Way::Keep,
        };
        let edit = |edits| Change::Edit(edits);
        let step = match dice.below(8) {
            // The latest of the same tasks is the same in any order.
            0 | 1 => {
                let edit = exchanged(&site.graph()?, task, [0, 1])?;
                Step::new("exchange", "exchange", Change::Edit(vec![edit]))
                    .expecting(Expect::Same { ran: 1 })
            }
            2 | 3 => {
                let edits = vec![Edit::PutNode(task, body(TASK, days))];
                Step::new("days", "days", edit(edits))
            }
            4 => {
                let edits = vec![after(task, &earlier(dice, task))];
                Step::new("uses", "uses", edit(edits))
            }
            5 => {
                let end = End { day: days, last: 0 };
                if way != Way::Try {
                    replaced.insert(task);
                }
                Step::new("replace", "replace", Change::Replace(task, end))
            }
            // Its own value in its place changes nothing today. Whatever is
            // changed behind it later must then change nothing either.
            6 => {
                let same = site.value(task).ok_or("no value")?.clone();
                if way != Way::Try {
                    replaced.insert(task);
                }
                Step::new("pin", "pin", Change::Replace(task, same))
                    .expecting(Expect::Same { ran: 0 })
            }
            _ => match replaced.pop_last() {
                Some(id) => Step::new("restore", "restore", Change::Restore(id)),
                None => continue,
            },
        };
        let is_pinned = matches!(step.change, Change::Edit(_)) && replaced.contains(&task);
        let step = match step.expect {
            Expect::Same { .. } if is_pinned => step.expecting(Expect::Same { ran: 0 }),
            _ => step,
        };
        if matches!(step.change, Change::Restore(_)) {
            site.step(step)?;
        } else {
            site.step(step.by(way))?;
        }
        if n % 20 == 10 {
            let edits = vec![Edit::PutNode(task, Body::new("Dream", 1, &[])?)];
            if !replaced.contains(&task) {
                site.step(Step::new("refused", "dream", edit(edits)).expecting(Expect::Refused))?;
            }
        }
    }
    Ok(())
}
