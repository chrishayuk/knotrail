//! What retained commits still need.
use crate::{
    ordered2::{diff, Graph, Occurrence, Store},
    snapshot::{Error, Pin},
};
use std::collections::BTreeSet;

/// Every resource that any of these commits refers to, such as a file of
/// weights. The consumer says what an occurrence refers to.
///
/// Release a resource only if it is missing here for **every** commit you must
/// still be able to run: all heads, recorded trials, open readers and whatever
/// you may want to go back to. A commit that cannot be read is an error and
/// never counts as needing nothing.
pub fn resources<K: Ord, I: IntoIterator<Item = K>>(
    store: &Store<'_>,
    commits: impl IntoIterator<Item = Pin>,
    of: impl Fn(&Occurrence<'_>) -> I,
) -> Result<BTreeSet<K>, Error> {
    let mut needed = BTreeSet::new();
    let mut last: Option<Graph<'_>> = None;
    for pin in commits {
        let graph = Graph::open(store, pin)?;
        // Neighbours in a history share most of their occurrences.
        match last {
            Some(last) => {
                let changes = diff(&last, &graph)?.nodes;
                let new = changes.iter().filter_map(|change| change.after.as_ref());
                needed.extend(new.flat_map(&of));
            }
            None => needed.extend(graph.nodes()?.iter().flat_map(&of)),
        }
        last = Some(graph);
    }
    Ok(needed)
}
