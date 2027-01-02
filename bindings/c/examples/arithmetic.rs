//! What the Python `Graph` does, straight on the engine and without the C
//! boundary. `bindings/python/tests/test_parity.py` runs both on the same steps,
//! and both must print the same bytes.
//!
//! arithmetic script FILE                    the steps in a file, one in a line
//! arithmetic learn DIRECTORY                learn a line, correct one answer
//! arithmetic carry-on DIRECTORY FROM TO N   go on with what either has saved
use knotrail::{
    compute::*,
    ordered2::{Edit, *},
    pin, Id, Pin,
};
use std::{collections::BTreeMap, env, error::Error, fmt::Write as _, fs, path::Path, sync::Arc};

type Outcome<T> = Result<T, Box<dyn Error>>;
const OPTIONS: Options = Options {
    operations: 1 << 20,
    remembered: 1 << 24,
    ..Options::DEFAULT
};
const CAPACITY: u64 = 1 << 30;

struct Arithmetic;
impl Operations for Arithmetic {
    type Value = f64;
    type Error = &'static str;
    fn version(&self) -> Pin {
        pin(b"knotrail python arithmetic 1")
    }
    fn identity(&self, value: &f64) -> Pin {
        pin(&Bits.encode(value))
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == "BEFORE").into()
    }
    fn dependence(&self, _: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        Dependence::Value
    }
    fn waits(&self, call: &Call<'_, f64>) -> Result<Vec<Wait>, Self::Error> {
        let is_waiting = call.node.record.label == "Input" && call.observed.is_none();
        Ok(is_waiting
            .then_some(Wait::Observation)
            .into_iter()
            .collect())
    }
    fn run(&self, call: Call<'_, f64>) -> Result<f64, Self::Error> {
        let given: Vec<_> = call.inputs.iter().map(Input::value).collect();
        let number = |name| match call.node.record.get(name) {
            Some(Value::Float(number)) => Ok(number),
            _ => Err("no number"),
        };
        match (call.node.record.label, &given[..]) {
            ("Input", _) => call.observed.copied().ok_or("not given"),
            ("Number", _) => number("value"),
            ("Parameter", [before]) => match call.observed.or(*before) {
                Some(value) => Ok(*value),
                None => number("start"),
            },
            ("Negate", [Some(a)]) => Ok(-**a),
            ("Add", [Some(a), Some(b)]) => Ok(**a + **b),
            ("Subtract", [Some(a), Some(b)]) => Ok(**a - **b),
            ("Multiply", [Some(a), Some(b)]) => Ok(**a * **b),
            // Python refuses this, so the graph does.
            ("Divide", [Some(_), Some(b)]) if **b == 0.0 => Err("ZeroDivisionError"),
            ("Divide", [Some(a), Some(b)]) => Ok(**a / **b),
            _ => Err("unknown"),
        }
    }
    /// As the boundary counts eight bytes in a vector.
    fn size(&self, _: &f64) -> usize {
        size_of::<Vec<u8>>() + size_of::<f64>()
    }
}
/// Eight bytes, highest first, and one pattern for every NaN.
struct Bits;
impl Codec for Bits {
    type Value = f64;
    /// The name that the C library gives its own codec, which writes the same bytes.
    fn version(&self) -> Pin {
        pin(b"the bytes themselves")
    }
    fn encode(&self, value: &f64) -> Vec<u8> {
        let bits = match value.is_nan() {
            true => 0x7ff8 << 48,
            false => value.to_bits(),
        };
        bits.to_be_bytes().to_vec()
    }
    fn decode(&self, bytes: &[u8]) -> Option<f64> {
        Some(f64::from_be_bytes(bytes.try_into().ok()?))
    }
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
fn shown(value: Option<&f64>) -> String {
    value.map_or("-".into(), |value| hex(&Bits.encode(value)))
}
fn unhex(text: &str) -> Outcome<f64> {
    Ok(f64::from_bits(u64::from_str_radix(text, 16)?))
}
fn word(outcome: knotrail::compute::Outcome) -> &'static str {
    use knotrail::compute::Outcome::*;
    match outcome {
        Ran(_) => "ran",
        SameCause(_) => "same_cause",
        NewProvenance(_) => "new_provenance",
        Unread(_) => "unread",
        Remembered(_) => "remembered",
        Recalled(_) => "recalled",
        Replaced(_) => "replaced",
        Suspended(_) => "suspended",
        _ => "other",
    }
}
fn refused(refusal: Refusal<&'static str>) -> Box<dyn Error> {
    let said = match refusal {
        Refusal::Operation { node, tick, error } => format!("operation {node} {tick} {error}"),
        Refusal::Cycle => "cycle".into(),
        Refusal::Budget(..) => "budget".into(),
        Refusal::Stranded(node) => format!("stranded {node}"),
        Refusal::Absent(Absent::Tick(tick)) => format!("absent {tick}"),
        other => format!("{other:?}"),
    };
    said.into()
}

