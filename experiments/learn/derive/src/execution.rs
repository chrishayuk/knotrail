use super::{hex, Result};
use knotrail::{
    compute::{Call, Dependence, Given, Operations, Options, Outcome, Session},
    ordered2::{Graph, Outgoing, Store, Value},
    pin, Id, Pin,
};
use serde_json::{json, Value as Json};
use std::{collections::BTreeMap, sync::Mutex};

type Number = Option<i64>;
type Checked<T> = std::result::Result<T, &'static str>;
#[derive(Debug)]
struct Evidence {
    edge: Id,
    slot: usize,
    source: Id,
    history: Option<Pin>,
    number: Number,
}
#[derive(Default)]
pub(crate) struct Arithmetic(Mutex<Vec<(Id, Vec<Evidence>)>>);

impl Operations for Arithmetic {
    type Value = Number;
    type Error = &'static str;
    fn version(&self) -> Pin {
        pin(b"LEARN-DERIVE-001/1 checked signed i64, History, strict binary")
    }
    fn identity(&self, n: &Number) -> Pin {
        match n {
            None => pin(b"missing"),
            Some(x) => pin(&x.to_le_bytes()),
        }
    }
    fn is_candidate(&self, e: &Outgoing<'_>) -> bool {
        e.record.label == "blocked"
    }
    fn select(&self, _: &Call<'_, Number>) -> Checked<Vec<Id>> {
        Ok(vec![])
    }
    fn run(&self, call: Call<'_, Number>) -> Checked<Number> {
        let r = call.node.record;
        let reads = call
            .inputs
            .iter()
            .map(|i| Evidence {
                edge: i.edge.id,
                slot: i.edge.slot,
                source: i.edge.target,
                history: i.history(),
                number: i.value().copied().flatten(),
            })
            .collect::<Vec<_>>();
        let out = match (r.label, reads.as_slice()) {
            ("literal", []) => match r.get("value") {
                Some(Value::Int(n)) => Some(n),
                _ => return Err("missing literal"),
            },
            (op, [left, right]) => match (r.get("enabled"), left.number, right.number) {
                (Some(Value::Bool(true)), Some(a), Some(b)) => Some(
                    match op {
                        "add" => a.checked_add(b),
                        "mul" => a.checked_mul(b),
                        "sub" => a.checked_sub(b),
                        _ => return Err("bad operation"),
                    }
                    .ok_or("arithmetic overflow")?,
                ),
                (Some(Value::Bool(_)), _, _) => None,
                _ => return Err("bad authority"),
            },
            _ => return Err("bad arity"),
        };
        self.0.lock().unwrap().push((call.node.id, reads));
        Ok(out)
    }
}

