//! What retained commits still need.
use crate::{
    ordered2::{diff, Graph, Record, Store},
    snapshot::{Error, Pin},
};
use std::collections::BTreeSet;

/// Every resource that any of these commits refers to, such as a file of
/// weights. The consumer says what a declaration refers to, be it that of an
/// occurrence or of a use.
///
/// Release a resource only if it is missing here for **every** commit you must
/// still be able to run: all heads, recorded trials, open readers and whatever
/// you may want to go back to. A commit that cannot be read is an error and
/// never counts as needing nothing.
pub fn resources<K: Ord, I: IntoIterator<Item = K>>(
    store: &Store<'_>,
    commits: impl IntoIterator<Item = Pin>,
    of: impl Fn(&Record<'_>) -> I,
) -> Result<BTreeSet<K>, Error> {
    let mut needed = BTreeSet::new();
    let mut last: Option<Graph<'_>> = None;
    for pin in commits {
        let graph = Graph::open(store, pin)?;
        // Neighbours in a history share most of their declarations.
        if let Some(last) = last {
            let changes = diff(&last, &graph)?;
            let nodes = changes.nodes.iter().filter_map(|c| c.after.as_ref());
            needed.extend(nodes.flat_map(|node| of(&node.record)));
            let uses = changes.edges.iter().filter_map(|c| c.after.as_ref());
            needed.extend(uses.flat_map(|e| of(&e.record)));
        } else {
            let rows = graph.rows()?;
            for node in graph.nodes()? {
                needed.extend(of(&node.record));
                let row = rows.row(node.id)?;
                needed.extend(row.uses().iter().flat_map(|e| of(&e.record)));
            }
        }
        last = Some(graph);
    }
    Ok(needed)
}