#[derive(Clone, PartialEq)]
struct Node {
    label: String,
    name: Option<String>,
    /// The bits of what is written into the graph here.
    number: u64,
    /// ID and target of each use.
    uses: Vec<(Id, Id)>,
}
impl Node {
    fn body(&self) -> Outcome<Body> {
        let mut properties = vec![];
        if let Some(name) = &self.name {
            properties.push(("name", Value::Text(name)));
        }
        let number = Value::Float(f64::from_bits(self.number));
        match self.label.as_str() {
            "Number" => properties.push(("value", number)),
            "Parameter" => properties.push(("start", number)),
            _ => {}
        }
        Ok(Body::new(&self.label, 1, &properties)?)
    }
    fn row(&self) -> Outcome<Vec<EdgeDecl>> {
        let role = match self.label.as_str() {
            "Parameter" => "BEFORE",
            _ => "OPERAND",
        };
        let edge = |(id, target): &(Id, Id)| {
            Ok(EdgeDecl {
                id: *id,
                target: *target,
                port: 0,
                weight: 1.0,
                body: Body::new(role, 1, &[])?,
            })
        };
        self.uses.iter().map(edge).collect()
    }
}
type Nodes = BTreeMap<Id, Node>;
/// Values by occurrence, or None to take one back.
type Given = Vec<(Id, Option<f64>)>;
type Tried = Result<Trace, Refusal<&'static str>>;

