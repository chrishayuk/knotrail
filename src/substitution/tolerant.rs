//! A panel whose consumer says when two values agree.
use super::{Behaviour, Contract, Panel, Point, Rules, Span, Terms, Verdict, Version};
use crate::{
    compute::{Operations, Refusal},
    ordered2::wire::Writer,
    pin, Pin,
};
use std::collections::{BTreeMap, BTreeSet};

/// Leads what a version is the digest of.
const VERSION: &[u8] = b"knotrail.substitution.tolerant.1";

/// What a consumer says about two different values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Agreement {
    /// Whether they agree within the consumer's terms.
    pub is_within: bool,
    /// How far they are apart, in the consumer's own measure, if it has one. Not
    /// a number means that they do not agree, whatever is said above.
    pub difference: Option<f64>,
}
/// A [`Panel`] that accepts values which differ, if the consumer says that they
/// agree. Its best verdict is [`Verdict::Within`], even if nothing differed.
///
/// Knotrail does no arithmetic on values. It asks about every two values whose
/// [identities](Operations::identity) differ, at every point that the panel
/// compares, and keeps the largest difference that it was told. Everything else
/// is as strict as in the panel: a value on one side only, or another port, is a
/// difference that no terms allow.
///
/// **Tolerances add up.** Two replacements can each be within the terms while both
/// together are not, and no receipt says so. To know, compare with a commit that
/// has neither.
pub struct Tolerant<O: Operations, F, A> {
    /// What to run and compare, and how much evidence is needed.
    pub panel: Panel<O, F>,
    /// Names what `agree` allows. Change the version whenever that changes.
    pub terms: Terms,
    /// Compares the original's value with the candidate's, wherever they were
    /// seen. Equal values must give an equal answer.
    pub agree: A,
}
/// What a [`Tolerant`] panel saw: a behaviour, with the values themselves. It
/// holds a copy of every one, for every tick.
#[derive(Clone, Debug)]
pub struct Values<V> {
    /// What the panel would have seen.
    pub behaviour: Behaviour,
    held: BTreeMap<(u64, Point), V>,
}
/// How two versions compare under some terms.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Comparison {
    /// The first tick and point that the terms do not allow.
    pub beyond: Option<(u64, Point)>,
    /// The largest difference that was reported, allowed or not.
    pub furthest: Option<f64>,
}
impl<O: Operations, F, A: Fn(&O::Value, &O::Value) -> Agreement> Tolerant<O, F, A> {
    /// Compare everything seen, also after something was not allowed.
    pub fn compare(&self, original: &Values<O::Value>, candidate: &Values<O::Value>) -> Comparison {
        let mut found = Comparison::default();
        let nothing = BTreeMap::new();
        let sides = [original, candidate].map(|side| &side.behaviour.0);
        for at in 0..sides[0].len().max(sides[1].len()) {
            let [a, b] = sides.map(|side| side.get(at).unwrap_or(&nothing));
            let points: BTreeSet<&Point> = a.keys().chain(b.keys()).collect();
            for point in points {
                let [old, new] = [a, b].map(|tick| tick.get(point));
                if old == new {
                    continue;
                }
                let place = (at as u64, *point);
                let is_same_port = old.map(|seen| seen.port) == new.map(|seen| seen.port);
                let values = (original.held.get(&place), candidate.held.get(&place));
                let is_within = match values {
                    (Some(old), Some(new)) if is_same_port => {
                        let said = (self.agree)(old, new);
                        let difference = said.difference.filter(|by| !by.is_nan());
                        found.furthest = found
                            .furthest
                            .into_iter()
                            .chain(difference)
                            .max_by(f64::total_cmp);
                        said.is_within && difference.is_some() == said.difference.is_some()
                    }
                    _ => false,
                };
                if !is_within {
                    found.beyond.get_or_insert(place);
                }
            }
        }
        found
    }
}
impl<O, F, A> Contract for Tolerant<O, F, A>
where
    O: Operations<Value: Clone>,
    F: Fn() -> O,
    A: Fn(&O::Value, &O::Value) -> Agreement,
{
    type Evidence = Values<O::Value>;
    type Error = Refusal<O::Error>;
    fn version(&self) -> Pin {
        let mut w = Writer::new();
        w.raw(VERSION);
        w.raw(&self.panel.version());
        self.name(&mut w);
        pin(&w.finish())
    }
    fn span(&self) -> Span {
        self.panel.span()
    }
    fn rules(&self) -> Option<Rules> {
        self.panel.rules()
    }
    fn observe(&self, version: &mut Version<'_>) -> Result<Values<O::Value>, Refusal<O::Error>> {
        let mut held = BTreeMap::new();
        let behaviour = self.panel.look(version, |tick, point, value| {
            held.insert((tick, point), value.clone());
        })?;
        Ok(Values { behaviour, held })
    }
    fn judge(&self, original: &Values<O::Value>, candidate: &Values<O::Value>) -> Verdict {
        let found = self.compare(original, candidate);
        if found.beyond.is_some() {
            return Verdict::Rejected;
        }
        match self.panel.gap(&original.behaviour) {
            Some(gap) => Verdict::Insufficient(gap.to_string()),
            None => Verdict::Within {
                terms: self.terms.clone(),
                furthest: found.furthest,
            },
        }
    }
    /// The terms, so that every receipt names them whatever its verdict, and
    /// then what the panel keeps.
    fn encode(&self, evidence: &Values<O::Value>) -> Vec<u8> {
        let mut w = Writer::new();
        self.name(&mut w);
        w.raw(&self.panel.encode(&evidence.behaviour));
        w.finish()
    }
}
impl<O: Operations, F, A> Tolerant<O, F, A> {
    fn name(&self, w: &mut Writer) {
        w.blob(self.terms.name.as_bytes());
        w.u64(self.terms.version);
    }
}
