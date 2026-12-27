//! The graph as the test itself knows it, and the edits that publish it.
//!
//! The plain evaluator reads only this. It never reads a graph back from the
//! engine.
use knotrail::{
    ordered2::{Body, EdgeDecl, Edit, Value},
    snapshot::{Error, Id},
};
use std::{collections::BTreeMap, fmt};

/// Values are kept this small so that different computations often agree.
pub const MODULUS: u64 = 5;
/// A use whose target must have a value.
pub const READS: &str = "READS";
/// A use whose reader goes on while the target is pending.
pub const MAYBE: &str = "MAYBE";
/// How many inputs a quorum needs.
pub const NEEDED: &str = "needed";
/// How many ticks back a use reads.
pub const DELAY: &str = "delay";
/// Whether a use depends on the value alone.
pub const ALONE: &str = "alone";
const ORIGIN: u64 = 1;

const SUM: &str = "Sum";
const MAX: &str = "Max";
const FIRST: &str = "First";
const NEEDS: &str = "Needs";
const QUORUM: &str = "Quorum";
const AUDIT: &str = "Audit";

/// What an occurrence computes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// Weighted sum of all inputs.
    Sum,
    /// The largest input. The order of its uses does not matter.
    Max,
    /// The first input that counts, looking no further.
    First,
    /// A sum that waits for an observation at every tick.
    Needs,
    /// Waits until enough inputs have arrived.
    Quorum,
    /// Tells how its inputs came about, not only what they are.
    Audit,
}
impl Kind {
    pub const ALL: [Self; 6] = [
        Self::Sum,
        Self::Max,
        Self::First,
        Self::Needs,
        Self::Quorum,
        Self::Audit,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Sum => SUM,
            Self::Max => MAX,
            Self::First => FIRST,
            Self::Needs => NEEDS,
            Self::Quorum => QUORUM,
            Self::Audit => AUDIT,
        }
    }
    pub fn of(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.label() == label)
    }
}
/// One ordered use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Use {
    pub id: Id,
    pub target: Id,
    pub weight: u64,
    pub delay: u64,
    pub alone: bool,
    pub maybe: bool,
}
impl Use {
    fn declaration(&self) -> Result<EdgeDecl, Error> {
        let label = if self.maybe { MAYBE } else { READS };
        // Names in ascending order, as a declaration keeps them.
        let properties = [
            (ALONE, Value::Bool(self.alone)),
            (DELAY, Value::Uint(self.delay)),
        ];
        Ok(EdgeDecl {
            id: self.id,
            target: self.target,
            port: 0,
            weight: self.weight as f64,
            body: Body::new(label, ORIGIN, &properties)?,
        })
    }
}
impl fmt::Display for Use {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let depends = if self.alone { "value" } else { "history" };
        let waits = if self.maybe { "maybe" } else { "must" };
        let Self {
            id,
            target,
            weight,
            delay,
            ..
        } = self;
        write!(
            f,
            "edge {id} -> occurrence {target} (delay {delay}, weight {weight}, {depends}, {waits})"
        )
    }
}
/// One occurrence with its row.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Node {
    pub kind: Kind,
    pub needed: u64,
    pub uses: Vec<Use>,
}
impl Node {
    pub fn body(&self) -> Result<Body, Error> {
        Body::new(
            self.kind.label(),
            ORIGIN,
            &[(NEEDED, Value::Uint(self.needed))],
        )
    }
    pub fn row(&self) -> Result<Vec<EdgeDecl>, Error> {
        self.uses.iter().map(Use::declaration).collect()
    }
}
/// A whole graph. Occurrences are only ever added.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Model {
    pub nodes: BTreeMap<Id, Node>,
}
impl Model {
    /// The edits that lead here from an earlier graph, or from nothing. With
    /// `fine`, a row that differs in one use is changed by an edit of that use
    /// alone.
    pub fn edits(&self, from: Option<&Self>, fine: bool) -> Result<Vec<Edit>, Error> {
        let before = |id: &Id| from.and_then(|model| model.nodes.get(id));
        let mut edits = vec![];
        for (id, node) in &self.nodes {
            let declared = before(id).map(|old| (old.kind, old.needed));
            if declared != Some((node.kind, node.needed)) {
                edits.push(Edit::PutNode(*id, node.body()?));
            }
        }
        for (id, node) in &self.nodes {
            let old = before(id).map_or(&[][..], |old| &old.uses);
            if old == node.uses {
                continue;
            }
            match one_use(*id, old, &node.uses).filter(|_| fine) {
                Some(edit) => edits.push(edit?),
                None => edits.push(Edit::SetRow(*id, node.row()?)),
            }
        }
        Ok(edits)
    }
}
/// The edit of a single use that turns one row into another, if there is one.
fn one_use(owner: Id, old: &[Use], new: &[Use]) -> Option<Result<Edit, Error>> {
    let same_but = |long: &[Use], short: &[Use], at: usize| {
        long[..at] == short[..at] && long[at + 1..] == short[at..]
    };
    if new.len() == old.len() + 1 {
        let at = (0..new.len()).find(|at| same_but(new, old, *at))?;
        let insert = |edge| Edit::InsertEdge(owner, at, edge);
        return Some(new[at].declaration().map(insert));
    }
    if old.len() == new.len() + 1 {
        let at = (0..old.len()).find(|at| same_but(old, new, *at))?;
        return Some(Ok(Edit::RemoveEdge(old[at].id)));
    }
    let mut changed = (0..new.len().min(old.len())).filter(|at| old[*at] != new[*at]);
    let at = changed.next()?;
    let is_only = old.len() == new.len() && changed.next().is_none();
    (is_only && old[at].id == new[at].id).then(|| new[at].declaration().map(Edit::ReplaceEdge))
}
impl fmt::Display for Model {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (id, node) in &self.nodes {
            write!(f, "\n      {id}: {:?} needing {}", node.kind, node.needed)?;
            for edge in &node.uses {
                write!(f, "\n        {edge}")?;
            }
        }
        Ok(())
    }
}
