#![cfg(feature = "compute")]
//! Causes of a small graph that meets every rule of docs/causes.md. The fixture
//! says what went in and what came out, and scripts/check-causes.py computes
//! the same from the page and that file alone.
use knotrail::{
    compute::{
        Call, Dependence, Evolution, Evolve, Methods, Operations, Options, Session, Topic, Wait,
    },
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Record, Store, Value},
    pin, Id, Pin,
};
use std::{collections::BTreeSet, env, fmt::Write, fs, path::Path};

const OUT: &str = "KNOTRAIL_WRITE_CAUSES";
/// With numerical rules that are declared, and without.
const FIXTURES: [(Rules, &str, &str); 2] = [
    (RULES, "causes.json", include_str!("data/causes.json")),
    (
        UNDECLARED,
        "causes-undeclared.json",
        include_str!("data/causes-undeclared.json"),
    ),
];
const TICKS: u64 = 3;
const GIVEN: Id = 1;
const TWINS: [Id; 2] = [2, 3];
const SUM: Id = 4;
const ASKS: Id = 5;
const FOUND: Id = 11;
const LEARNED: Id = 20;
/// Tick, occurrence and value that takes the place of a result.
const REPLACED: (u64, Id, u64) = (1, TWINS[1], 40);
/// Labels of operations.
mod does {
    pub const ADD: &str = "Add";
    /// Waits until something is observed.
    pub const ASK: &str = "Ask";
    /// Adds under a method of its own.
    pub const FAST: &str = "Fast";
    pub const WATCH: &str = "Watch";
    /// Is found under a topic.
    pub const FOUND: &str = "Found";
    /// Adds an occurrence to the graph after the first tick.
    pub const LEARN: &str = "Learn";
}
/// Roles of uses.
mod role {
    pub const READS: &str = "Reads";
    /// Reads one tick back.
    pub const BEFORE: &str = "Before";
    /// Depends on the value alone, and goes on without one.
    pub const VALUE: &str = "Value";
    /// Goes on without a value.
    pub const MAYBE: &str = "Maybe";
    /// Is read if it has the lowest number of the candidates.
    pub const CHOICE: &str = "Choice";
}
/// Kind and key. Nothing is ever found under the second.
const TOPICS: [(&str, &[u8]); 2] = [("shelf", b"a"), ("shelf", b"\xff\0")];
const METHOD: &[u8] = b"left to right, binary64";

