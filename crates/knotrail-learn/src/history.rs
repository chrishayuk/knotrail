//! Acquisition and qualification in a linear native Core history.
//!
//! One or more independent decisions can share a Core input revision.
//! Its parent pins all referenced inputs. No policy is inferred from agreement.
//! Reopen with the full commit ancestry. Callers retain publication control.
mod wire;
use crate::evidence::{Independence, Permissions};
use crate::{check, Failure, Result};
use knotrail::{
    ordered2::{
        analysis::{reach, Direction},
        commit, diff, Body, Commit, EdgeDecl, Edit, Graph, Record, Store, Value,
    },
    Id, Pin,
};
use std::collections::{BTreeMap, BTreeSet};
use wire::{decode, encode, read_panel};

const PANEL: &str = "learn_panel_v1";
const ACQUIRE: &str = "learn_acquire_v1";
const QUALIFY: &str = "learn_qualify_v1";
const REVOKE: &str = "learn_revoke_v1";
fn reserved(s: &str) -> bool {
    s.starts_with("learn_")
}
fn core<T>(r: std::result::Result<T, knotrail::Error>) -> Result<T> {
    r.map_err(|e| Failure::Invalid(format!("Core history: {e:?}")))
}
/// An observation at the decision's input revision.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Evidence {
    /// Native observation node.
    pub node: Id,
    /// Shared source group across folds and revisions, if known.
    pub group: Option<String>,
}
/// Ordered relationships. Prior acquisitions are decision IDs, independent
/// of the executable input edges of the acquired definition.
#[derive(Debug, Clone, Eq, PartialEq)]
pub enum Decision {
    /// Incorporation of an executable definition.
    Acquire {
        /// Consumer-designated executable head.
        subject: Id,
        /// Direct evidence, including selection and calibration.
        evidence: Vec<Evidence>,
        /// Prior acquisitions or specific current promotion grants used in discovery.
        /// Include a grant to capture its assessment as a source of selection.
        parents: Vec<Id>,
        /// Ordered native offers, including unsuccessful alternatives.
        offers: Vec<Id>,
        /// Producer declares all acquisition origins and parents present.
        complete: bool,
        /// Consumer's reason for acceptance.
        reason: String,
    },
    /// New standing under one consumer-defined contract.
    Qualify {
        /// Acquisition record under review.
        acquisition: Id,
        /// Stable name of the assessment contract, including usage context.
        scope: String,
        /// Native measurements, in assessment order.
        evidence: Vec<Evidence>,
        /// Whether the population and group declaration are complete.
        complete: bool,
        /// Independent permissions reported by the consumer.
        permissions: Permissions,
        /// Why this outcome was chosen, including rejections.
        reason: String,
    },
    /// Invalidate an acquisition or a particular qualification.
    Revoke {
        /// Earlier decision. Revocation of a qualification does not unlearn its subject.
        target: Id,
        /// Native occurrence explaining the invalidation.
        finding: Id,
        /// Producer's explanation.
        reason: String,
    },
}
/// A producer's report of the search family at this decision. No statistical
/// threshold follows from these counts. The family is a native producer node.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct Investigation {
    /// Stable search family in the input graph.
    pub family: Id,
    /// Candidates actually investigated, including rejected offers.
    pub candidates: u64,
    /// One-based investigation number declared for this family, if known.
    pub round: Option<u64>,
}
/// A decision made against the same reviewed graph as the rest of its batch.
/// IDs in a batch must increase. Use separate commits for sequential decisions.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Submission {
    /// Fresh decision node.
    pub id: Id,
    /// First free use ID for this decision.
    pub first_edge: Id,
    /// Full semantics, even when reusing an earlier panel.
    pub decision: Decision,
    /// Optional producer report. Omission leaves the search extent unknown.
    pub investigation: Option<Investigation>,
    /// Earlier native panel with exactly the same ordered evidence.
    /// A change to the underlying evidence invalidates all its readers.
    pub evidence_from: Option<Id>,
}
fn observations(d: &Decision) -> &[Evidence] {
    match d {
        Decision::Acquire { evidence, .. } | Decision::Qualify { evidence, .. } => evidence,
        Decision::Revoke { .. } => &[],
    }
}
/// Immutable evidence record. The ID names the decision node.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Entry {
    /// Record identity.
    pub id: Id,
    /// Exact revision in which the evidence and subject were read.
    pub input: Pin,
    /// Revision that first contains this decision.
    pub revision: Pin,
    /// Ordered facts and declared policy.
    pub decision: Decision,
    /// Search size and repeated investigation, when declared.
    pub investigation: Option<Investigation>,
    /// Source panel when the same ordered evidence was reused.
    pub evidence_from: Option<Id>,
    /// First loss of validity, including through ancestors.
    pub invalidated: Option<Pin>,
}
/// Validated view, always reconstructed from native history. No second log.
#[derive(Debug)]
pub struct History {
    head: Pin,
    entries: BTreeMap<Id, Entry>,
    order: Vec<Id>,
    groups: BTreeMap<Id, String>,
    latest: BTreeMap<Id, BTreeMap<String, Id>>,
    panels: BTreeMap<Id, (Vec<Evidence>, bool)>,
}
impl History {
    /// Decision order follows commits, never node numbering.
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.order.iter().map(|i| &self.entries[i])
    }
    /// Look up a recorded decision. Legacy definitions have no implicit record.
    pub fn get(&self, id: Id) -> Option<&Entry> {
        self.entries.get(&id)
    }
    /// Latest standing only. An invalidated assessment never falls back to
    /// an older assessment. Missing and explicitly denied are distinct.
    pub fn standing(&self, id: Id, scope: &str) -> Option<Permissions> {
        let grant = self.latest(id, scope)?;
        match &grant.decision {
            Decision::Qualify { permissions, .. } if grant.invalidated.is_none() => {
                Some(*permissions)
            }
            _ => None,
        }
    }
    fn latest(&self, id: Id, scope: &str) -> Option<&Entry> {
        self.get(*self.latest.get(&id)?.get(scope)?)
    }
    /// Compare the declared assessment groups to all acquisition ancestors
    /// as of the assessment. This result does not grant authority.
    pub fn independence(&self, qualification: Id) -> Result<Independence> {
        let Some(Entry {
            decision:
                Decision::Qualify {
                    acquisition,
                    evidence,
                    complete,
                    ..
                },
            ..
        }) = self.get(qualification)
        else {
            return Err(Failure::Invalid("expected qualification".into()));
        };
        let mut known = *complete && !evidence.is_empty();
        let mut groups = BTreeSet::new();
        for e in evidence {
            if let Some(g) = &e.group {
                groups.insert(g);
            } else {
                known = false
            }
        }
        let mut seen = BTreeSet::new();
        let mut pending = vec![*acquisition];
        let mut overlap = BTreeSet::new();
        while let Some(a) = pending.pop() {
            if !seen.insert(a) {
                continue;
            }
            let evidence = match &self.entries[&a].decision {
                Decision::Acquire {
                    parents,
                    evidence,
                    complete,
                    ..
                } => {
                    known &= *complete && (!evidence.is_empty() || !parents.is_empty());
                    pending.extend(parents);
                    evidence
                }
                Decision::Qualify {
                    acquisition,
                    evidence,
                    complete,
                    ..
                } => {
                    known &= *complete && !evidence.is_empty();
                    pending.push(*acquisition);
                    evidence
                }
                Decision::Revoke { .. } => return Err(Failure::Invalid("invalid ancestor".into())),
            };
            for e in evidence {
                if let Some(g) = &e.group {
                    if groups.contains(g) {
                        overlap.insert(g.clone());
                    }
                } else {
                    known = false
                }
            }
        }
        Ok(if !overlap.is_empty() {
            Independence::Overlap(overlap)
        } else if known {
            Independence::DeclaredDisjoint
        } else {
            Independence::Unknown
        })
    }
    fn require(&self, id: Id, acquire: bool) -> Result<()> {
        let e = self
            .get(id)
            .ok_or_else(|| Failure::Invalid("missing prior decision".into()))?;
        check(
            e.invalidated.is_none()
                && (matches!(e.decision, Decision::Acquire { .. })
                    || (!acquire && matches!(e.decision, Decision::Qualify { .. }))),
            "ineligible prior decision",
        )
    }
    fn validate(&self, g: &Graph<'_>, d: &Decision) -> Result<()> {
        let node = |id| {
            check(
                !reserved(core(g.get(id))?.record.label),
                "expected producer node",
            )
        };
        let (ev, reason) = match d {
            Decision::Acquire {
                subject,
                evidence,
                parents,
                offers,
                reason,
                ..
            } => {
                node(*subject)?;
                for &i in parents {
                    self.require(i, false)?;
                    if let Decision::Qualify {
                        acquisition,
                        scope,
                        permissions,
                        ..
                    } = &self.entries[&i].decision
                    {
                        check(
                            permissions.promote
                                && self.latest(*acquisition, scope).is_some_and(|g| g.id == i),
                            "missing current promotion",
                        )?;
                    }
                }
                for &i in offers {
                    node(i)?
                }
                (evidence, reason)
            }
            Decision::Qualify {
                acquisition,
                evidence,
                scope,
                reason,
                ..
            } => {
                self.require(*acquisition, true)?;
                check(!scope.trim().is_empty(), "blank scope")?;
                (evidence, reason)
            }
            Decision::Revoke {
                target,
                finding,
                reason,
            } => {
                self.require(*target, false)?;
                node(*finding)?;
                return check(!reason.trim().is_empty(), "blank reason");
            }
        };
        check(!reason.trim().is_empty(), "blank reason")?;
        let mut seen = BTreeSet::new();
        for e in ev {
            node(e.node)?;
            if let (Some(group), Some(old)) = (&e.group, self.groups.get(&e.node)) {
                check(group == old, "inconsistent origin group")?;
            }
            check(
                seen.insert(e.node) && e.group.as_ref().is_none_or(|x| !x.trim().is_empty()),
                "duplicate observation or blank group",
            )?;
        }
        Ok(())
    }
    /// Prepare one append at the exact reviewed head. Allocate a fresh decision
    /// ID and a contiguous unused range of edge IDs. Publish using Core's normal
    /// head check. Publication, concurrency and storage remain caller-owned.
    pub fn append(
        &self,
        store: &Store<'_>,
        id: Id,
        first_edge: Id,
        d: &Decision,
    ) -> Result<Commit> {
        self.append_batch(
            store,
            &[Submission {
                id,
                first_edge,
                decision: d.clone(),
                investigation: None,
                evidence_from: None,
            }],
        )
    }
    /// Prepare an atomic set of independent decisions on the current pin.
    /// All references must predate the set. Order by increasing ID. There may
    /// be at most one assessment per (acquisition, scope). Revoke separately.
    pub fn append_batch(&self, store: &Store<'_>, items: &[Submission]) -> Result<Commit> {
        check(
            !items.is_empty() && items.windows(2).all(|w| w[0].id < w[1].id),
            "empty or unordered decision set",
        )?;
        let g = core(Graph::open(store, self.head))?;
        let mut edits = vec![];
        let mut groups = BTreeMap::new();
        let mut assessments = BTreeSet::new();
        for item in items {
            check(
                core(g.occurrence(item.id))?.is_none(),
                "decision id collision",
            )?;
            self.validate(&g, &item.decision)?;
            match &item.decision {
                Decision::Revoke { .. } => check(items.len() == 1, "isolate revocations")?,
                Decision::Qualify {
                    acquisition, scope, ..
                } => check(
                    assessments.insert((*acquisition, scope)),
                    "duplicate assessment scope",
                )?,
                _ => {}
            }
            if let Some(i) = item.investigation {
                check(
                    i.round != Some(0) && !reserved(core(g.get(i.family))?.record.label),
                    "invalid investigation family or round",
                )?;
            }
            let obs = observations(&item.decision);
            if let Some(id) = item.evidence_from {
                check(
                    !obs.is_empty()
                        && self
                            .panels
                            .get(&id)
                            .is_some_and(|(panel, live)| *live && panel == obs),
                    "invalid evidence reference",
                )?;
            }
            for e in obs {
                if let Some(group) = &e.group {
                    check(
                        groups.insert(e.node, group).is_none_or(|v| v == group),
                        "inconsistent group within batch",
                    )?;
                }
            }
            edits.extend(encode(item)?);
        }
        core(commit(store, &[self.head], &edits))
    }
    /// Declare an immutable ordered evidence panel. References to it
    /// depend on the observations, never on another consumer's grant.
    pub fn panel(
        &self,
        store: &Store<'_>,
        id: Id,
        first: Id,
        evidence: &[Evidence],
    ) -> Result<Commit> {
        let g = core(Graph::open(store, self.head))?;
        check(
            !evidence.is_empty() && core(g.occurrence(id))?.is_none(),
            "empty or colliding panel",
        )?;
        let mut seen = BTreeSet::new();
        let mut edges = Vec::new();
        for e in evidence {
            check(
                seen.insert(e.node) && !reserved(core(g.get(e.node))?.record.label),
                "invalid panel member",
            )?;
            if let Some(group) = &e.group {
                check(
                    !group.trim().is_empty() && self.groups.get(&e.node).is_none_or(|v| v == group),
                    "inconsistent panel group",
                )?;
            }
            let edge = first
                .checked_add(edges.len() as u64)
                .ok_or_else(|| Failure::Invalid("panel overflow".into()))?;
            let prop = e.group.as_deref().map(|v| ("group", Value::Text(v)));
            edges.push(EdgeDecl {
                id: edge,
                target: e.node,
                port: 0,
                weight: 1.,
                body: core(Body::new("evidence", edge, prop.as_slice()))?,
            });
        }
        core(commit(
            store,
            &[self.head],
            &[
                Edit::PutNode(id, core(Body::new(PANEL, id, &[]))?),
                Edit::SetRow(id, edges),
            ],
        ))
    }
    /// Last validated revision.
    pub fn head(&self) -> Pin {
        self.head
    }
    /// Read a single declared decision and at most one shared evidence row at
    /// this graph. This is historical content only. Use a validated History
    /// for effective permissions, independence, input pins and invalidation.
    pub fn inspect(g: &Graph<'_>, id: Id) -> Result<Submission> {
        let n = core(g.get(id))?;
        let uses = core(g.row(id))?;
        let first_edge = uses
            .uses()
            .first()
            .ok_or_else(|| Failure::Invalid("missing subject".into()))?
            .id;
        let mut decision = decode(n.record, &uses)?;
        let mut investigation = None;
        let mut evidence_from = None;
        for e in uses.uses() {
            match e.record.label {
                "investigation" => {
                    let Some(Value::Uint(candidates)) = n.record.get("candidates") else {
                        return Err(Failure::Invalid("missing population".into()));
                    };
                    let round = match n.record.get("round") {
                        None => None,
                        Some(Value::Uint(round)) if round > 0 => Some(round),
                        _ => return Err(Failure::Invalid("invalid round".into())),
                    };
                    investigation = Some(Investigation {
                        family: e.target,
                        candidates,
                        round,
                    });
                }
                "evidence_from" => {
                    let row = core(g.row(e.target))?;
                    check(
                        core(g.get(e.target))?.record.label == PANEL,
                        "invalid evidence panel",
                    )?;
                    let source = read_panel(&row);
                    let evidence = match &mut decision {
                        Decision::Qualify { evidence, .. } | Decision::Acquire { evidence, .. } => {
                            evidence
                        }
                        _ => return Err(Failure::Invalid("unexpected shared panel".into())),
                    };
                    check(
                        !source.is_empty() && evidence.is_empty() && evidence_from.is_none(),
                        "invalid shared panel",
                    )?;
                    *evidence = source;
                    evidence_from = Some(e.target);
                }
                _ => {}
            }
        }
        Ok(Submission {
            id,
            first_edge,
            decision,
            investigation,
            evidence_from,
        })
    }
    /// Open the complete linear chain from a verified Core store.
    pub fn open(store: &Store<'_>, head: Pin) -> Result<Self> {
        let (at, chain) = Self::path(store, head, None)?;
        let graph = core(Graph::open(store, at))?;
        check(
            core(graph.nodes())?
                .iter()
                .all(|n| !reserved(n.record.label)),
            "unbound learning record",
        )?;
        let mut h = Self {
            head: at,
            entries: BTreeMap::new(),
            order: vec![],
            groups: BTreeMap::new(),
            latest: BTreeMap::new(),
            panels: BTreeMap::new(),
        };
        for revision in chain.into_iter().rev() {
            h.step(store, revision)?;
        }
        Ok(h)
    }
    fn path(store: &Store<'_>, mut at: Pin, base: Option<Pin>) -> Result<(Pin, Vec<Pin>)> {
        let mut chain = vec![];
        while Some(at) != base {
            let graph = core(Graph::open(store, at))?;
            match core(graph.parents())?.as_slice() {
                [] => {
                    check(base.is_none(), "not a descendant")?;
                    break;
                }
                [prev] => {
                    chain.push(at);
                    at = *prev;
                }
                _ => return Err(Failure::Unsupported("merged decision history".into())),
            }
        }
        Ok((at, chain))
    }
    /// Validate only the commits since the current pin. Refuses forks.
    /// If a suffix fails validation the view stops at the last valid commit.
    pub fn advance(&mut self, store: &Store<'_>, head: Pin) -> Result<()> {
        let (_, chain) = Self::path(store, head, Some(self.head))?;
        for revision in chain.into_iter().rev() {
            self.step(store, revision)?;
        }
        Ok(())
    }
    fn step(&mut self, store: &Store<'_>, revision: Pin) -> Result<()> {
        let before = core(Graph::open(store, self.head))?;
        let after = core(Graph::open(store, revision))?;
        let delta = core(diff(&before, &after))?;
        if let Some(n) = delta
            .nodes
            .iter()
            .filter_map(|c| c.after)
            .find(|n| n.record.label == PANEL)
        {
            let row = core(after.row(n.id))?;
            let first = row
                .uses()
                .first()
                .ok_or_else(|| Failure::Invalid("empty panel".into()))?
                .id;
            let obs = read_panel(&row);
            check(
                self.panel(store, n.id, first, &obs)?.pin() == revision,
                "noncanonical panel",
            )?;
            for e in &obs {
                if let Some(group) = &e.group {
                    self.groups.insert(e.node, group.clone());
                }
            }
            self.panels.insert(n.id, (obs, true));
            self.head = revision;
            return Ok(());
        }
        let events = delta
            .nodes
            .iter()
            .filter_map(|c| c.after)
            .filter(|n| reserved(n.record.label))
            .map(|n| Self::inspect(&after, n.id))
            .collect::<Result<Vec<_>>>()?;
        if !events.is_empty() {
            check(
                self.append_batch(store, &events)?.pin() == revision,
                "noncanonical decisions",
            )?;
            for item in events {
                let Submission {
                    id,
                    decision,
                    investigation,
                    evidence_from,
                    ..
                } = item;
                if let Decision::Revoke { target, .. } = &decision {
                    self.invalidate(&before, vec![*target], revision)?;
                }
                if let Decision::Qualify {
                    acquisition, scope, ..
                } = &decision
                {
                    self.latest
                        .entry(*acquisition)
                        .or_default()
                        .insert(scope.clone(), id);
                }
                for e in observations(&decision) {
                    if let Some(g) = &e.group {
                        self.groups.insert(e.node, g.clone());
                    }
                }
                self.order.push(id);
                self.entries.insert(
                    id,
                    Entry {
                        id,
                        input: self.head,
                        revision,
                        decision,
                        investigation,
                        evidence_from,
                        invalidated: None,
                    },
                );
            }
        } else {
            let mut changed = BTreeSet::new();
            for c in delta.nodes {
                if c.before.is_some() {
                    changed.insert(c.id);
                }
            }
            for c in delta.edges {
                if let Some(e) = c.before {
                    changed.insert(e.owner);
                }
                if let Some(e) = c.after {
                    check(
                        !reserved(core(after.get(e.target))?.record.label),
                        "producer depends on learning record",
                    )?;
                    if core(before.occurrence(e.owner))?.is_some() {
                        changed.insert(e.owner);
                    }
                }
            }
            check(
                changed
                    .iter()
                    .all(|id| !self.entries.contains_key(id) && !self.panels.contains_key(id)),
                "mutated learning history",
            )?;
            self.invalidate(&before, changed.into_iter().collect(), revision)?;
        }
        self.head = revision;
        Ok(())
    }
    fn invalidate(&mut self, g: &Graph<'_>, roots: Vec<Id>, pin: Pin) -> Result<()> {
        if roots.is_empty() || (self.entries.is_empty() && self.panels.is_empty()) {
            return Ok(());
        }
        for id in core(reach(g, roots, Direction::Readers, |_| true, u64::MAX))? {
            if let Some((_, live)) = self.panels.get_mut(&id) {
                *live = false;
            }
            if let Some(e) = self.entries.get_mut(&id) {
                e.invalidated.get_or_insert(pin);
            }
        }
        Ok(())
    }
}

