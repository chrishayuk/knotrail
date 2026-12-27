//! What editors teach: the edits that their results propose.
//!
//! The test keeps them in its own terms, so that its plain evaluator can
//! apply them to its own graph without asking the engine.
use crate::model::{Kind, Model, Node, Use};
use knotrail::{
    ordered2::Edit,
    snapshot::{Error, Id},
};
use std::{collections::BTreeMap, fmt};

const ABSENT_OWNER: &str = "uses are left whose owner is not there";
const ABSENT_REMOVED: &str = "an occurrence is removed that is not there";
const ABSENT_TARGET: &str = "a use is left whose target is not there";
const MOVED: &str = "a use is with another owner than before, or with two";

/// One change that a result of an editor proposes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lesson {
    /// Declare an occurrence, or declare it again. Its row stays.
    Put(Id, Kind, u64),
    /// Replace a whole row.
    Row(Id, Vec<Use>),
    Remove(Id),
}
impl Lesson {
    pub fn edit(&self) -> Result<Edit, Error> {
        let node = |kind: Kind, needed: u64, uses: &[Use]| Node {
            kind,
            needed,
            uses: uses.to_vec(),
        };
        Ok(match self {
            Self::Put(id, kind, needed) => Edit::PutNode(*id, node(*kind, *needed, &[]).body()?),
            Self::Row(id, uses) => Edit::SetRow(*id, node(Kind::Sum, 0, uses).row()?),
            Self::Remove(id) => Edit::RemoveNode(*id),
        })
    }
}
impl fmt::Display for Lesson {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Put(id, kind, needed) => write!(f, "put {id} as {kind:?} needing {needed}"),
            Self::Row(id, uses) => {
                write!(f, "row of {id}:")?;
                uses.iter().try_for_each(|edge| write!(f, " [{edge}]"))
            }
            Self::Remove(id) => write!(f, "remove {id}"),
        }
    }
}
/// For every editor, what each value of its result teaches.
pub type Lessons = BTreeMap<Id, Vec<Vec<Lesson>>>;

/// What an editor proposes for a value.
pub fn proposed(lessons: &Lessons, editor: Id, value: u64) -> &[Lesson] {
    let by_value = lessons.get(&editor).map_or(&[][..], |all| all);
    match by_value.len() as u64 {
        0 => &[],
        count => &by_value[(value % count) as usize],
    }
}
/// The graph after one batch, as the test itself applies it. A batch is
/// judged by what it leaves: removing an occurrence leaves its row, which
/// is refused unless the row is empty or the occurrence is declared again.
pub fn taught(model: &Model, batch: &[Lesson]) -> Result<Model, &'static str> {
    let mut next = model.clone();
    let mut left: BTreeMap<Id, Vec<Use>> = BTreeMap::new();
    for lesson in batch {
        match lesson {
            Lesson::Put(id, kind, needed) => {
                let uses = next.nodes.remove(id).map(|old| old.uses);
                let uses = uses.or(left.remove(id)).unwrap_or_default();
                let (kind, needed) = (*kind, *needed);
                next.nodes.insert(*id, Node { kind, needed, uses });
            }
            Lesson::Row(id, uses) => match next.nodes.get_mut(id) {
                Some(owner) => owner.uses = uses.clone(),
                None => drop(left.insert(*id, uses.clone())),
            },
            Lesson::Remove(id) => {
                let removed = next.nodes.remove(id).ok_or(ABSENT_REMOVED)?;
                left.insert(*id, removed.uses);
            }
        }
    }
    if left.values().any(|row| !row.is_empty()) {
        return Err(ABSENT_OWNER);
    }
    let owners = |model: &Model| {
        let uses = model.nodes.iter();
        let uses = uses.flat_map(|(owner, node)| node.uses.iter().map(|edge| (edge.id, *owner)));
        uses.collect::<Vec<(Id, Id)>>()
    };
    let before: BTreeMap<Id, Id> = owners(model).into_iter().collect();
    let mut after = BTreeMap::new();
    for (edge, owner) in owners(&next) {
        let was = before.get(&edge).is_some_and(|old| *old != owner);
        if was || after.insert(edge, owner).is_some() {
            return Err(MOVED);
        }
    }
    let mut targets = next.nodes.values().flat_map(|node| &node.uses);
    match targets.all(|edge| next.nodes.contains_key(&edge.target)) {
        true => Ok(next),
        false => Err(ABSENT_TARGET),
    }
}
/// The edits that each value of each editor proposes, as the engine is given
/// them.
pub fn edits(lessons: &Lessons) -> Result<BTreeMap<Id, Vec<Vec<Edit>>>, Error> {
    let batch = |batch: &Vec<Lesson>| batch.iter().map(Lesson::edit).collect();
    let editor = |(id, by_value): (&Id, &Vec<Vec<Lesson>>)| {
        let by_value: Result<Vec<Vec<Edit>>, Error> = by_value.iter().map(batch).collect();
        Ok((*id, by_value?))
    };
    lessons.iter().map(editor).collect()
}
