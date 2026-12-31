//! Acquisition and qualification in a linear native Core history.
//!
//! Each decision adds a fresh node and its ordered uses in one Core commit.
//! Its parent pins all referenced inputs. No policy is inferred from agreement.
//! Reopen with the full commit ancestry. Callers retain publication control.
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
        self.order.iter().rev().map(|n| &self.entries[n]).find(|e|matches!(&e.decision,Decision::Qualify{acquisition,scope:s,..} if *acquisition==id && s==scope))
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
        let g = core(Graph::open(store, self.head))?;
        check(core(g.occurrence(id))?.is_none(), "decision id collision")?;
        self.validate(&g, d)?;
        let edits = encode(id, first_edge, d)?;
        core(commit(store, &[self.head], &edits))
    }
    /// Open a verified store at an immutable revision. Untracked legacy nodes
    /// remain untracked. Merges require an explicit reconciliation and are refused.
    pub fn open(store: &Store<'_>, head: Pin) -> Result<Self> {
        let mut chain = vec![];
        let mut at = head;
        loop {
            let graph = core(Graph::open(store, at))?;
            match core(graph.parents())?.as_slice() {
                [] => {
                    check(
                        core(graph.nodes())?
                            .iter()
                            .all(|n| !reserved(n.record.label)),
                        "unbound learning record",
                    )?;
                    break;
                }
                [prev] => {
                    chain.push(at);
                    at = *prev;
                }
                _ => return Err(Failure::Unsupported("merged decision history".into())),
            }
        }
        let mut h = Self {
            head: at,
            entries: BTreeMap::new(),
            order: vec![],
            groups: BTreeMap::new(),
        };
        for revision in chain.into_iter().rev() {
            let before = core(Graph::open(store, h.head))?;
            let after = core(Graph::open(store, revision))?;
            let delta = core(diff(&before, &after))?;
            let event = delta
                .nodes
                .iter()
                .filter_map(|c| c.after)
                .find(|n| reserved(n.record.label));
            if let Some(n) = event {
                let uses = core(after.row(n.id))?;
                let first = uses
                    .uses()
                    .first()
                    .ok_or_else(|| Failure::Invalid("missing subject".into()))?
                    .id;
                let d = decode(n.record, &uses)?;
                // Canonical reconstruction rejects rewritten events, reordered roles,
                // colliding use IDs and unrelated edits hidden in a decision.
                check(
                    h.append(store, n.id, first, &d)?.pin() == revision,
                    "noncanonical decision",
                )?;
                if let Decision::Revoke { target, .. } = &d {
                    h.invalidate(&before, vec![*target], revision)?
                }
                if let Decision::Acquire { evidence, .. } | Decision::Qualify { evidence, .. } = &d
                {
                    for e in evidence {
                        if let Some(g) = &e.group {
                            h.groups.insert(e.node, g.clone());
                        }
                    }
                }
                h.order.push(n.id);
                h.entries.insert(
                    n.id,
                    Entry {
                        id: n.id,
                        input: h.head,
                        revision,
                        decision: d,
                        invalidated: None,
                    },
                );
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
                    changed.iter().all(|id| !h.entries.contains_key(id)),
                    "mutated learning history",
                )?;
                h.invalidate(&before, changed.into_iter().collect(), revision)?;
            }
            h.head = revision;
        }
        Ok(h)
    }
    fn invalidate(&mut self, g: &Graph<'_>, roots: Vec<Id>, pin: Pin) -> Result<()> {
        if roots.is_empty() || self.entries.is_empty() {
            return Ok(());
        }
        for id in core(reach(g, roots, Direction::Readers, |_| true, u64::MAX))? {
            if let Some(e) = self.entries.get_mut(&id) {
                e.invalidated.get_or_insert(pin);
            }
        }
        Ok(())
    }
}

