//! Read-only interpreter for TRUST-001/1. All executable transitions,
//! permissions, opportunity prices and fitted decisions come from a pinned
//! Core graph. Cursors are transient positions in one ordered stream.
#![forbid(unsafe_code)]
use knotrail::{
    ordered2::{Graph, Value},
    Id, Pin,
};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Role {
    Execution,
    Discovery,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Decline,
    Use,
    Audit,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Observation {
    Idle,
    Missing,
    Failure,
    Success,
}
#[derive(Debug, Clone)]
pub struct Cursor {
    pin: Pin,
    stream: Id,
    slot: usize,
    gate: Id,
    role: Role,
}
impl Cursor {
    pub fn gate(&self) -> Id {
        self.gate
    }
}
#[derive(Debug)]
pub struct Decision {
    cursor: Cursor,
    request: Id,
    action: Action,
    price: i64,
}
impl Decision {
    pub fn action(&self) -> Action {
        self.action
    }
    pub fn gate(&self) -> Id {
        self.cursor.gate
    }
    pub fn request(&self) -> Id {
        self.request
    }
    pub fn role(&self) -> Role {
        self.cursor.role
    }
    pub fn charged(&self) -> i64 {
        self.price
    }
}
fn int(g: &Graph<'_>, id: Id, key: &str) -> Result<i64> {
    match g.get(id)?.record.get(key) {
        Some(Value::Int(i)) => Ok(i),
        _ => Err(format!("missing {key}").into()),
    }
}
fn target(g: &Graph<'_>, owner: Id, index: usize, label: &str) -> Result<Id> {
    let row = g.row(owner)?;
    let e = row.uses().get(index).ok_or("slot outside row")?;
    if e.record.label != label {
        return Err("wrong role".into());
    }
    Ok(e.target)
}
/// Begin an independent replay from the policy's native initial gate.
pub fn start(g: &Graph<'_>, policy: Id, role: Role, stream: Id) -> Result<Cursor> {
    if g.get(policy)?.record.label != "Policy" || g.get(stream)?.record.label != "Episode" {
        return Err("invalid context".into());
    }
    let gate = match role {
        Role::Execution => target(g, policy, 0, "Execution")?,
        Role::Discovery => target(g, policy, 1, "Discovery")?,
    };
    Ok(Cursor {
        pin: g.commit(),
        stream,
        slot: 1,
        gate,
        role,
    })
}
/// Read only the next ordered request and its scoped permissions. Neither the
/// assessed outcome nor any future observation is an input to this decision.
pub fn decide(g: &Graph<'_>, c: &Cursor, request: Id) -> Result<Decision> {
    if g.commit() != c.pin
        || target(g, c.stream, c.slot, "Request")? != request
        || g.get(request)?.record.label != "Request"
    {
        return Err("wrong pin or request".into());
    }
    let role = match c.role {
        Role::Execution => 0,
        Role::Discovery => 1,
    };
    if g.get(c.gate)?.record.label != "Gate" || int(g, c.gate, "role")? != role {
        return Err("wrong gate".into());
    }
    let mask = int(g, request, "permit")?;
    let quote = int(g, request, "fee")?;
    let grant = int(g, c.gate, "accept")?;
    if !(0..8).contains(&mask) || quote < 0 || !(0..=1).contains(&grant) {
        return Err("invalid permission or price".into());
    }
    let action = if grant == 1 && mask & (1 << role) != 0 {
        Action::Use
    } else if grant == 0 && mask & 4 != 0 && quote <= int(g, c.gate, "audit_limit")? {
        Action::Audit
    } else {
        Action::Decline
    };
    Ok(Decision {
        cursor: c.clone(),
        request,
        action,
        price: if action == Action::Audit { quote } else { 0 },
    })
}
/// Advance through an ordered graph use. A declined opportunity cannot
/// supply evidence and a paid request cannot silently become idle.
pub fn advance(g: &Graph<'_>, d: &Decision, observation: Observation) -> Result<Cursor> {
    if d.cursor.pin != g.commit()
        || (d.action == Action::Decline) != (observation == Observation::Idle)
    {
        return Err("unauthorised or missing observation".into());
    }
    let (slot, label) = match observation {
        Observation::Idle => (0, "Idle"),
        Observation::Missing => (1, "Missing"),
        Observation::Failure => (2, "Bad"),
        Observation::Success => (3, "Good"),
    };
    let mut c = d.cursor.clone();
    c.gate = target(g, c.gate, slot, label)?;
    c.slot += 1;
    Ok(c)
}

/// Restore from authoritative turn records, verifying every prefix transition,
/// request, action and charge. The consumer verifies the repository pin before
/// entry. Checking the truth of the returned signs requires a domain evaluator.
pub fn resume(g: &Graph<'_>, history: Id, role: Role, completed: usize) -> Result<Cursor> {
    if g.get(history)?.record.label != "History" {
        return Err("invalid history".into());
    }
    let rows = g.row(history)?;
    let policy = target(g, history, 0, "Policy")?;
    let episode = target(g, history, 1, "Episode")?;
    if completed > rows.uses().len() - 2 {
        return Err("history too short".into());
    }
    let mut cursor = start(g, policy, role, episode)?;
    let (slot, before, after, action, signal, fee) = match role {
        Role::Execution => (
            1,
            "Execution",
            "NextExecution",
            "execute",
            "execution_sign",
            "direct_fee",
        ),
        Role::Discovery => (
            2,
            "Discovery",
            "NextDiscovery",
            "promote",
            "discovery_sign",
            "child_fee",
        ),
    };
    for use_ in &rows.uses()[2..2 + completed] {
        let id = use_.target;
        if use_.record.label != "Decision"
            || g.get(id)?.record.label != "Turn"
            || target(g, id, slot, before)? != cursor.gate
        {
            return Err("invalid history step".into());
        }
        let request = target(g, id, 0, "Request")?;
        let d = decide(g, &cursor, request)?;
        let kind = match d.action() {
            Action::Decline => 0,
            Action::Use => 1,
            Action::Audit => 2,
        };
        if int(g, id, action)? != kind || int(g, id, fee)? != d.charged() {
            return Err("decision or price mismatch".into());
        }
        let obs = match int(g, id, signal)? {
            0 => Observation::Idle,
            1 => Observation::Missing,
            2 => Observation::Failure,
            3 => Observation::Success,
            _ => return Err("unknown observation".into()),
        };
        cursor = advance(g, &d, obs)?;
        if cursor.gate != target(g, id, slot + 2, after)? {
            return Err("incorrect transition".into());
        }
    }
    Ok(cursor)
}
