//! Whether planned dependencies would close a cycle.
//!
//! A new dependency from a to b closes a cycle exactly when b already leads to
//! a, through existing and planned dependencies. The check walks backwards
//! from every a. It looks at the dependents of an existing node only once for
//! the whole plan, and asks before each step.
use std::collections::{BTreeMap, BTreeSet};

/// The existing dependencies.
pub trait Dependencies {
    /// Names an existing or a planned node.
    type Node: Copy + Ord;
    /// Whether this node is only planned. Nothing that exists depends on it.
    fn is_planned(&self, node: Self::Node) -> bool;
    /// One entry for each use of an existing node. An entry is `None` if the
    /// use is no dependency or the plan replaces it. It is charged for all the
    /// same, before it is read.
    fn dependents(&self, node: Self::Node) -> impl ExactSizeIterator<Item = Option<Self::Node>>;
    /// A shortcut for a plan with a single dependency: whether it is certain
    /// that this existing node depends on nothing. Call `visit` before each use
    /// that you look at.
    fn is_leaf<S>(
        &self,
        node: Self::Node,
        visit: &mut impl FnMut() -> Result<(), S>,
    ) -> Result<bool, S> {
        let _ = (node, visit);
        Ok(false)
    }
}
/// Names held for a planned pair: both ends, in both directions.
const PAIR: u64 = 4;
/// Names held for a dependency found on the way, or for a node still to visit.
const LINK: u64 = 2;

/// Whether adding all `planned` dependencies, from the first node to the
/// second, would close a cycle. Repeats count once. Nothing is changed.
///
/// `charge` is called before each step with the number of uses it looks at and
/// how many node names the check then holds in memory. An error ends the check.
/// The answer, the order of reads and every charge depend only on the plan and
/// on what `graph` returns.
///
/// ```
/// use knotrail::acyclic::{closes_cycle, Dependencies};
/// /// Each step needs the one before it.
/// struct Steps(u32);
/// impl Dependencies for Steps {
///     type Node = u32;
///     fn is_planned(&self, step: u32) -> bool {
///         step >= self.0
///     }
///     fn dependents(&self, step: u32) -> impl ExactSizeIterator<Item = Option<u32>> {
///         let next = Some(step + 1).filter(|next| !self.is_planned(*next));
///         next.into_iter().map(Some)
///     }
/// }
/// let mut left = 100;
/// let mut charge = |visits, _held| {
///     left = u64::checked_sub(left, visits).ok_or("too much work")?;
///     Ok(())
/// };
/// assert_eq!(closes_cycle(&Steps(5), [(4, 0)], &mut charge), Ok(false));
/// assert_eq!(closes_cycle(&Steps(5), [(0, 4)], &mut charge), Ok(true));
/// assert_eq!(closes_cycle(&Steps(500), [(0, 499)], &mut charge), Err("too much work"));
/// ```
pub fn closes_cycle<G: Dependencies, S>(
    graph: &G,
    planned: impl IntoIterator<Item = (G::Node, G::Node)> + Clone,
    charge: &mut impl FnMut(u64, u64) -> Result<(), S>,
) -> Result<bool, S> {
    // Nothing that exists leads to a new node.
    let is_safe = |(from, to)| graph.is_planned(from) && !graph.is_planned(to);
    if planned.clone().into_iter().all(is_safe) {
        return Ok(false);
    }
    let mut search = Search {
        dependents: BTreeMap::new(),
        read: BTreeSet::new(),
        held: 0,
        has_one_end: false,
    };
    let mut plan = BTreeMap::<G::Node, BTreeSet<G::Node>>::new();
    for (from, to) in planned {
        if from == to {
            return Ok(true);
        }
        charge(0, search.held + PAIR)?;
        if plan.entry(from).or_default().insert(to) {
            search.dependents.entry(to).or_default().insert(from);
            search.held += PAIR;
        }
    }
    // Decide this before dependents of existing nodes are added below.
    let mut ends = search.dependents.keys();
    let end = ends.next().copied().filter(|_| ends.next().is_none());
    search.has_one_end = end.is_some();
    if let (Some(to), 1, Some(from)) = (end, plan.len(), plan.keys().next()) {
        let exist = !graph.is_planned(*from) && !graph.is_planned(to);
        if exist && graph.is_leaf(to, &mut || charge(1, search.held))? {
            return Ok(false);
        }
    }
    for (from, to) in &plan {
        if search.leads_back(graph, *from, to, charge)? {
            return Ok(true);
        }
    }
    Ok(false)
}
struct Search<N> {
    /// Known dependents, planned and existing.
    dependents: BTreeMap<N, BTreeSet<N>>,
    /// Existing nodes whose uses have been read.
    read: BTreeSet<N>,
    held: u64,
    /// Every planned dependency leads to the same node. All walks then ask the
    /// same question, so one never repeats what an earlier one covered.
    has_one_end: bool,
}
impl<N: Copy + Ord> Search<N> {
    /// Whether one of `ends` leads to `from`.
    fn leads_back<S>(
        &mut self,
        graph: &impl Dependencies<Node = N>,
        from: N,
        ends: &BTreeSet<N>,
        charge: &mut impl FnMut(u64, u64) -> Result<(), S>,
    ) -> Result<bool, S> {
        let is_unreachable = graph.is_planned(from) && !self.dependents.contains_key(&from);
        if is_unreachable || self.is_covered(from) {
            return Ok(false);
        }
        charge(0, self.held + LINK)?;
        let mut seen = BTreeSet::from([from]);
        let mut todo = vec![from];
        while let Some(node) = todo.pop() {
            if !graph.is_planned(node) && !self.read.contains(&node) {
                self.read_dependents(graph, node, LINK * seen.len() as u64, charge)?;
            }
            for &prior in self.dependents.get(&node).into_iter().flatten() {
                if ends.contains(&prior) {
                    return Ok(true);
                }
                if !self.is_covered(prior) && !seen.contains(&prior) {
                    charge(0, self.held + LINK * (seen.len() as u64 + 1))?;
                    seen.insert(prior);
                    todo.push(prior);
                }
            }
        }
        Ok(false)
    }
    fn is_covered(&self, node: N) -> bool {
        self.has_one_end && self.read.contains(&node)
    }
    /// Looking costs a visit even if there is nothing.
    fn read_dependents<S>(
        &mut self,
        graph: &impl Dependencies<Node = N>,
        node: N,
        walk: u64,
        charge: &mut impl FnMut(u64, u64) -> Result<(), S>,
    ) -> Result<(), S> {
        charge(1, self.held + walk + 1)?;
        self.held += 1;
        self.read.insert(node);
        let mut uses = graph.dependents(node);
        for at in 0..uses.len() {
            if at > 0 {
                charge(1, self.held + walk)?;
            }
            let Some(prior) = uses.next().flatten() else {
                continue;
            };
            charge(0, self.held + walk + LINK)?;
            if self.dependents.entry(node).or_default().insert(prior) {
                self.held += LINK;
            }
        }
        Ok(())
    }
}