/// The operations, and the numerical rules that they declare.
#[derive(Clone, Copy)]
struct Rules(Option<&'static [u8]>);
const RULES: Rules = Rules(Some(b"wrapping, 64 bits"));
const UNDECLARED: Rules = Rules(None);
impl Methods for Rules {
    fn name(&self) -> Pin {
        pin(METHOD)
    }
    fn of(&self, node: &Occurrence<'_>) -> Option<Pin> {
        (node.record.label == does::FAST).then(|| pin(METHOD))
    }
}
impl Operations for Rules {
    type Value = u64;
    type Error = String;
    fn version(&self) -> Pin {
        pin(b"causes 1")
    }
    fn numerics(&self) -> Option<Pin> {
        self.0.map(pin)
    }
    fn methods(&self) -> Option<&dyn Methods> {
        Some(self)
    }
    fn identity(&self, value: &u64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == role::BEFORE).into()
    }
    fn is_candidate(&self, edge: &Outgoing<'_>) -> bool {
        edge.record.label == role::CHOICE
    }
    fn select(&self, call: &Call<'_, u64>) -> Result<Vec<Id>, String> {
        let candidates = call.inputs.iter().filter(|i| self.is_candidate(&i.edge));
        Ok(candidates.map(|i| i.edge.id).min().into_iter().collect())
    }
    fn waits(&self, call: &Call<'_, u64>) -> Result<Vec<Wait>, String> {
        let is_open = call.node.record.label == does::ASK && call.observed.is_none();
        Ok(is_open.then_some(Wait::Observation).into_iter().collect())
    }
    fn accepts_pending(&self, edge: &Outgoing<'_>) -> bool {
        [role::VALUE, role::MAYBE].contains(&edge.record.label)
    }
    fn dependence(&self, edge: &Outgoing<'_>, _: &Occurrence<'_>) -> Dependence {
        match edge.record.label {
            role::VALUE => Dependence::Value,
            _ => Dependence::History,
        }
    }
    fn topics(&self, node: &Occurrence<'_>, _: &[Outgoing<'_>]) -> Vec<Topic> {
        let is_found = node.record.label == does::FOUND;
        is_found.then(|| topic(TOPICS[0])).into_iter().collect()
    }
    fn watches(&self, node: &Occurrence<'_>) -> Vec<Topic> {
        let watches = node.record.label == does::WATCH;
        let all = TOPICS.into_iter().filter(|_| watches);
        all.map(topic).collect()
    }
    fn run(&self, call: Call<'_, u64>) -> Result<u64, String> {
        let read: u64 = call.inputs.iter().filter_map(|input| input.value()).sum();
        Ok(1 + read + call.observed.copied().unwrap_or(0))
    }
}
impl Evolve for Rules {
    fn is_editor(&self, node: &Occurrence<'_>) -> bool {
        node.record.label == does::LEARN
    }
    fn edits(&self, _: &Occurrence<'_>, count: &u64) -> Vec<Edit> {
        if *count > 1 {
            return vec![];
        }
        // It reads its own past, which begins later than that of the others.
        let uses = [(90, LEARNED, role::BEFORE), (91, GIVEN, role::READS)];
        node(LEARNED, does::FOUND, &uses).into()
    }
}
fn topic((kind, key): (&str, &[u8])) -> Topic {
    Topic::new(kind, key)
}
fn node(id: Id, label: &str, uses: &[(Id, Id, &str)]) -> [Edit; 2] {
    let declared = |(id, target, role): &(Id, Id, &str)| EdgeDecl {
        id: *id,
        target: *target,
        port: 0,
        weight: 1.0,
        body: Body::new(role, 1, &[]).unwrap(),
    };
    [
        Edit::PutNode(id, Body::new(label, 1, &[]).unwrap()),
        Edit::SetRow(id, uses.iter().map(declared).collect()),
    ]
}
/// Every type of property, given in another order than the stored one.
fn everything(label: &str) -> Body {
    let properties = [
        ("text", Value::Text("na\u{ef}ve")),
        ("yes", Value::Bool(true)),
        ("least", Value::Int(i64::MIN)),
        ("most", Value::Uint(u64::MAX)),
        ("zero", Value::Float(-0.0)),
        ("bytes", Value::Bytes(b"\0\xff")),
        ("_file", Value::Resource([7; 32], 1 << 40)),
        ("Large", Value::Int((1 << 53) + 1)),
    ];
    Body::new(label, u64::MAX, &properties).unwrap()
}
fn first() -> Vec<Edit> {
    let twins = [(10, TWINS[0]), (11, TWINS[1])];
    let twins = twins.map(|(edge, id)| node(id, does::ADD, &[(edge, GIVEN, role::READS)]));
    let mut edits = vec![node(GIVEN, does::ADD, &[])];
    edits.extend(twins);
    edits.extend([
        // The use 14 is told apart further down.
        node(
            SUM,
            does::ADD,
            &[
                (13, TWINS[0], role::READS),
                (12, TWINS[0], role::READS),
                (14, TWINS[1], role::READS),
                (15, SUM, role::BEFORE),
            ],
        ),
        node(ASKS, does::ASK, &[]),
        node(6, does::ADD, &[(16, ASKS, role::MAYBE)]),
        node(
            7,
            does::ADD,
            &[(17, ASKS, role::VALUE), (18, SUM, role::VALUE)],
        ),
        // Waits with its input, and nobody asks which candidate it takes.
        node(
            8,
            does::ADD,
            &[(19, ASKS, role::READS), (20, SUM, role::CHOICE)],
        ),
        node(
            9,
            does::FAST,
            &[(22, SUM, role::CHOICE), (21, GIVEN, role::CHOICE)],
        ),
        node(10, does::WATCH, &[(23, 7, role::READS)]),
        node(FOUND, does::FOUND, &[]),
        node(12, does::LEARN, &[(24, 12, role::BEFORE)]),
        node(13, does::ADD, &[(25, 10, role::VALUE)]),
    ]);
    let mut edits = edits.concat();
    edits.extend([
        Edit::PutNode(FOUND, everything(does::FOUND)),
        Edit::ReplaceEdge(EdgeDecl {
            id: 14,
            target: TWINS[1],
            port: u32::MAX,
            weight: -0.0,
            body: everything(role::READS),
        }),
    ]);
    edits
}
fn computed(store: &mut Store<'_>, rules: Rules) -> Evolution<Rules> {
    let base = commit(store, &[], &first()).unwrap().admit(store).unwrap();
    let base = Graph::open(store, base).unwrap();
    let mut evolution = Evolution::new(rules, &base, Options::DEFAULT).unwrap();
    let given = [
        vec![(GIVEN, 5)],
        vec![(GIVEN, 6), (ASKS, 1), (TWINS[1], 8)],
        vec![(GIVEN, 7)],
    ];
    for values in given {
        evolution.observe(store, values).unwrap();
    }
    let (tick, id, value) = REPLACED;
    evolution.intervene(store, tick, id, Some(value)).unwrap();
    evolution.withdraw(store, 2, GIVEN).unwrap();
    evolution
}

