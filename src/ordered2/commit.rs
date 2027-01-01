//! Publications: parents, recorded changes and a graph state.
use super::{
    apply::apply,
    assemble::Assembler,
    edit::{self, Edit},
    header::{has_repeats, Header, MAX_PARENTS},
    schema::{Map, Roots},
    segment::Segment,
    store::{Objects, Shared, Sink, Stage, Store},
    view::Graph,
};
#[cfg(feature = "dense")]
use super::{dense::changed::Change, store::ByPin};
use crate::{Error, Pin};

/// A new publication. Persist the segment, then retain the commit pin.
#[derive(Clone, Debug)]
pub struct Commit {
    pin: Pin,
    parents: Vec<Pin>,
    segment: Segment,
    // Only the repository asks for them.
    /// Objects it needs that are in no parent for certain and not in the segment.
    #[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
    shared: Vec<Shared>,
    /// New chunks as what differs from older ones.
    #[cfg(feature = "dense")]
    changes: ByPin<Change>,
}
impl Commit {
    /// Record a finished state and everything staged for it.
    pub(crate) fn seal(
        mut stage: Stage<'_>,
        parents: &[Pin],
        roots: &Roots,
        changes: Vec<u8>,
    ) -> Self {
        let pin = finish(&mut stage, parents, roots, changes);
        #[cfg(feature = "dense")]
        let changes = stage.changes();
        let (segment, shared) = stage.seal();
        Self {
            #[cfg(feature = "dense")]
            changes,
            pin,
            parents: parents.to_vec(),
            segment,
            shared,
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
    #[cfg(feature = "dense")]
    pub(crate) fn changes(&self) -> &ByPin<Change> {
        &self.changes
    }
    /// Whether the store that prepared this commit had all of it already. That its
    /// root can be read does not say so: a store that reads on use keeps what it
    /// read, also when the rest was dropped from the repository since.
    #[cfg(feature = "compute")]
    pub(crate) fn was_there(&self) -> bool {
        self.segment.is_empty()
    }
    /// Objects that were in the store, and that the first parent may not have.
    #[cfg(feature = "sqlite")]
    pub(crate) fn shared(&self) -> &[Shared] {
        &self.shared
    }
    /// Add the new objects to the store that prepared this commit.
    pub fn admit(self, store: &mut Store<'_>) -> Result<Pin, Error> {
        store.admit(self.segment)?;
        Ok(self.pin)
    }
}
/// Give a sink what names a finished state. Returns the pin of the commit.
pub(super) fn finish(
    sink: &mut impl Sink,
    parents: &[Pin],
    roots: &Roots,
    changes: Vec<u8>,
) -> Pin {
    let header = Header {
        parents: parents.to_vec(),
        state: sink.put(roots.encode()),
        changes: sink.put(changes),
    };
    sink.put(header.encode())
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
        Header::asked(store, parent)?;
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
