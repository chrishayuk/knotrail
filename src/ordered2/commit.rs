//! Publications: parents, recorded changes and a graph state.
use super::{
    apply::apply,
    assemble::Assembler,
    edit::{self, Edit},
    header::{has_repeats, Header, MAX_PARENTS},
    schema::{Map, Roots},
    segment::Segment,
    store::{Objects, Origin, Shared, Sink, Stage, Store},
    view::Graph,
};
use crate::snapshot::{Error, Pin};

/// A new publication. Persist the segment, then retain the commit pin.
#[derive(Clone, Debug)]
pub struct Commit {
    pin: Pin,
    parents: Vec<Pin>,
    segment: Segment,
    // Only the repository asks for the next two.
    /// Objects it needs that are in no parent for certain and not in the segment.
    #[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
    shared: Vec<Shared>,
    /// Where the store had the parents after the first.
    #[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
    others: Vec<(Pin, Origin)>,
}
impl Commit {
    /// Record a finished state and everything staged for it.
    pub(crate) fn seal(
        mut stage: Stage<'_>,
        parents: &[Pin],
        roots: &Roots,
        changes: Vec<u8>,
    ) -> Self {
        let header = Header {
            parents: parents.to_vec(),
            state: stage.put(roots.encode()),
            changes: stage.put(changes),
        };
        let store = stage.store();
        let others = parents.iter().skip(1);
        let others = others.map(|id| (*id, store.origin(id).flatten())).collect();
        let pin = stage.put(header.encode());
        let (segment, shared) = stage.seal();
        Self {
            pin,
            parents: header.parents,
            segment,
            shared,
            others,
        }
    }
    /// Publication identity.
    pub fn pin(&self) -> Pin {
        self.pin
    }
    /// Ordered parents. The changes apply to the first one.
    pub fn parents(&self) -> &[Pin] {
        &self.parents
    }
    /// Objects absent from the store this commit was prepared against. Whoever
    /// keeps segments without a repository has to keep all that this store held.
    pub fn segment(&self) -> &Segment {
        &self.segment
    }
    /// Objects that were in the store, and that the first parent may not have.
    #[cfg(feature = "sqlite")]
    pub(crate) fn shared(&self) -> &[Shared] {
        &self.shared
    }
    /// The parents after the first, and where the store had them.
    #[cfg(feature = "sqlite")]
    pub(crate) fn others(&self) -> &[(Pin, Origin)] {
        &self.others
    }
    /// Add the new objects to the store that prepared this commit.
    pub fn admit(self, store: &mut Store<'_>) -> Result<Pin, Error> {
        store.admit(self.segment)?;
        Ok(self.pin)
    }
}
/// Prepare a commit whose changes apply to the first parent. With no parents
/// the changes apply to an empty graph. Nothing is published.
pub fn commit(store: &Store<'_>, parents: &[Pin], edits: &[Edit]) -> Result<Commit, Error> {
    if parents.len() > MAX_PARENTS {
        return Err(Error::Limit);
    }
    if has_repeats(parents) {
        return Err(Error::Invalid);
    }
    for parent in parents {
        Header::load(store, parent)?;
    }
    let mut stage = Stage::new(store);
    let roots = replay(&mut stage, store, parents.first(), edits)?;
    Ok(Commit::seal(stage, parents, &roots, edit::encode(edits)?))
}
/// Apply edits to a commit, or to an empty graph.
pub(crate) fn replay(
    stage: &mut Stage<'_>,
    store: &Store<'_>,
    base: Option<&Pin>,
    edits: &[Edit],
) -> Result<Roots, Error> {
    if let Some(base) = base {
        return apply(stage, &Graph::open(store, *base)?, edits);
    }
    // Start from an empty commit in a private store so that a first commit
    // and every later one share a single path.
    let mut scratch = Store::new();
    let mut empty = Stage::new(&scratch);
    let nothing = Assembler::new().finish(&mut empty)?;
    let origin = Commit::seal(empty, &[], &nothing, edit::encode(&[])?).admit(&mut scratch)?;
    let roots = apply(stage, &Graph::open(&scratch, origin)?, edits)?;
    // Maps left empty still refer to the private store.
    for map in Map::ALL {
        if roots[map] == nothing[map] {
            stage.put(scratch.get(&roots[map])?.to_vec());
        }
    }
    Ok(roots)
}