// ---- What the fixture says ----

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn quoted(pin: Option<Pin>) -> String {
    pin.map_or("null".into(), |pin| format!("\"{}\"", hex(&pin)))
}
fn list(items: impl IntoIterator<Item = String>) -> String {
    format!("[{}]", items.into_iter().collect::<Vec<_>>().join(","))
}
/// Label or role, origin and properties.
fn declared(record: &Record<'_>) -> String {
    let properties = record.properties().map(|(name, value)| {
        let (kind, text) = match value {
            Value::Bool(v) => ("bool", v.to_string()),
            Value::Int(v) => ("int", v.to_string()),
            Value::Uint(v) => ("uint", v.to_string()),
            Value::Float(v) => ("float", format!("{:016x}", v.to_bits())),
            Value::Text(v) => ("text", hex(v.as_bytes())),
            Value::Bytes(v) => ("bytes", hex(v)),
            Value::Resource(pin, len) => ("resource", format!("{} {len}", hex(&pin))),
        };
        format!(r#"["{name}","{kind}","{text}"]"#)
    });
    let (label, origin) = (record.label, record.origin);
    let properties = list(properties);
    format!(r#""label":"{label}","origin":{origin},"properties":{properties}"#)
}
fn used(edge: &Outgoing<'_>, target: &Occurrence<'_>, is_selected: bool) -> String {
    let (id, to, port) = (edge.id, edge.target, edge.port);
    let (weight, record) = (edge.weight.to_bits(), declared(&edge.record));
    let delay = RULES.delay(edge);
    let value_only = RULES.dependence(edge, target) == Dependence::Value;
    let (candidate, optional) = (RULES.is_candidate(edge), RULES.accepts_pending(edge));
    format!(
        r#"{{"id":{id},"target":{to},"weight":"{weight:016x}","port":{port},{record},"delay":{delay},"value_only":{value_only},"candidate":{candidate},"selected":{is_selected},"goes_on_without":{optional}}}"#
    )
}
fn fixture(store: &Store<'_>, session: &Session<Rules>) -> String {
    let topics = |all: Vec<Topic>| {
        let all = TOPICS.into_iter().filter(|t| all.contains(&topic(*t)));
        list(all.map(|(kind, key)| format!(r#"["{kind}","{}"]"#, hex(key))))
    };
    let mut out = format!(
        "{{\"version\":{},\"numerics\":{},\"ticks\":[",
        quoted(Some(RULES.version())),
        quoted(session.operations().numerics())
    );
    for tick in 0..session.ticks() {
        let graph = Graph::open(store, session.revision_at(tick).unwrap()).unwrap();
        out += if tick == 0 { "[" } else { ",[" };
        for (i, node) in graph.nodes().unwrap().iter().enumerate() {
            let row = graph.row(node.id).unwrap();
            let row = row.uses();
            let candidates = row.iter().filter(|edge| RULES.is_candidate(edge));
            let selected = candidates.map(|edge| edge.id).min();
            let uses = row.iter().map(|edge| {
                let target = graph.get(edge.target).unwrap();
                format!("\n   {}", used(edge, &target, selected == Some(edge.id)))
            });
            let (uses, record) = (list(uses), declared(&node.record));
            let (found, watches) = (RULES.topics(node, row), RULES.watches(node));
            let mut observed = session.observed(node.id).map(Result::unwrap);
            let observed = observed.find(|o| o.tick == tick && o.counts);
            let observed = quoted(observed.map(|o| RULES.identity(o.value())));
            let is_replaced = (tick, node.id) == (REPLACED.0, REPLACED.1);
            let replaced = quoted(is_replaced.then(|| RULES.identity(&REPLACED.2)));
            let value = session.value(tick, node.id).map(|v| RULES.identity(v));
            let (id, comma) = (node.id, if i == 0 { "" } else { "," });
            write!(
                out,
                r#"{comma}
 {{"id":{id},{record},"method":{},"topics":{},"watches":{},"observed":{observed},"replaced":{replaced},
  "identity":{},
  "cause":{},
  "provenance":{},
  "uses":{uses}}}"#,
                quoted(Methods::of(&RULES, node)),
                topics(found),
                topics(watches),
                quoted(value),
                quoted(session.cause(tick, node.id)),
                quoted(session.provenance(tick, node.id)),
            )
            .unwrap();
        }
        out += "]";
    }
    out + "]}\n"
}
#[test]
#[ignore = "writes the fixtures into the directory named by KNOTRAIL_WRITE_CAUSES"]
fn write() {
    let dir = env::var_os(OUT).unwrap();
    for (rules, name, _) in FIXTURES {
        let mut store = Store::new();
        let evolution = computed(&mut store, rules);
        let text = fixture(&store, evolution.session());
        fs::write(Path::new(&dir).join(name), text).unwrap();
    }
}
#[test]
fn causes_are_those_of_the_fixture() {
    for (rules, _, expected) in FIXTURES {
        is_as_expected(rules, expected);
    }
}
fn is_as_expected(rules: Rules, expected: &str) {
    let mut store = Store::new();
    let evolution = computed(&mut store, rules);
    let session = evolution.session();
    assert_eq!(session.ticks(), TICKS);
    let found = fixture(&store, session);
    for (found, expected) in found.lines().zip(expected.lines()) {
        assert_eq!(found, expected);
    }
    assert_eq!(found, expected);

    // The graph meets what it is meant to meet.
    let cause = |tick, id| session.cause(tick, id).unwrap();
    let provenance = |tick, id| session.provenance(tick, id).unwrap();
    assert_eq!(session.value(0, TWINS[0]), session.value(0, TWINS[1]));
    assert_ne!(cause(0, TWINS[0]), cause(0, TWINS[1]));
    assert_ne!(cause(0, 7), provenance(0, 7));
    assert_eq!(cause(0, SUM), provenance(0, SUM));
    let waiting: Vec<Id> = session.pending(0).map(|(id, _)| id).collect();
    assert_eq!(waiting, [ASKS, 8]);
    let new = Graph::open(&store, session.revision()).unwrap();
    let new: BTreeSet<Id> = new.nodes().unwrap().iter().map(|n| n.id).collect();
    assert!(new.contains(&LEARNED) && session.cause(0, LEARNED).is_none());
}