/// A graph being edited, and the computation that follows it.
struct Model {
    store: Store<'static>,
    session: Option<Session<Arithmetic>>,
    /// The history that it was opened from.
    opened: Option<String>,
    nodes: Nodes,
    committed: Nodes,
    last_node: Id,
    last_use: Id,
    /// What was put in place of results, to find it again after a refusal.
    replaced: BTreeMap<(u64, Id), f64>,
    /// Of the last step.
    trace: Vec<(u64, Id, &'static str)>,
    examined: u64,
    reads: u64,
    /// Results put in doubt.
    doubted: u64,
}
fn when(session: &mut Session<Arithmetic>, evaluation: Evaluation) {
    session.change_options(|options| options.evaluation = evaluation);
}
/// Mark every value first, so that nothing runs with only some of them.
fn together(
    session: &mut Session<Arithmetic>,
    graph: &Graph<'_>,
    tick: u64,
    given: &Given,
    doubted: &mut u64,
) -> Tried {
    for (id, value) in given {
        session.intervene(graph, tick, *id, *value)?;
        *doubted += session.spent().invalidated;
    }
    session.settle(graph)
}
impl Model {
    fn new() -> Self {
        Self {
            store: Store::new(),
            session: None,
            opened: None,
            nodes: Nodes::new(),
            committed: Nodes::new(),
            last_node: 0,
            last_use: 0,
            replaced: BTreeMap::new(),
            trace: vec![],
            examined: 0,
            reads: 0,
            doubted: 0,
        }
    }
    fn add(&mut self, label: &str, name: Option<&str>, number: f64, targets: &[Id]) -> Id {
        self.last_node += 1;
        let uses = targets.iter().map(|target| {
            self.last_use += 1;
            (self.last_use, *target)
        });
        let node = Node {
            uses: uses.collect(),
            label: label.into(),
            name: name.map(String::from),
            number: number.to_bits(),
        };
        self.nodes.insert(self.last_node, node);
        self.last_node
    }
    fn parameter(&mut self, name: &str, start: f64) -> Id {
        self.add("Parameter", Some(name), start, &[self.last_node + 1])
    }
    fn node(&mut self, id: Id) -> Outcome<&mut Node> {
        Ok(self.nodes.get_mut(&id).ok_or("no such operation")?)
    }
    fn edits(&self) -> Outcome<Vec<Edit>> {
        // The commit covers the order of its edits: rows go by their owner.
        let (mut puts, mut rows, mut removed) = (vec![], BTreeMap::new(), vec![]);
        for (id, node) in &self.nodes {
            let old = self.committed.get(id);
            let said = |node: &Node| (node.label.clone(), node.name.clone(), node.number);
            if old.map(said) != Some(said(node)) {
                puts.push(Edit::PutNode(*id, node.body()?));
            }
            if old.map_or(&[][..], |old| &old.uses) != node.uses {
                rows.insert(*id, node.row()?);
            }
        }
        for (id, old) in &self.committed {
            if !self.nodes.contains_key(id) {
                if !old.uses.is_empty() {
                    rows.insert(*id, vec![]);
                }
                removed.push(Edit::RemoveNode(*id));
            }
        }
        let rows = rows.into_iter().map(|(id, row)| Edit::SetRow(id, row));
        Ok(puts.into_iter().chain(rows).chain(removed).collect())
    }
    /// Returns the commit if there is a new one.
    fn commit(&mut self) -> Outcome<Option<Commit>> {
        let parent = self.session.as_ref().map(Session::revision);
        let edits = self.edits()?;
        if parent.is_some() && edits.is_empty() {
            return Ok(None);
        }
        let parents: Vec<_> = parent.into_iter().collect();
        let made = commit(&self.store, &parents, &edits)?;
        let tip = made.pin();
        if Graph::open(&self.store, tip).is_err() {
            made.clone().admit(&mut self.store)?;
        }
        let graph = Graph::open(&self.store, tip)?;
        match &mut self.session {
            Some(session) => {
                let trace = session.revise(&graph).map_err(refused)?;
                self.took(&trace);
            }
            None => {
                let session = Session::new(Arithmetic, &graph, OPTIONS);
                self.session = Some(session.map_err(refused)?);
            }
        }
        self.committed = self.nodes.clone();
        Ok(Some(made))
    }
    fn took(&mut self, trace: &Trace) {
        let events = trace.events();
        let events = events.map(|(tick, node, outcome)| (tick, node, word(outcome)));
        self.trace.extend(events);
        let spent = self
            .session
            .as_ref()
            .map(Session::spent)
            .unwrap_or_default();
        self.examined += spent.logical.operations;
        self.reads += spent.logical.reads;
        self.doubted += spent.invalidated;
    }
    /// The session and the graph that it follows.
    fn parts(&mut self) -> Outcome<(&mut Session<Arithmetic>, Graph<'_>)> {
        let session = self.session.as_mut().ok_or("nothing is committed")?;
        let graph = Graph::open(&self.store, session.revision())?;
        Ok((session, graph))
    }
    fn session(&self) -> Outcome<&Session<Arithmetic>> {
        Ok(self.session.as_ref().ok_or("nothing is committed")?)
    }
    fn observe(&mut self, given: Given) -> Outcome<()> {
        let (session, graph) = self.parts()?;
        let values = given
            .into_iter()
            .filter_map(|(id, value)| Some((id, value?)));
        let trace = session.observe(&graph, values).map_err(refused)?;
        self.took(&trace);
        Ok(())
    }
    /// All values or none.
    fn change(&mut self, tick: u64, given: &Given) -> Outcome<()> {
        let old = given.iter();
        let old = old.map(|(id, _)| (*id, self.replaced.get(&(tick, *id)).copied()));
        let old: Given = old.collect();
        let (session, graph) = self.parts()?;
        let evaluation = session.options().evaluation;
        // By all calls but the last.
        let mut doubted = 0;
        let trace = if evaluation == Evaluation::OnDemand || given.len() == 1 {
            let mut trace = Ok(Trace::default());
            for (at, (id, value)) in given.iter().enumerate() {
                if at > 0 {
                    doubted += session.spent().invalidated;
                }
                trace = Ok(session
                    .intervene(&graph, tick, *id, *value)
                    .map_err(refused)?);
            }
            trace
        } else {
            when(session, Evaluation::OnDemand);
            let trace = together(session, &graph, tick, given, &mut doubted);
            if trace.is_err() {
                let budget = session.options().budget.clone();
                session.change_options(|options| options.budget = Budget::UNLIMITED);
                together(session, &graph, tick, &old, &mut 0).map_err(refused)?;
                session.change_options(|options| options.budget = budget);
            }
            when(session, evaluation);
            trace
        };
        self.took(&trace.map_err(refused)?);
        self.doubted += doubted;
        for (id, value) in given {
            match value {
                Some(value) => self.replaced.insert((tick, *id), *value),
                None => self.replaced.remove(&(tick, *id)),
            };
        }
        Ok(())
    }
    fn probe(&mut self, tick: u64, node: Id, given: &Given) -> Outcome<String> {
        let label = |id| self.committed.get(id).map(|node| node.label.clone());
        let given_there = given.iter().map(|(id, _)| (*id, label(id)));
        let given_there = given_there.filter(|(_, label)| {
            let label = label.as_deref();
            label == Some("Input") || label == Some("Parameter")
        });
        let given_there: BTreeMap<Id, _> = given_there.collect();
        let is_given = |id: &Id| given_there.contains_key(id);
        let (session, graph) = self.parts()?;
        let evaluation = session.options().evaluation;
        when(session, Evaluation::OnDemand);
        let said = session.probe(|probe| {
            let mut doubted = 0;
            let is_next = tick == probe.ticks();
            if is_next {
                let values = given.iter().filter(|(id, _)| is_given(id));
                let values = values.filter_map(|(id, value)| Some((*id, (*value)?)));
                probe.observe(&graph, values)?;
                doubted += probe.spent().invalidated;
            }
            for (id, value) in given {
                if !is_next || !is_given(id) {
                    probe.intervene(&graph, tick, *id, *value)?;
                    doubted += probe.spent().invalidated;
                }
            }
            let trace = probe.settle(&graph)?;
            let value = |status: &Option<Status<'_, f64>>| match status {
                Some(Status::Value(value)) => shown(Some(value)),
                _ => shown(None),
            };
            let mut out = shown(probe.value(tick, node));
            for effect in probe.effects() {
                let (before, after) = (value(&effect.before), value(&effect.after));
                out += &format!(" {}:{}:{before}:{after}", effect.tick, effect.node);
            }
            let examined = probe.spent().logical.operations;
            out += &format!(" examined {examined} ran {} doubted {doubted}", trace.ran());
            Ok(out)
        });
        when(session, evaluation);
        said.map_err(refused)
    }
    /// Put a copy of an operation in place of another at all ticks, if no value of the
    /// history differs then. The binding looks at the effects of a probe. This compares
    /// all there is before and after.
    fn instead(&mut self, old: Id, new: Id) -> Outcome<String> {
        let before = self.nodes.clone();
        let Node { label, uses, .. } = before[&new].clone();
        let uses = uses.iter().map(|(_, target)| {
            self.last_use += 1;
            (self.last_use, *target)
        });
        let uses: Vec<_> = uses.collect();
        let read: Vec<Id> = uses.iter().map(|(_, target)| *target).collect();
        let node = self.node(old)?;
        (node.label, node.uses) = (label, uses);
        let made = commit(&self.store, &[self.session()?.revision()], &self.edits()?)?;
        let candidate = std::mem::replace(&mut self.nodes, before);
        if Graph::open(&self.store, made.pin()).is_err() {
            made.clone().admit(&mut self.store)?;
        }
        // What was put in place inside of what goes.
        let (mut todo, mut part) = (vec![old], vec![]);
        while let Some(id) = todo.pop() {
            if !read.contains(&id) && !part.contains(&id) {
                part.push(id);
                todo.extend(self.committed[&id].uses.iter().map(|(_, target)| *target));
            }
        }
        let is_given = |id: &Id| ["Input", "Parameter"].contains(&&*self.committed[id].label);
        let put = self.replaced.keys().copied();
        let put: Vec<_> = put
            .filter(|(_, id)| part.contains(id) && !is_given(id))
            .collect();
        let all: Vec<Id> = self.committed.keys().copied().collect();
        let session = self.session.as_mut().ok_or("nothing is committed")?;
        let graph = Graph::open(&self.store, session.revision())?;
        let revised = Graph::open(&self.store, made.pin())?;
        let mut look = |nodes: &[Id], back: &[(u64, Id)], is_revised: bool| {
            session.probe(|probe| {
                for (tick, id) in back {
                    probe.intervene(&graph, *tick, *id, None)?;
                }
                let graph = if is_revised { &revised } else { &graph };
                if is_revised {
                    probe.revise(graph)?;
                }
                probe.settle(graph)?;
                let mut seen = BTreeMap::new();
                for tick in 0..probe.ticks() {
                    for id in nodes {
                        let waits = probe.blockers(graph, tick, *id)?;
                        seen.insert((tick, *id), (shown(probe.value(tick, *id)), waits));
                    }
                }
                Ok(seen)
            })
        };
        let [is, would_be] = [false, true].map(|to| look(&all, &[], to));
        let (is, would_be) = (is.map_err(refused)?, would_be.map_err(refused)?);
        let mut found = is
            .keys()
            .find(|place| is[place] != would_be[place])
            .copied();
        found = found.or(put.iter().find(|(_, id)| *id == old).copied());
        if found.is_none() && !put.is_empty() {
            found = match [false, true].map(|to| look(&[old], &put, to)) {
                [Ok(a), Ok(b)] => a.keys().find(|place| a[place] != b[place]).copied(),
                _ => Some((put[0].0, old)),
            };
        }
        if let Some((tick, id)) = found {
            return Ok(format!("cannot {tick} {id}"));
        }
        self.nodes = candidate;
        self.commit()?;
        Ok("replaced".into())
    }
    fn settle(&mut self) -> Outcome<()> {
        let (session, graph) = self.parts()?;
        let trace = session.settle(&graph).map_err(refused)?;
        self.took(&trace);
        Ok(())
    }
    /// Every result of every tick, and why.
    fn dump(&self) -> Outcome<String> {
        let session = self.session()?;
        let mut out = format!("graph {}", hex(&session.revision()));
        for tick in 0..session.ticks() {
            for id in self.committed.keys() {
                let cause = session.cause(tick, *id).ok_or("not known")?;
                let provenance = session.provenance(tick, *id).ok_or("not known")?;
                let value = shown(session.value(tick, *id));
                let (cause, provenance) = (hex(&cause[..8]), hex(&provenance[..8]));
                write!(out, "\n{tick} {id} {value} {cause} {provenance}")?;
            }
        }
        Ok(out)
    }
    /// Save under a name that is free. A saved session keeps its name, so this makes
    /// another one that is told the same. It runs everything again, where the C library
    /// takes the results over, so that the two are compared.
    fn save_as(&self, repository: &mut Repository, name: &str) -> Outcome<()> {
        let mut session = self.told_the_same(repository)?;
        let sessions = Sessions::of(repository, Bits, CAPACITY)?;
        Ok(sessions.save(repository, name, &mut session)?)
    }
    fn told_the_same(&self, repository: &mut Repository) -> Outcome<Session<Arithmetic>> {
        let session = self.session()?;
        let log = match &self.opened {
            None => Log::of([0; 32], "", &Bits, session)?.0,
            Some(name) => {
                let sessions = Sessions::of(repository, Bits, CAPACITY)?;
                let mut log = sessions.log(repository, name)?.ok_or("no such history")?;
                let _ = log.add(&Bits, session)?;
                log
            }
        };
        let begun = Graph::open(&self.store, log.entries()[0].commit())?;
        let mut other = Session::new(Arithmetic, &begun, OPTIONS).map_err(refused)?;
        // Everything runs, once and at the end, and not again after each correction.
        when(&mut other, Evaluation::OnDemand);
        let value = |bytes: &[u8]| Bits.decode(bytes).ok_or("no number");
        for entry in &log.entries()[1..] {
            let graph = Graph::open(&self.store, other.revision())?;
            let trace = match entry.fact()? {
                Fact::Observe { values, .. } => {
                    let values = values.into_iter().map(|(id, v)| Ok((id, value(v)?)));
                    let values = values.collect::<Outcome<Vec<_>>>()?;
                    other.observe(&graph, values)
                }
                Fact::Replace {
                    tick,
                    node,
                    value: new,
                } => other.intervene(&graph, tick, node, new.map(value).transpose()?),
                Fact::Revise { .. } => other.revise(&Graph::open(&self.store, entry.commit())?),
                other => return Err(format!("{other:?}").into()),
            };
            trace.map_err(refused)?;
        }
        when(&mut other, Evaluation::Eager);
        let graph = Graph::open(&self.store, other.revision())?;
        other.settle(&graph).map_err(refused)?;
        Ok(other)
    }
    /// Go on with what either program has saved.
    fn open(repository: &mut Repository, name: &str) -> Outcome<Self> {
        let mut model = Self::new();
        model.store = repository.load(Verify::Now)?;
        let sessions = Arc::new(Sessions::of(repository, Bits, CAPACITY)?);
        let session = sessions.open(repository, name, Arithmetic, &model.store, OPTIONS);
        let session = session.map_err(|error| format!("{error:?}"))?;
        model.session = Some(session.ok_or("no such history")?);
        model.opened = Some(name.into());
        model.settle()?;
        Ok(model)
    }
}

