//! What becomes of a published replacement when somebody edits the graph around
//! it, with nothing new observed.
use crate::{
    check::{Outcome, Tick},
    demo::{short, Demo, HISTORY, MAIN},
    ops::Wider,
    program::{put, Part, ADD, PLACE},
    within::within,
};
use knotrail::{
    ordered2::{commit, revert, Edit, Graph, Merged},
    snapshot::Pin,
    substitution::{
        checks, receipts, requalify, requalify_at, substitute, Contract, Panel, Proposal, Receipt,
        Refusal, Standing, Verdict,
    },
};

/// The position whose place is changed, and the place it is given.
const MOVED: (usize, usize) = (3, 4);
const MOVED_AGAIN: (usize, usize) = (5, 6);

type Refused = Refusal<knotrail::compute::Refusal<String>>;

/// Publish a replacement and find its receipt again in the repository.
fn publish<C: Contract<Error = knotrail::compute::Refusal<String>>>(
    demo: &mut Demo,
    what: &str,
    edits: &[Edit],
    contract: &C,
) -> Outcome<Receipt> {
    let proposal = Proposal {
        original: demo.head()?,
        region: &demo.region,
        edits,
    };
    let done = substitute(&mut demo.repository, MAIN, proposal, contract)?;
    println!("{what}, published: {}", done.verdict());
    let made = done.receipt.candidate;
    let is_there = demo.head()? == made;
    demo.must(is_there, "the replacement is published");
    demo.revise(made)?;
    let kept = receipts(&demo.repository, made)?;
    let kept = kept.into_iter().find(|kept| *kept == done.receipt);
    Ok(kept.ok_or("the receipt was not kept")?)
}
/// Somebody else edits the head.
fn edit(demo: &mut Demo, what: &str, edits: &[Edit]) -> Outcome<()> {
    let next = commit(&demo.store, &[demo.head()?], edits)?;
    let tip = demo.repository.publish(MAIN, &next, &[])?;
    println!("a later edit, {what}: head {}", short(tip));
    demo.revise(tip)
}
fn moved((position, place): (usize, usize)) -> String {
    format!("position {position} gets the place of {place}")
}
/// Ask about the head, and keep the answer.
fn ask<C: Contract<Error = knotrail::compute::Refusal<String>>>(
    demo: &mut Demo,
    receipt: &Receipt,
    contract: &C,
) -> Outcome<Standing<C::Evidence>> {
    let head = demo.head()?;
    let asked: Result<_, Refused> = requalify_at(&mut demo.store, receipt, head, HISTORY, contract);
    let asked = asked?;
    asked.check.keep(&mut demo.repository)?;
    let uses = asked.with.part.boundary.outputs.len();
    println!(
        "  asked at {}, against the same without it, {uses} uses: {}",
        short(head),
        asked.check.verdict
    );
    let is_kept = checks(&demo.repository, receipt)?.contains(&asked.check);
    demo.must(is_kept, "the check is kept");
    Ok(asked)
}
/// Take a replacement back. The graph should be the one it was compared with.
fn take_back(demo: &mut Demo, receipt: &Receipt, without: Pin) -> Outcome<()> {
    let undone = revert(&demo.store, demo.head()?, receipt.candidate, HISTORY)?;
    let Merged::Clean(back) = undone else {
        return Err("a later change depends on the replacement".into());
    };
    let back = demo.repository.publish(MAIN, &back, &[])?;
    println!("  taken back: head {}", short(back));
    demo.must(back == without, "what is left is what it was compared with");
    demo.revise(back)
}
/// The table agrees with everything seen, also when asked again. After an edit
/// of something before it, it does not, on the same observations.
pub fn wrong<F: Fn() -> Wider>(
    demo: &mut Demo,
    table: &[Edit],
    panel: &Panel<Wider, F>,
) -> Outcome<()> {
    let receipt = publish(demo, "the table", table, panel)?;
    let place = put(demo.plan.place(MOVED.0), PLACE, MOVED.1)?;
    edit(demo, &moved(MOVED), &[place])?;
    let there = requalify(&mut demo.store, &receipt, panel)?;
    println!(
        "  asked where it was made: {}, reproduced: {:?}",
        there.trial.verdict(),
        there.is_reproduced
    );
    let is_blind = there.is_reproduced == Some(true);
    demo.must(is_blind, "the original question knows nothing of the edit");
    let asked = ask(demo, &receipt, panel)?;
    let (a, b) = (&asked.without.evidence, &asked.with.evidence);
    if let Some((tick, point)) = a.first_difference(b) {
        println!("  first difference: tick {tick}, {}", demo.point(point)?);
    }
    let is_out = asked.check.verdict == Verdict::Rejected;
    demo.must(is_out, "the edit exposes the table");
    take_back(demo, &receipt, asked.check.without)
}
/// An approximation is accepted within a tolerance, before and after an edit
/// that also reads the block in a new place.
pub fn close(
    demo: &mut Demo,
    what: &str,
    edits: &[Edit],
    seen: &[Tick],
    tolerance: f64,
) -> Outcome<()> {
    let needed = seen.len() as u64;
    let close = within(demo.panel(seen, needed), tolerance);
    let receipt = publish(demo, what, edits, &close)?;
    let is_named = |verdict: &Verdict| matches!(verdict, Verdict::Within { terms, .. } if *terms == close.terms);
    demo.must(is_named(&receipt.verdict), "the receipt names the terms");
    let kept = receipt.before.len() + receipt.after.len();
    println!("  its receipt keeps {kept} bytes of evidence");
    let plan = demo.plan;
    let feeds = [0, plan.positions - 1].map(|p| plan.part(demo.layer, p, Part::Feed));
    let reader = [
        put(plan.place(MOVED_AGAIN.0), PLACE, MOVED_AGAIN.1)?,
        put(plan.audit(), ADD, 0)?,
        plan.reads(plan.audit(), &feeds)?,
    ];
    let said = format!("{}, and a new sum reads the block", moved(MOVED_AGAIN));
    edit(demo, &said, &reader)?;
    let asked = ask(demo, &receipt, &close)?;
    demo.must(is_named(&asked.check.verdict), "it is still close enough");
    let strict = ask(demo, &receipt, &demo.panel(seen, needed))?;
    let is_out = strict.check.verdict == Verdict::Rejected;
    demo.must(is_out, "bit for bit it is not the same");
    take_back(demo, &receipt, asked.check.without)
}
/// The block that is meant to be equal stays equal after an edit.
pub fn exact<F: Fn() -> Wider>(
    demo: &mut Demo,
    fused: &[Edit],
    panel: &Panel<Wider, F>,
) -> Outcome<()> {
    let receipt = publish(demo, "the fused block", fused, panel)?;
    let own = [MOVED, MOVED_AGAIN].map(|(position, _)| (position, position));
    let places = own.map(|(position, place)| put(demo.plan.place(position), PLACE, place));
    let places = places.into_iter().collect::<Result<Vec<_>, _>>()?;
    edit(demo, "both positions get their own place again", &places)?;
    let asked = ask(demo, &receipt, panel)?;
    let is_same = asked.check.verdict == Verdict::Accepted;
    demo.must(is_same, "the fused block still passes");
    take_back(demo, &receipt, asked.check.without)?;
    // The new sum is all that is left of these edits.
    let count = |commit| Graph::open(&demo.store, commit)?.counts();
    let (now, first) = (count(demo.head()?)?, count(demo.root)?);
    println!("  operations and uses: {now:?}, in the original {first:?}");
    Ok(())
}