pub fn receipt(store: &Store, graph: &Graph<'_>) -> Result<Json> {
    let mut session = Session::new(Arithmetic::default(), graph, Options::DEFAULT)
        .map_err(|e| format!("{e:?}"))?;
    session.observe(graph, []).map_err(|e| format!("{e:?}"))?;
    let revision_trace = match graph.parents()?.first() {
        Some(p) => incremental(
            &knotrail_learn::replay::reopen(store, &hex(*p))?,
            graph,
            &session,
        )?,
        None => Json::Null,
    };
    let mut rows = Vec::new();
    let mut issued = BTreeMap::new();
    let revision = hex(graph.commit());
    for (id, reads) in session.operations().0.lock().unwrap().iter() {
        let id = *id;
        let record = graph.get(id)?.record;
        let value = session.value(0, id).ok_or("no execution")?;
        let provenance = session.provenance(0, id).ok_or("no provenance")?;
        let basis = session
            .basis(graph, 0, id)
            .map_err(|e| format!("{e:?}"))?
            .ok_or("no basis")?;
        if reads.len() != basis.uses.len() {
            return Err("basis length".into());
        }
        let mut inputs = vec![];
        for (slot, (read, used)) in reads.iter().zip(&basis.uses).enumerate() {
            let edge = graph.edge(read.edge)?;
            let enabled = edge.record.label == "read";
            let dependence = match (enabled, used.given) {
                (true, Given::Value(Dependence::History)) => "history",
                (false, Given::Blocked) => "blocked",
                _ => return Err("unexpected dependency".into()),
            };
            if (used.edge, used.node, slot) != (read.edge, read.source, read.slot)
                || enabled != read.history.is_some()
                || (enabled
                    && (read.history != session.provenance(0, read.source) || used.is_unread))
            {
                return Err("execution and basis disagree".into());
            }
            let result = if read.number.is_some() {
                Some(issued.get(&read.source).ok_or("source not executed")?)
            } else {
                None
            };
            inputs.push(
                json!({"slot":slot,"use":read.edge,"port":edge.port,"dependence":dependence,"source":read.source,"enabled":enabled,
                "provenance":read.history.map(hex),"result":result,"value":read.number}),
            );
        }
        let invocation = format!("{revision}/0/{id}");
        let result = value.map(|_| format!("{invocation}/out"));
        if let Some(key) = result.clone() {
            issued.insert(id, key);
        }
        let enabled = record.get("enabled") != Some(Value::Bool(false));
        rows.push(
            json!({"id":id,"invocation":invocation,"op":record.label,"definition":format!("{}/{}",hex(session.operations().version()),record.label),"enabled":enabled,
            "status":if !enabled{"withdrawn"}else if value.is_none(){"missing"}else{"ok"},
            "inputs":inputs,"result":result,"value":value,"provenance":hex(provenance),
            "cause":hex(session.cause(0,id).ok_or("missing cause")?),
            "content":value.map(|_|hex(session.operations().identity(value)))}),
        );
    }
    if rows.len() != graph.nodes()?.len() {
        return Err("incomplete execution".into());
    }
    Ok(
        json!({"ok":true,"protocol":"LEARN-DERIVE-001/1","revision_trace":revision_trace,"pin":revision,"state":hex(graph.state()),
        "parents":graph.parents()?.into_iter().map(hex).collect::<Vec<_>>(),
        "implementation":hex(session.operations().version()),"calls":rows}),
    )
}

// Run a second, independently seeded session through Core revision handling.
// The incremental trace is never reconstructed from changes in scalar outputs.
fn incremental(parent: &Graph<'_>, graph: &Graph<'_>, cold: &Session<Arithmetic>) -> Result<Json> {
    let mut live = Session::new(Arithmetic::default(), parent, Options::DEFAULT)
        .map_err(|e| format!("{e:?}"))?;
    live.observe(parent, []).map_err(|e| format!("{e:?}"))?;
    live.operations().0.lock().unwrap().clear();
    let trace = live.revise(graph).map_err(|e| format!("{e:?}"))?;
    let records = live.operations().0.lock().unwrap();
    let mut effects = Vec::new();
    for node in graph.nodes()? {
        let id = node.id;
        if live.value(0, id) != cold.value(0, id)
            || live.cause(0, id) != cold.cause(0, id)
            || live.provenance(0, id) != cold.provenance(0, id)
        {
            return Err("incremental/cold disagreement".into());
        }
        let event = trace.outcome(0, id);
        let outcome = match event {
            Outcome::Ran(_) => "ran",
            Outcome::NotExamined => "not_examined",
            Outcome::Unread(_) => "unread",
            Outcome::SameCause(_) => "same_cause",
            Outcome::NewProvenance(_) => "new_provenance",
            Outcome::Remembered(_) => "remembered",
            Outcome::Recalled(_) => "recalled",
            _ => return Err("unexpected trace outcome".into()),
        };
        let calls = records.iter().find(|(n, _)| *n == id);
        if matches!(event, Outcome::Ran(_)) != calls.is_some() {
            return Err("incremental trace mismatch".into());
        }
        let rereads = calls.map(|(_, reads)| {
            reads
                .iter()
                .filter(|r| r.history.is_some())
                .map(|r| r.edge)
                .collect::<Vec<_>>()
        });
        effects.push(json!({"id":id,"outcome":outcome,"reread_uses":rereads}));
    }
    Ok(json!({"from":hex(parent.commit()),"events":effects,"ran":trace.ran()}))
}