fn step(model: &mut Model, line: &str) -> Outcome<String> {
    let words: Vec<_> = line.split(' ').collect();
    let at = |at: usize| Ok::<u64, Box<dyn Error>>(words.get(at).ok_or("too short")?.parse()?);
    let given = |from: usize| -> Outcome<Given> {
        let read = |word: &&str| {
            let (id, value) = word.split_once('=').ok_or("no value")?;
            let value = (value != "-").then(|| unhex(value)).transpose()?;
            Ok((id.parse()?, value))
        };
        words[from..].iter().map(read).collect()
    };
    match words[0] {
        "input" => _ = model.add("Input", Some(words[1]), 0.0, &[]),
        "parameter" => _ = model.parameter(words[1], unhex(words[2])?),
        "number" => _ = model.add("Number", None, unhex(words[1])?, &[]),
        "negate" => _ = model.add("Negate", None, 0.0, &[at(1)?]),
        "operation" => _ = model.add(words[1], None, 0.0, &[at(2)?, at(3)?]),
        "swap" => model.node(at(1)?)?.uses.reverse(),
        "operands" => {
            let uses = &mut model.node(at(1)?)?.uses;
            (uses[0].1, uses[1].1) = (at(2)?, at(3)?);
        }
        "set" => model.node(at(1)?)?.number = unhex(words[2])?.to_bits(),
        "remove" => _ = model.nodes.remove(&at(1)?),
        "discard" => model.nodes = model.committed.clone(),
        "limit" => {
            let logical = Work {
                operations: words[1].parse().unwrap_or(u64::MAX),
                ..Work::UNLIMITED
            };
            let (session, _) = model.parts()?;
            session.change_options(|options| options.budget.logical = logical);
        }
        "demand" => when(model.parts()?.0, Evaluation::OnDemand),
        "dump" => return model.dump(),
        "read" => {
            let (tick, node) = (at(1)?, at(2)?);
            let (session, graph) = model.parts()?;
            session.demand(&graph, tick, [node]).map_err(refused)?;
            return Ok(shown(session.value(tick, node)));
        }
        "instead" => return model.instead(at(1)?, at(2)?),
        "probe" => {
            model.commit()?;
            return model.probe(at(1)?, at(2)?, &given(3)?);
        }
        change => {
            match change {
                "commit" => _ = model.commit()?,
                "observe" => {
                    model.commit()?;
                    model.observe(given(1)?)?;
                }
                "change" => {
                    model.commit()?;
                    model.change(at(1)?, &given(2)?)?;
                }
                "settle" => {
                    when(model.parts()?.0, Evaluation::Eager);
                    model.commit()?;
                    model.settle()?;
                }
                other => return Err(format!("no step is called {other}").into()),
            }
            let mut out = format!(
                "examined {} reads {} doubted {}",
                model.examined, model.reads, model.doubted
            );
            for (tick, node, word) in &model.trace {
                write!(out, " {tick}:{node}:{word}")?;
            }
            return Ok(out);
        }
    }
    Ok("done".into())
}
fn script(file: &str) -> Outcome<()> {
    let mut model = Model::new();
    for line in fs::read_to_string(file)?.lines() {
        (model.trace, model.examined) = (vec![], 0);
        (model.reads, model.doubted) = (0, 0);
        match step(&mut model, line) {
            Ok(said) => println!("{line}: {said}"),
            Err(refused) => println!("{line}: refused {refused}"),
        }
    }
    Ok(())
}

