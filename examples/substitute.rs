//! Replace part of a spreadsheet, find out later that it was wrong and take it
//! back without losing the work done since.
use knotrail::{
    compute::{Call, Operations, Options},
    ordered2::*,
    pin,
    substitution::*,
    Id, Pin,
};
use std::{collections::BTreeSet, fmt::Debug};

const MAIN: &str = "main";
type Outcome<T> = Result<T, String>;
fn text(e: impl Debug) -> String {
    format!("{e:?}")
}
/// How many values each reader must have seen before agreement counts.
const ENOUGH: u64 = 3;
/// How many commits to search when something is taken back.
const HISTORY: usize = 100;
/// Labels of the formulas.
mod cell {
    pub const INPUT: &str = "Input";
    pub const SUM: &str = "Sum";
    pub const TWICE: &str = "Twice";
    pub const FIRST: &str = "First";
}
struct Sheet;
impl Operations for Sheet {
    type Value = i64;
    type Error = ();
    fn version(&self) -> Pin {
        pin(b"example/sheet/2")
    }
    fn identity(&self, value: &i64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn run(&self, call: Call<'_, i64>) -> Result<i64, ()> {
        let mut values = call.inputs.iter().filter_map(|input| input.value());
        match call.node.record.label {
            cell::INPUT => call.observed.copied().ok_or(()),
            cell::SUM => Ok(values.sum()),
            cell::TWICE => values.next().map(|value| value * 2).ok_or(()),
            cell::FIRST => values.next().copied().ok_or(()),
            _ => Err(()),
        }
    }
}
/// The cells: an amount, a discount, two steps, the total and a note on it.
const AMOUNT: Id = 1;
const DISCOUNT: Id = 2;
const DOUBLED: Id = 3;
const REDUCED: Id = 4;
const TOTAL: Id = 5;
const NOTE: Id = 6;

fn put(id: Id, label: &str) -> Outcome<Edit> {
    let body = Body::new(label, id, &[]).map_err(text)?;
    Ok(Edit::PutNode(id, body))
}
fn wire(id: Id, target: Id) -> Outcome<EdgeDecl> {
    Ok(EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.,
        body: Body::new("Input", id, &[]).map_err(text)?,
    })
}
fn row(owner: Id, uses: &[(Id, Id)]) -> Outcome<Edit> {
    let uses = uses.iter().map(|(id, target)| wire(*id, *target));
    Ok(Edit::SetRow(owner, uses.collect::<Outcome<_>>()?))
}
/// Compares what reads the region after each amount, with no discount or some.
fn panel(ticks: &[(i64, i64)]) -> Panel<Sheet, impl Fn() -> Sheet> {
    let observe = |(amount, discount): &(i64, i64)| vec![(AMOUNT, *amount), (DISCOUNT, *discount)];
    Panel {
        operations: || Sheet,
        options: Options {
            operations: 100,
            workers: 1,
            remembered: 0,
            ..Options::DEFAULT
        },
        observations: ticks.iter().map(observe).collect(),
        from: 0,
        scope: Scope::Graph,
        watched: BTreeSet::new(),
        needed: ENOUGH,
    }
}
fn report(name: &str, trial: &Trial<Behaviour>) {
    let (before, after) = (&trial.original, &trial.candidate);
    let mut verdict = trial.verdict().to_string();
    if let Some((tick, _)) = before.evidence.first_difference(&after.evidence) {
        verdict += &format!(", differs at tick {tick}");
    }
    println!(
        "{name}: {:?} for {:?}, {verdict}",
        after.part.region, before.part.region
    );
}
fn run(repository: &mut Repository) -> Outcome<()> {
    // total = first(amount + amount + discount)
    let sheet = [
        put(AMOUNT, cell::INPUT)?,
        put(DISCOUNT, cell::INPUT)?,
        put(DOUBLED, cell::SUM)?,
        put(REDUCED, cell::SUM)?,
        put(TOTAL, cell::FIRST)?,
        put(NOTE, cell::FIRST)?,
        row(DOUBLED, &[(10, AMOUNT), (11, AMOUNT)])?,
        row(REDUCED, &[(12, DOUBLED), (13, DISCOUNT)])?,
        row(TOTAL, &[(14, REDUCED)])?,
        row(NOTE, &[(15, TOTAL)])?,
    ];
    let first = commit(&Store::new(), &[], &sheet).map_err(text)?;
    let root = repository.publish(MAIN, &first, &[]).map_err(text)?;

    // Everything between the total and the two inputs.
    let store = repository.load(Verify::Now).map_err(text)?;
    let graph = Graph::open(&store, root).map_err(text)?;
    let region = between(&graph, [REDUCED], &[AMOUNT, DISCOUNT].into()).map_err(text)?;

    // One cell for two. It forgets the discount, but nobody tried one.
    let shorter = [
        put(REDUCED, cell::TWICE)?,
        row(REDUCED, &[(16, AMOUNT)])?,
        row(DOUBLED, &[])?,
        Edit::RemoveNode(DOUBLED),
    ];
    let proposal = |edits| Proposal {
        original: root,
        region: &region,
        edits,
    };
    let half = [put(DOUBLED, cell::FIRST)?];
    // With an amount of zero, once looks like twice. One tick is not enough.
    let single = panel(&[(0, 0)]);
    let early = substitute(repository, MAIN, proposal(&half), &single).map_err(text)?;
    report("only once, tried once", &early);
    let few = panel(&[(0, 0), (7, 0), (-4, 0)]);
    let bad = substitute(repository, MAIN, proposal(&half), &few).map_err(text)?;
    report("only once", &bad);
    let good = substitute(repository, MAIN, proposal(&shorter), &few).map_err(text)?;
    report("one cell", &good);
    let accepted = good.receipt.candidate;

    // Somebody changes another cell.
    let mut store = repository.load(Verify::Now).map_err(text)?;
    let later = commit(&store, &[accepted], &[put(NOTE, cell::TWICE)?]).map_err(text)?;
    let tip = repository.publish(MAIN, &later, &[]).map_err(text)?;
    later.admit(&mut store).map_err(text)?;

    // A discount turns up. Try the recorded replacement with it.
    let kept = receipts(repository, accepted).map_err(text)?;
    let receipt = kept.first().ok_or("no receipt")?;
    let more = panel(&[(0, 0), (7, 0), (-4, 0), (7, -1)]);
    let again = requalify(&mut store, receipt, &more).map_err(text)?;
    report("one cell, tried again", &again.trial);

    let Merged::Clean(back) = revert(&store, tip, accepted, HISTORY).map_err(text)? else {
        return Err("a later change depends on the replacement".into());
    };
    let back_pin = repository.publish(MAIN, &back, &[]).map_err(text)?;
    let store = repository.load(Verify::Now).map_err(text)?;
    let now = Graph::open(&store, back_pin).map_err(text)?;
    let label = |id| now.get(id).map(|cell| cell.record.label).map_err(text);
    println!(
        "taken back: cell {REDUCED} is {} again, cell {NOTE} stays {}",
        label(REDUCED)?,
        label(NOTE)?
    );
    Ok(())
}
fn main() -> Outcome<()> {
    let mut repository =
        Repository::create(std::path::Path::new(":memory:"), Durability::Device).map_err(text)?;
    run(&mut repository)
}