fn encode(id: Id, first: Id, d: &Decision) -> Result<Vec<Edit>> {
    let mut edges = vec![];
    let mut link = |target, role: &str, group: Option<&str>| -> Result<()> {
        let e = first
            .checked_add(edges.len() as u64)
            .ok_or_else(|| Failure::Invalid("use overflow".into()))?;
        let fields = group.map(|g| ("group", Value::Text(g)));
        edges.push(EdgeDecl {
            id: e,
            target,
            port: 0,
            weight: 1.,
            body: core(Body::new(role, e, fields.as_slice()))?,
        });
        Ok(())
    };
    let (label, mut props, obs) = match d {
        Decision::Acquire {
            subject,
            evidence,
            parents,
            offers,
            complete,
            reason,
        } => {
            link(*subject, "definition", None)?;
            for p in parents {
                link(*p, "learned_using", None)?
            }
            for a in offers {
                link(*a, "considered", None)?
            }
            (
                ACQUIRE,
                vec![
                    ("reason", Value::Text(reason)),
                    ("complete", Value::Bool(*complete)),
                ],
                evidence.as_slice(),
            )
        }
        Decision::Qualify {
            acquisition,
            scope,
            evidence,
            complete,
            permissions,
            reason,
        } => {
            link(*acquisition, "acquisition", None)?;
            (
                QUALIFY,
                vec![
                    ("reason", Value::Text(reason)),
                    ("complete", Value::Bool(*complete)),
                    ("scope", Value::Text(scope)),
                    ("execute", Value::Bool(permissions.execute)),
                    ("promote", Value::Bool(permissions.promote)),
                ],
                evidence.as_slice(),
            )
        }
        Decision::Revoke {
            target,
            finding,
            reason,
        } => {
            link(*target, "invalidates", None)?;
            link(*finding, "finding", None)?;
            (REVOKE, vec![("reason", Value::Text(reason))], &[][..])
        }
    };
    for e in obs {
        link(e.node, "evidence", e.group.as_deref())?
    }
    props.sort_by_key(|p| p.0);
    Ok(vec![
        Edit::PutNode(id, core(Body::new(label, id, &props))?),
        Edit::SetRow(id, edges),
    ])
}
fn decode(n: Record<'_>, row: &knotrail::ordered2::Row<'_>) -> Result<Decision> {
    let text = |name| match n.get(name) {
        Some(Value::Text(t)) => Ok(t.to_string()),
        _ => Err(Failure::Invalid("missing description".into())),
    };
    let flag = |name| match n.get(name) {
        Some(Value::Bool(t)) => Ok(t),
        _ => Err(Failure::Invalid("missing flag".into())),
    };
    let target = |slot| {
        row.uses()
            .get(slot)
            .map(|e: &knotrail::ordered2::Outgoing<'_>| e.target)
            .ok_or_else(|| Failure::Invalid("missing target".into()))
    };
    let ids = |role: &str| {
        row.uses()
            .iter()
            .filter(|e| e.record.label == role)
            .map(|e| e.target)
            .collect::<Vec<Id>>()
    };
    let evidence = || {
        row.uses()
            .iter()
            .filter(|e| e.record.label == "evidence")
            .map(|e| Evidence {
                node: e.target,
                group: match e.record.get("group") {
                    Some(Value::Text(v)) => Some(v.to_string()),
                    _ => None,
                },
            })
            .collect::<Vec<_>>()
    };
    let reason = text("reason")?;
    match n.label {
        ACQUIRE => Ok(Decision::Acquire {
            subject: target(0)?,
            parents: ids("learned_using"),
            offers: ids("considered"),
            evidence: evidence(),
            complete: flag("complete")?,
            reason,
        }),
        QUALIFY => Ok(Decision::Qualify {
            acquisition: target(0)?,
            scope: text("scope")?,
            evidence: evidence(),
            complete: flag("complete")?,
            permissions: Permissions {
                execute: flag("execute")?,
                promote: flag("promote")?,
            },
            reason,
        }),
        REVOKE => Ok(Decision::Revoke {
            target: target(0)?,
            finding: target(1)?,
            reason,
        }),
        _ => Err(Failure::Unsupported("unrecognised learn schema".into())),
    }
}
