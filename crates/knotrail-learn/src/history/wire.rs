//! Map a decision to native node properties and ordered roles.
use super::*;
pub(super) fn encode(item: &Submission) -> Result<Vec<Edit>> {
    let (id, first, d) = (item.id, item.first_edge, &item.decision);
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
    if let Some(i) = item.investigation {
        link(i.family, "investigation", None)?;
        props.push(("candidates", Value::Uint(i.candidates)));
        if let Some(round) = i.round {
            props.push(("round", Value::Uint(round)));
        }
    }
    if let Some(source) = item.evidence_from {
        link(source, "evidence_from", None)?;
    } else {
        for e in obs {
            link(e.node, "evidence", e.group.as_deref())?
        }
    }
    props.sort_by_key(|p| p.0);
    Ok(vec![
        Edit::PutNode(id, core(Body::new(label, id, &props))?),
        Edit::SetRow(id, edges),
    ])
}
pub(super) fn decode(n: Record<'_>, row: &knotrail::ordered2::Row<'_>) -> Result<Decision> {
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
    let reason = text("reason")?;
    match n.label {
        ACQUIRE => Ok(Decision::Acquire {
            subject: target(0)?,
            parents: ids("learned_using"),
            offers: ids("considered"),
            evidence: read_panel(row),
            complete: flag("complete")?,
            reason,
        }),
        QUALIFY => Ok(Decision::Qualify {
            acquisition: target(0)?,
            scope: text("scope")?,
            evidence: read_panel(row),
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

pub(super) fn read_panel(row: &knotrail::ordered2::Row<'_>) -> Vec<Evidence> {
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
}
