//! What an evolution holds, read without changing it, and where two of them
//! begin to differ.
use crate::{
    learn::Learned,
    learner::Learner,
    model::{Kind, Model, Node, Use, ALONE, DELAY, MAYBE, NEEDED},
    plain::{Evidence, Place, Stand},
};
use knotrail::{
    compute::{Evolution, Status, Wait},
    ordered2::{Graph, Store, Value},
    Id, Pin,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Debug,
};

const SHORT: usize = 4;
const UNKNOWN: &str = "a learned graph has an occurrence with an unknown label";
pub const PLAIN: &str = "plain";

/// What is held at one place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub stand: Option<Stand>,
    pub cause: Option<Pin>,
    pub provenance: Option<Pin>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sight {
    pub ticks: u64,
    /// The commit each tick ran on, and last the one for the next tick.
    pub ran_on: Vec<Option<Pin>>,
    /// Every node and row of those commits, read back from the store.
    pub graphs: Vec<Option<Model>>,
    pub held: BTreeMap<Place, Held>,
    pub observed: BTreeMap<Id, Vec<(u64, u64, bool)>>,
    pub pending: Vec<BTreeMap<Id, Vec<Wait>>>,
}
pub fn short(pin: &Option<Pin>) -> String {
    let hex = |pin: &Pin| pin[..SHORT].iter().map(|b| format!("{b:02x}")).collect();
    pin.as_ref().map_or("none".into(), hex)
}
/// Every node and row of a commit, in the test's own terms.
pub fn read(graph: &Graph<'_>) -> Result<Model, String> {
    let mut model = Model::default();
    for node in graph.nodes().map_err(|e| format!("{e:?}"))? {
        let row = graph.row(node.id).map_err(|e| format!("{e:?}"))?;
        let uses = row.uses().iter().map(|edge| Use {
            id: edge.id,
            target: edge.target,
            weight: edge.weight as u64,
            delay: match edge.record.get(DELAY) {
                Some(Value::Uint(delay)) => delay,
                _ => 0,
            },
            alone: matches!(edge.record.get(ALONE), Some(Value::Bool(true))),
            maybe: edge.record.label == MAYBE,
        });
        let declared = Node {
            kind: Kind::of(node.record.label).ok_or(UNKNOWN)?,
            needed: match node.record.get(NEEDED) {
                Some(Value::Uint(needed)) => needed,
                _ => 0,
            },
            uses: uses.collect(),
        };
        model.nodes.insert(node.id, declared);
    }
    Ok(model)
}
pub fn capture(
    evolution: &Evolution<Learner>,
    store: &Store<'_>,
    ids: &BTreeSet<Id>,
) -> Result<Sight, String> {
    let session = evolution.session();
    let ticks = session.ticks();
    let stand = |status| match status {
        Status::Value(value) => Some(Stand::Value(*value)),
        Status::Pending(waits) => Some(Stand::Pending(waits.to_vec())),
        Status::Lost => None,
    };
    let mut held = BTreeMap::new();
    let mut pending = vec![];
    for tick in 0..ticks {
        for node in ids {
            let here = Held {
                stand: session.status(tick, *node).and_then(stand),
                cause: session.cause(tick, *node),
                provenance: session.provenance(tick, *node),
            };
            held.insert((tick, *node), here);
        }
        let listed = session.pending(tick);
        pending.push(listed.map(|(id, waits)| (id, waits.to_vec())).collect());
    }
    let record = |node: &Id| {
        let seen = session.observed(*node);
        let seen = seen.map(|o| o.map(|o| (o.tick, *o.value(), o.counts)).unwrap());
        (*node, seen.collect::<Vec<_>>())
    };
    let ran_on = (0..ticks).map(|tick| session.revision_at(tick));
    let ran_on: Vec<Option<Pin>> = ran_on.chain([Some(session.revision())]).collect();
    let mut known: BTreeMap<Pin, Model> = BTreeMap::new();
    let mut graphs = vec![];
    for pin in ran_on.iter().flatten() {
        if !known.contains_key(pin) {
            let graph = Graph::open(store, *pin).map_err(|e| format!("{e:?}"))?;
            known.insert(*pin, read(&graph)?);
        }
        graphs.push(known.get(pin).cloned());
    }
    Ok(Sight {
        ticks,
        ran_on,
        graphs,
        held,
        observed: ids.iter().map(record).collect(),
        pending,
    })
}
/// A difference between two contenders. Those of no tick come first.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Differ {
    pub tick: Option<u64>,
    pub node: Option<Id>,
    pub what: String,
}
fn differ<T: Debug + PartialEq + ?Sized>(
    place: (Option<u64>, Option<Id>),
    what: &str,
    (one, held): (&str, &T),
    (other, found): (&str, &T),
) -> Option<Differ> {
    (held != found).then(|| Differ {
        tick: place.0,
        node: place.1,
        what: format!("{what}: {one} has {held:?}, {other} has {found:?}"),
    })
}
/// How much of a contender must equal the cold run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extent {
    Everything,
    /// A contender on demand: whatever it shows must be right, and what it
    /// lists as pending must be pending.
    Shown,
}
/// Where a contender differs from the cold run.
pub fn against_cold(cold: &Sight, name: &str, other: &Sight, extent: Extent) -> Vec<Differ> {
    const COLD: &str = "cold";
    let mut all = vec![];
    let whole = (None, None);
    all.extend(differ(
        whole,
        "ticks",
        (COLD, &cold.ticks),
        (name, &other.ticks),
    ));
    for (tick, pin) in cold.ran_on.iter().enumerate() {
        let (place, found) = ((Some(tick as u64), None), other.ran_on.get(tick));
        let (ran, got) = (short(pin), found.map_or("no tick".into(), short));
        all.extend(differ(
            place,
            "the commit of the tick",
            (COLD, &ran),
            (name, &got),
        ));
        let (graph, found) = (cold.graphs.get(tick), other.graphs.get(tick));
        all.extend(differ(
            place,
            "the graph read back",
            (COLD, &graph),
            (name, &found),
        ));
    }
    for (place, held) in &cold.held {
        let at = (Some(place.0), Some(place.1));
        let Some(found) = other.held.get(place) else {
            continue;
        };
        if extent == Extent::Shown && found.stand.is_none() {
            let nothing = (&found.cause, &found.provenance) == (&None, &None);
            all.extend(differ(
                at,
                "held without a result",
                (COLD, &true),
                (name, &nothing),
            ));
            continue;
        }
        all.extend(differ(
            at,
            "status",
            (COLD, &held.stand),
            (name, &found.stand),
        ));
        let (cause, got) = (short(&held.cause), short(&found.cause));
        all.extend(differ(at, "cause", (COLD, &cause), (name, &got)));
        let (provenance, got) = (short(&held.provenance), short(&found.provenance));
        all.extend(differ(at, "provenance", (COLD, &provenance), (name, &got)));
    }
    all.extend(differ(
        whole,
        "observations",
        (COLD, &cold.observed),
        (name, &other.observed),
    ));
    for (tick, listed) in cold.pending.iter().enumerate() {
        let place = (Some(tick as u64), None);
        let found = other.pending.get(tick).cloned().unwrap_or_default();
        match extent {
            Extent::Everything => {
                all.extend(differ(place, "pending", (COLD, listed), (name, &found)));
            }
            Extent::Shown => {
                let wrong = found
                    .iter()
                    .find(|(id, waits)| listed.get(id) != Some(waits));
                all.extend(differ(
                    place,
                    "listed as pending wrongly",
                    (COLD, &None),
                    (name, &wrong),
                ));
            }
        }
    }
    all
}
/// Where the cold run differs from the plain evaluator that learns.
pub fn against_plain(
    learned: &Learned,
    evidence: &Evidence,
    cold: &Sight,
    ids: &BTreeSet<Id>,
) -> Vec<Differ> {
    const COLD: &str = "cold";
    let mut all = vec![];
    let whole = (None, None);
    all.extend(differ(
        whole,
        "ticks",
        (PLAIN, &evidence.ticks()),
        (COLD, &cold.ticks),
    ));
    for (tick, model) in learned.models.iter().enumerate() {
        let place = (Some(tick as u64), None);
        let found = cold.graphs.get(tick).cloned().flatten();
        all.extend(differ(
            place,
            "the learned graph",
            (PLAIN, &Some(model)),
            (COLD, &found.as_ref()),
        ));
        if tick as u64 == evidence.ticks() {
            continue;
        }
        for node in ids {
            let here = (tick as u64, *node);
            let stand = learned
                .stands
                .get(&here)
                .filter(|_| model.nodes.contains_key(node));
            let found = cold.held.get(&here).and_then(|held| held.stand.as_ref());
            let at = (Some(here.0), Some(here.1));
            all.extend(differ(at, "status", (PLAIN, &stand), (COLD, &found)));
        }
        let waits = |(place, stand): (&Place, &Stand)| match stand {
            Stand::Pending(waits) if place.0 == tick as u64 => Some((place.1, waits.clone())),
            _ => None,
        };
        let present = |(place, _): &(&Place, &Stand)| model.nodes.contains_key(&place.1);
        let pending: BTreeMap<Id, Vec<Wait>> = learned
            .stands
            .iter()
            .filter(present)
            .filter_map(waits)
            .collect();
        let found = cold.pending.get(tick).cloned().unwrap_or_default();
        all.extend(differ(place, "pending", (PLAIN, &pending), (COLD, &found)));
    }
    for node in ids {
        let seen = |tick: u64| {
            let value = evidence.recorded((tick, *node))?;
            Some((tick, value, !evidence.withdrawn.contains(&(tick, *node))))
        };
        let seen: Vec<_> = (0..evidence.ticks()).filter_map(seen).collect();
        let found = cold.observed.get(node).cloned().unwrap_or_default();
        all.extend(differ(
            (None, Some(*node)),
            "observations",
            (PLAIN, &seen),
            (COLD, &found),
        ));
    }
    all
}