/// A reduced, read-only view of current standing and its recorded causes.
/// Older non-causal assessments remain in Core. Never append to a projection.
#[derive(Debug)]
pub struct Current(History);
impl Current {
    /// Original full-history pin.
    pub fn head(&self) -> Pin {
        self.0.head()
    }
    /// Includes superseded decisions still needed by descendants or findings.
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.0.entries()
    }
    /// A retained decision by ID, if part of this projection.
    pub fn get(&self, id: Id) -> Option<&Entry> {
        self.0.get(id)
    }
    /// Current scoped permissions, with no fallback after invalidation.
    pub fn standing(&self, acquisition: Id, scope: &str) -> Option<Permissions> {
        self.0.standing(acquisition, scope)
    }
    /// Group comparison for a retained qualification.
    pub fn independence(&self, qualification: Id) -> Result<Independence> {
        self.0.independence(qualification)
    }
}
impl History {
    /// Project the latest grant per scope, all acquisitions and revocations,
    /// and the transitive input decisions of every retained record. The
    /// original store is untouched. Use [History::inspect] for earlier rows.
    pub fn current(&self) -> Current {
        let mut todo: Vec<Id> = self
            .latest
            .values()
            .flat_map(|v| v.values().copied())
            .collect();
        todo.extend(
            self.entries()
                .filter(|e| !matches!(e.decision, Decision::Qualify { .. }))
                .map(|e| e.id),
        );
        let mut entries = BTreeMap::new();
        while let Some(id) = todo.pop() {
            if entries.contains_key(&id) {
                continue;
            }
            let e = &self.entries[&id];
            match &e.decision {
                Decision::Acquire { parents, .. } => todo.extend(parents),
                Decision::Qualify { acquisition, .. } => todo.push(*acquisition),
                Decision::Revoke { target, .. } => todo.push(*target),
            }
            entries.insert(id, e.clone());
        }
        let order = self
            .order
            .iter()
            .filter(|id| entries.contains_key(id))
            .copied()
            .collect();
        Current(History {
            order,
            entries,
            latest: self.latest.clone(),
            head: self.head,
            panels: BTreeMap::new(),
            groups: BTreeMap::new(),
        })
    }
}