// A learner of y = a * x + b. The rule is its own and no part of the engine.
const RATE: f64 = 0.05;
const DATA: [(f64, f64); 4] = [(1.0, 10.0), (2.0, 13.0), (3.0, 16.0), (4.0, 19.0)];
const TICKS: u64 = 2000;
const WRONG_AT: u64 = 6;
const WRONG: f64 = 160.0;
const X: Id = 1;
const Y: Id = 2;
const A: Id = 3;
const B: Id = 4;
const PREDICTION: Id = 6;
const ERROR: Id = 7;

fn line() -> Model {
    let mut model = Model::new();
    let (x, y) = (
        model.add("Input", Some("x"), 0.0, &[]),
        model.add("Input", Some("y"), 0.0, &[]),
    );
    let (a, b) = (model.parameter("a", 0.0), model.parameter("b", 0.0));
    let times = model.add("Multiply", None, 0.0, &[a, x]);
    let prediction = model.add("Add", Some("prediction"), 0.0, &[times, b]);
    model.add("Subtract", Some("error"), 0.0, &[y, prediction]);
    model
}
impl Model {
    fn at(&self, tick: u64, id: Id) -> Outcome<f64> {
        let value = self.session()?.value(tick, id);
        Ok(*value.ok_or("no value")?)
    }
    /// What the rule makes of a tick: a and b for the next one.
    fn learned(&self, tick: u64) -> Outcome<[(Id, f64); 2]> {
        let error = self.at(tick, ERROR)?;
        Ok([
            (A, self.at(tick, A)? + RATE * error * self.at(tick, X)?),
            (B, self.at(tick, B)? + RATE * error),
        ])
    }
    fn experience(&mut self, x: f64, y: Option<f64>) -> Outcome<()> {
        let mut given = vec![(X, Some(x))];
        given.extend(y.map(|y| (Y, Some(y))));
        if let Some(last) = self.session()?.ticks().checked_sub(1) {
            given.extend(self.learned(last)?.map(|(id, value)| (id, Some(value))));
        }
        self.observe(given)
    }
    fn teach(&mut self, ticks: u64, is_wrong: bool) -> Outcome<()> {
        for _ in 0..ticks {
            let tick = self.session()?.ticks();
            let (x, y) = DATA[(tick % 4) as usize];
            let y = if is_wrong && tick == WRONG_AT {
                WRONG
            } else {
                y
            };
            self.experience(x, Some(y))?;
        }
        Ok(())
    }
    fn told(&self, name: &str) -> Outcome<()> {
        let session = self.session()?;
        let mut all = vec![];
        for tick in 0..session.ticks() {
            for id in X..=ERROR {
                all.extend(Bits.encode(&self.at(tick, id)?));
            }
        }
        println!(
            "{name}: {} ticks, every value {}",
            session.ticks(),
            hex(&pin(&all))
        );
        let ran = self
            .trace
            .iter()
            .filter(|(.., word)| *word == "ran")
            .count();
        println!("examined {}, ran {ran}", self.examined);
        for n in [1, 4, 6, 7, 10, 100, 730, 1000, session.ticks()] {
            let [(_, a), (_, b)] = self.learned(n - 1)?;
            println!("{n} {} {}", shown(Some(&a)), shown(Some(&b)));
        }
        Ok(())
    }
}
fn learn(dir: &Path) -> Outcome<()> {
    let mut main = line();
    let first = main.commit()?.ok_or("nothing to commit")?;
    main.teach(TICKS, true)?;
    main.told("main")?;
    let mut repository = Repository::create(&dir.join("graph"), Durability::System)?;
    repository.publish("main", &first, &[])?;
    main.save_as(&mut repository, "main")?;
    for tick in [6, 7, TICKS - 1] {
        let probed = main.probe(tick, PREDICTION, &vec![(X, Some(42.0))])?;
        println!(
            "x = 42 at {tick}: {}",
            probed.split(' ').next().unwrap_or_default()
        );
    }

    // The same history once more, with the answer that was right. Only what
    // is read runs, and what comes out different is replaced.
    let mut corrected = Model::open(&mut repository, "main")?;
    (corrected.trace, corrected.examined) = (vec![], 0);
    let (session, _) = corrected.parts()?;
    when(session, Evaluation::OnDemand);
    corrected.change(WRONG_AT, &vec![(Y, Some(DATA[2].1))])?;
    let mut replaced = 1;
    for tick in WRONG_AT + 1..TICKS {
        let (session, graph) = corrected.parts()?;
        session.demand(&graph, tick - 1, [ERROR]).map_err(refused)?;
        for (id, value) in corrected.learned(tick - 1)? {
            let (session, graph) = corrected.parts()?;
            session.demand(&graph, tick, [id]).map_err(refused)?;
            if value.to_bits() != corrected.at(tick, id)?.to_bits() {
                corrected.change(tick, &vec![(id, Some(value))])?;
                replaced += 1;
            }
        }
    }
    when(corrected.parts()?.0, Evaluation::Eager);
    (corrected.trace, corrected.examined) = (vec![], 0);
    corrected.settle()?;
    println!("replaced {replaced}");
    corrected.told("corrected")?;
    repository.branch("corrected", "main")?;
    corrected.save_as(&mut repository, "corrected")?;

    let mut clean = line();
    clean.commit()?;
    clean.teach(TICKS, false)?;
    clean.told("clean")?;
    for x in [10.0, 1000.0, -20.0] {
        let tick = clean.session()?.ticks();
        // A question. Without an answer nothing is learned from it.
        let mut given = vec![(X, Some(x))];
        if tick == TICKS {
            given.extend(
                clean
                    .learned(tick - 1)?
                    .map(|(id, value)| (id, Some(value))),
            );
        }
        clean.observe(given)?;
        println!("x = {x}: {}", shown(Some(&clean.at(tick, PREDICTION)?)));
    }
    Ok(())
}
fn carry_on(dir: &Path, from: &str, to: &str, ticks: u64) -> Outcome<()> {
    let mut repository = Repository::open(&dir.join("graph"), Durability::System)?;
    let mut model = Model::open(&mut repository, from)?;
    println!(
        "{}",
        model
            .trace
            .iter()
            .filter(|(.., word)| *word == "ran")
            .count()
    );
    (model.trace, model.examined) = (vec![], 0);
    model.teach(ticks, false)?;
    model.told(to)?;
    repository.branch(to, from)?;
    model.save_as(&mut repository, to)
}
fn main() -> Outcome<()> {
    let args: Vec<_> = env::args().collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    match args[1..] {
        ["script", file] => script(file),
        ["learn", dir] => learn(Path::new(dir)),
        ["carry-on", dir, from, to, ticks] => carry_on(Path::new(dir), from, to, ticks.parse()?),
        _ => Err("see the first lines of this file".into()),
    }
}
