//! What a session holds, and where two contenders begin to differ.
use crate::{
    model::Model,
    ops::Ops,
    plain::{Evidence, Place, Stand},
};
use knotrail::{
    compute::{Session, Status, Wait},
    ordered2::Graph,
    Id, Pin,
};
use std::{
    collections::BTreeMap,
    fmt::{self, Debug, Write},
};

/// The name of the plain evaluator among the contenders.
pub const PLAIN: &str = "plain";
const SHORT: usize = 4;

/// What a session holds at one place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub stand: Option<Stand>,
    pub cause: Option<Pin>,
    pub provenance: Option<Pin>,
}
/// Everything that a session can be asked without changing it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub ticks: u64,
    pub revision: Pin,
    /// The commit each tick ran on.
    pub ran_on: Vec<Option<Pin>>,
    pub held: BTreeMap<Place, Held>,
    /// Per occurrence: tick, value and whether it counts.
    pub observed: BTreeMap<Id, Vec<(u64, u64, bool)>>,
    /// Per tick, what the session lists as pending.
    pub pending: Vec<BTreeMap<Id, Vec<Wait>>>,
}
pub fn capture(session: &Session<Ops>, model: &Model) -> View {
    let ticks = session.ticks();
    let stand = |status| match status {
        Status::Value(value) => Some(Stand::Value(*value)),
        Status::Pending(waits) => Some(Stand::Pending(waits.to_vec())),
        Status::Lost => None,
    };
    let mut held = BTreeMap::new();
    let mut pending = vec![];
    for tick in 0..ticks {
        for node in model.nodes.keys() {
            let here = Held {
                stand: session.status(tick, *node).and_then(stand),
                cause: session.cause(tick, *node),
                provenance: session.provenance(tick, *node),
            };
            held.insert((tick, *node), here);
        }
        let listed = session
            .pending(tick)
            .map(|(id, waits)| (id, waits.to_vec()));
        pending.push(listed.collect());
    }
    let record = |node: &Id| {
        let seen = session
            .observed(*node)
            .map(|o| o.map(|o| (o.tick, *o.value(), o.counts)).unwrap());
        (*node, seen.collect::<Vec<_>>())
    };
    View {
        ticks,
        revision: session.revision(),
        ran_on: (0..ticks).map(|tick| session.revision_at(tick)).collect(),
        held,
        observed: model.nodes.keys().map(record).collect(),
        pending,
    }
}
/// The first few bytes of a digest, to tell two apart by eye.
pub fn short(pin: &Pin) -> String {
    pin[..SHORT]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
fn brief(pin: &Option<Pin>) -> String {
    pin.as_ref().map_or("none".into(), short)
}
/// A difference between two contenders. Those that belong to no tick or no
/// occurrence come first.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Differ {
    pub tick: Option<u64>,
    pub node: Option<Id>,
    pub what: String,
}
impl fmt::Display for Differ {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let part = |part: Option<u64>| part.map_or("none".into(), |part| part.to_string());
        let (tick, node) = (part(self.tick), part(self.node));
        write!(f, "tick {tick}, occurrence {node}: {}", self.what)
    }
}
fn differ<T: Debug + ?Sized>(
    place: (Option<u64>, Option<Id>),
    aspect: &str,
    (one, held): (&str, &T),
    (other, has): (&str, &T),
) -> Option<Differ> {
    let what = format!("{aspect}: {one} has {held:?}, {other} has {has:?}");
    Some(Differ {
        tick: place.0,
        node: place.1,
        what,
    })
}
/// How the provenance of a contender relates to that of the cold session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provenance {
    /// Equal everywhere.
    Kept,
    /// Equal wherever the contender keeps it.
    Skipped,
    /// The contender lets every use depend on history, so its causes are the
    /// provenance of the others.
    IsCause,
}
/// The first place at which a contender differs from the cold session.
pub fn against_cold(cold: &View, name: &str, other: &View, rule: Provenance) -> Option<Differ> {
    const COLD: &str = "cold";
    let nowhere = (None, None);
    if cold.ticks != other.ticks {
        return differ(nowhere, "ticks", (COLD, &cold.ticks), (name, &other.ticks));
    }
    if cold.revision != other.revision {
        let (ours, theirs) = (short(&cold.revision), short(&other.revision));
        return differ(nowhere, "revision followed", (COLD, &ours), (name, &theirs));
    }
    for (place, held) in &cold.held {
        let at = (Some(place.0), Some(place.1));
        let ran_on = |view: &View| view.ran_on[place.0 as usize].as_ref().map(short);
        if ran_on(cold) != ran_on(other) {
            let (ours, theirs) = (ran_on(cold), ran_on(other));
            return differ(
                (at.0, None),
                "commit of the tick",
                (COLD, &ours),
                (name, &theirs),
            );
        }
        let Some(has) = other.held.get(place) else {
            return differ(at, "what is held", (COLD, &Some(held)), (name, &None));
        };
        if held.stand != has.stand {
            return differ(
                at,
                "value or status",
                (COLD, &held.stand),
                (name, &has.stand),
            );
        }
        let causes = (brief(&held.cause), brief(&has.cause));
        let (ours, theirs) = (brief(&held.provenance), brief(&has.provenance));
        match rule {
            Provenance::IsCause if held.provenance != has.cause => {
                let all = "the cause where every use depends on history";
                return differ(at, "provenance", (COLD, &ours), (all, &causes.1));
            }
            Provenance::IsCause => continue,
            _ if held.cause != has.cause => {
                return differ(at, "cause", (COLD, &causes.0), (name, &causes.1));
            }
            Provenance::Skipped if has.provenance.is_none() => continue,
            _ if held.provenance != has.provenance => {
                return differ(at, "provenance", (COLD, &ours), (name, &theirs));
            }
            _ => {}
        }
    }
    for (tick, listed) in cold.pending.iter().enumerate() {
        let theirs = &other.pending[tick];
        if listed != theirs {
            let at = (Some(tick as u64), None);
            return differ(at, "list of pending", (COLD, listed), (name, theirs));
        }
    }
    for (node, seen) in &cold.observed {
        let theirs = &other.observed[node];
        if seen != theirs {
            return differ(
                (None, Some(*node)),
                "observations",
                (COLD, seen),
                (name, theirs),
            );
        }
    }
    None
}
/// Provenance that a session worked out on request, against what the cold
/// session keeps.
pub fn found_against(
    cold: &View,
    name: &str,
    found: &BTreeMap<Place, Option<Pin>>,
) -> Option<Differ> {
    let differs = |(place, pin): (&Place, &Option<Pin>)| {
        let kept = cold.held.get(place)?.provenance;
        let at = (Some(place.0), Some(place.1));
        let theirs = format!("{name} worked out");
        match kept == *pin {
            true => None,
            false => differ(
                at,
                "provenance",
                ("cold", &brief(&kept)),
                (&theirs, &brief(pin)),
            ),
        }
    };
    found.iter().find_map(differs)
}
/// The first place at which the plain evaluator and a session differ.
pub fn against_plain(
    plain: &BTreeMap<Place, Stand>,
    evidence: &Evidence,
    name: &str,
    view: &View,
) -> Option<Differ> {
    let nowhere = (None, None);
    if evidence.ticks() != view.ticks {
        return differ(
            nowhere,
            "ticks",
            (PLAIN, &evidence.ticks()),
            (name, &view.ticks),
        );
    }
    for (place, held) in &view.held {
        let ours = plain.get(place).cloned();
        if ours != held.stand {
            let at = (Some(place.0), Some(place.1));
            return differ(at, "value or status", (PLAIN, &ours), (name, &held.stand));
        }
    }
    for (tick, listed) in view.pending.iter().enumerate() {
        let tick = tick as u64;
        let waits = |((at, node), stand): (&Place, &Stand)| match stand {
            Stand::Pending(waits) if *at == tick => Some((*node, waits.clone())),
            _ => None,
        };
        let ours: BTreeMap<Id, Vec<Wait>> = plain.iter().filter_map(waits).collect();
        if ours != *listed {
            return differ(
                (Some(tick), None),
                "list of pending",
                (PLAIN, &ours),
                (name, listed),
            );
        }
    }
    for (node, seen) in &view.observed {
        let record = |(tick, values): (usize, &BTreeMap<Id, u64>)| {
            let place = (tick as u64, *node);
            Some((
                place.0,
                *values.get(node)?,
                !evidence.withdrawn.contains(&place),
            ))
        };
        let ours: Vec<_> = evidence
            .observed
            .iter()
            .enumerate()
            .filter_map(record)
            .collect();
        if ours != *seen {
            return differ(
                (None, Some(*node)),
                "observations",
                (PLAIN, &ours),
                (name, seen),
            );
        }
    }
    None
}
/// What the documentation promises of any one session: equal causes give
/// equal results, and equal provenance gives equal causes.
pub fn unsound(name: &str, view: &View) -> Option<Differ> {
    let mut results: BTreeMap<Pin, (Place, &Option<Stand>)> = BTreeMap::new();
    let mut causes: BTreeMap<Pin, (Place, Option<Pin>)> = BTreeMap::new();
    for (place, held) in &view.held {
        let at = (Some(place.0), Some(place.1));
        if let Some(cause) = held.cause {
            let (first, stand) = *results.entry(cause).or_insert((*place, &held.stand));
            if *stand != held.stand {
                let aspect = format!("one cause for two results in {name}");
                let earlier = format!("{first:?}");
                return differ(at, &aspect, (&earlier, stand), ("this place", &held.stand));
            }
        }
        if let Some(provenance) = held.provenance {
            let (first, cause) = *causes.entry(provenance).or_insert((*place, held.cause));
            if cause != held.cause {
                let aspect = format!("one provenance for two causes in {name}");
                let (earlier, ours) = (format!("{first:?}"), brief(&cause));
                return differ(
                    at,
                    &aspect,
                    (&earlier, &ours),
                    ("this place", &brief(&held.cause)),
                );
            }
        }
    }
    None
}
/// The first difference between a session before and after something that
/// should have left no trace.
pub fn trace_of(before: &View, after: &View) -> Option<Differ> {
    const BEFORE: &str = "the session before";
    const AFTER: &str = "the session after";
    let found = against_cold(before, AFTER, after, Provenance::Kept);
    let reworded = found.map(|d| Differ {
        what: d.what.replace("cold has", &format!("{BEFORE} has")),
        ..d
    });
    reworded.or_else(|| match before == after {
        true => None,
        false => differ(
            (None, None),
            "what is held",
            (BEFORE, before),
            (AFTER, after),
        ),
    })
}
/// The inputs and dependencies of one occurrence at one tick, as a session
/// sees them.
pub fn seen_by(name: &str, session: &Session<Ops>, graph: &Graph<'_>, place: Place) -> String {
    let holds = |(tick, node): Place| {
        let stand = session.status(tick, node);
        let cause = brief(&session.cause(tick, node));
        let provenance = brief(&session.provenance(tick, node));
        format!("{stand:?}, cause {cause}, provenance {provenance}")
    };
    let mut out = format!("  {name}: holds {}", holds(place));
    match session.basis(graph, place.0, place.1) {
        Ok(Some(basis)) => {
            let (replaced, observed) = (basis.is_replaced, basis.is_observed);
            let _ = write!(out, "; replaced {replaced}, observed {observed}");
            for used in &basis.uses {
                let (edge, node, given) = (used.edge, used.node, &used.given);
                let looked = if used.is_unread {
                    "not looked at"
                } else {
                    "looked at"
                };
                let there = used
                    .tick
                    .map_or("nothing".into(), |tick| holds((tick, node)));
                let tick = used
                    .tick
                    .map_or("before the start".into(), |tick| format!("tick {tick}"));
                let _ = write!(
                    out,
                    "\n      edge {edge} -> occurrence {node} at {tick}: gave {given:?}, {looked}; there {there}"
                );
            }
        }
        Ok(None) => out.push_str("; it has no basis for this place"),
        Err(refusal) => {
            let _ = write!(out, "; its basis is refused: {refusal:?}");
        }
    }
    out
}
/// The same as the plain evaluator sees it.
pub fn seen_plainly(
    model: &Model,
    evidence: &Evidence,
    plain: &BTreeMap<Place, Stand>,
    place: Place,
) -> String {
    let mut out = format!("  {PLAIN}: holds {:?}", plain.get(&place));
    let (observed, replaced) = (evidence.counted(place), evidence.replaced.get(&place));
    let Some(node) = model.nodes.get(&place.1) else {
        return out;
    };
    let (kind, needed) = (node.kind, node.needed);
    let _ = write!(
        out,
        "; {kind:?} needing {needed}, replaced {replaced:?}, observed {observed:?}"
    );
    for edge in &node.uses {
        let there = match place.0.checked_sub(edge.delay) {
            Some(tick) => format!("at tick {tick} {:?}", plain.get(&(tick, edge.target))),
            None => "before the start".into(),
        };
        let _ = write!(out, "\n      {edge}: reads {there}");
    }
    out
}
