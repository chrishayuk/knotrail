//! The feed-forward block of one layer as a region, and what can replace it.
use crate::{
    ops::{Name, AT, HELD},
    program::{Part, Plan},
};
use knotrail::{
    ordered2::{Body, Edit, Graph, Value},
    snapshot::{Error, Id},
    substitution::{between, boundary, Connection},
};
use std::collections::{BTreeMap, BTreeSet};

/// Where the replacements come from, as the model's own occurrences do.
const ORIGIN: Id = 1;
/// How many crossing uses to print of each kind.
const SHOWN: usize = 3;
const PARTS: [(Part, &str); 8] = [
    (Part::AttentionNorm, "norm before attention"),
    (Part::Key, "key"),
    (Part::Value, "value"),
    (Part::Attention, "attention"),
    (Part::AttentionSum, "sum after attention"),
    (Part::FeedNorm, "norm before feed-forward"),
    (Part::Feed, "feed-forward"),
    (Part::FeedSum, "sum after feed-forward"),
];

/// What each occurrence of the model is, for people.
pub fn names(plan: &Plan) -> BTreeMap<Id, String> {
    let mut names = BTreeMap::from([(plan.scores(), "scores".to_string())]);
    for position in 0..plan.positions {
        let at = format!("position {position}");
        names.insert(plan.token(position), format!("token, {at}"));
        names.insert(plan.place(position), format!("place, {at}"));
        names.insert(plan.start(position), format!("token plus place, {at}"));
        names.insert(plan.last_norm(position), format!("last norm, {at}"));
        for layer in 0..plan.layers {
            for (part, name) in PARTS {
                let id = plan.part(layer, position, part);
                names.insert(id, format!("{name}, layer {layer}, {at}"));
            }
        }
    }
    names
}
/// Everything between what the block gives and what it is given, at every
/// position: the norm and the feed-forward part.
pub fn block(graph: &Graph<'_>, plan: &Plan, layer: usize) -> Result<BTreeSet<Id>, Error> {
    let of = |part| (0..plan.positions).map(move |p| plan.part(layer, p, part));
    between(graph, of(Part::Feed), &of(Part::AttentionSum).collect())
}
/// Print which uses enter the region, which leave it and what it rests on.
pub fn show(
    graph: &Graph<'_>,
    region: &BTreeSet<Id>,
    names: &BTreeMap<Id, String>,
) -> Result<(), Error> {
    let name = |id: &Id| names.get(id).map_or("?", String::as_str);
    let labels = |ids: &BTreeSet<Id>| -> Result<String, Error> {
        let mut counts = BTreeMap::<&str, usize>::new();
        for id in ids {
            *counts.entry(graph.get(*id)?.record.label).or_default() += 1;
        }
        let counts = counts.iter().map(|(label, n)| format!("{n} {label}"));
        Ok(counts.collect::<Vec<_>>().join(", "))
    };
    let found = boundary(graph, region)?;
    println!("region: {} occurrences ({})", region.len(), labels(region)?);
    let list = |title: &str, uses: &[Connection]| {
        println!("{title}: {} uses", uses.len());
        for e in uses.iter().take(SHOWN) {
            let (owner, target) = (name(&e.owner), name(&e.target));
            let Connection { edge, slot, .. } = e;
            println!("  use {edge}, slot {slot} of [{owner}] reads [{target}]");
        }
        if uses.len() > SHOWN {
            println!("  and {} more of the same kind", uses.len() - SHOWN);
        }
    };
    list("entering, the region reads", &found.inputs);
    list("leaving, read from the region", &found.outputs);
    let read = found.inputs.iter().map(|e| e.target);
    let behind = between(graph, read, &BTreeSet::new())?;
    println!(
        "depends on: {} occurrences behind those uses ({})",
        behind.len(),
        labels(&behind)?
    );
    Ok(())
}
/// One operation at each position instead of the norm and the feed-forward
/// part. It reads what the norm read, and the sum after it goes on reading it.
pub fn replaced(
    plan: &Plan,
    layer: usize,
    label: &str,
    held: Option<Name>,
) -> Result<Vec<Edit>, Error> {
    let mut properties = vec![(AT, Value::Uint(layer as u64))];
    properties.extend(held.map(|(name, length)| (HELD, Value::Resource(name, length))));
    let mut edits = vec![];
    for position in 0..plan.positions {
        let [sum, norm, feed] =
            [Part::AttentionSum, Part::FeedNorm, Part::Feed].map(|p| plan.part(layer, position, p));
        let body = Body::new(label, ORIGIN, &properties)?;
        edits.push(Edit::PutNode(feed, body));
        edits.push(plan.reads(feed, &[sum])?);
        edits.push(Edit::SetRow(norm, vec![]));
        edits.push(Edit::RemoveNode(norm));
    }
    Ok(edits)
}
/// What a declaration needs that is held elsewhere.
pub fn needs(record: &knotrail::ordered2::Record<'_>) -> Option<Name> {
    match record.get(HELD) {
        Some(Value::Resource(name, length)) => Some((name, length)),
        _ => None,
    }
}
