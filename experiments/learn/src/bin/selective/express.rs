//! BENCH-027. The training process exits before cold verification.
use super::*;
use knotrail::ordered2::{Durability, Repository, Verify};
use std::path::Path;

fn binding(seed: usize, cue: usize) -> u64 {
    100 + seed as u64 * 10 + cue as u64
}
fn reader(seed: usize, cue: usize, rotation: usize, side: usize) -> u64 {
    100_000 + binding(seed, cue) * 100 + (rotation * 2 + side) as u64
}

fn declarations() -> Vec<(u64, Body, Vec<EdgeDecl>)> {
    let mut nodes: Vec<_> = (1..=4)
        .map(|i| (i, body("Payload", i, 7), vec![]))
        .collect();
    for seed in 0..4 {
        for cue in 0..6 {
            let b = binding(seed, cue);
            let mut evidence = vec![];
            for (i, (xs, y)) in lesson(seed, cue).into_iter().enumerate() {
                let row = 1000 + b * 10 + i as u64;
                evidence.push(edge(b, i, row));
                let mut uses = vec![];
                for (slot, (tag, value)) in xs.into_iter().enumerate() {
                    let source = row * 10 + slot as u64;
                    nodes.push((source, body("Observation", source, value), vec![]));
                    uses.push(edge(row, tag, source));
                }
                nodes.push((row, body("Answer", row, y), uses));
            }
            nodes.push((b, body("Unfitted", b, 0), evidence));
            for rotation in 0..4 {
                for side in 0..2 {
                    let id = reader(seed, cue, rotation, side);
                    let mut uses = vec![edge(id, 4, b)];
                    for slot in 0..4 {
                        let tag = (slot + rotation) % 4;
                        uses.push(edge(id, tag, 1 + tag as u64));
                    }
                    nodes.push((id, body("Read", id, 0), uses));
                }
            }
        }
    }
    nodes.sort_unstable_by_key(|r| r.0);
    nodes
}

// Only training observations are visible to the fitter.
fn infer(g: &Graph<'_>, id: u64) -> (&'static str, usize) {
    let rows: Vec<Row> = g
        .row(id)
        .unwrap()
        .uses()
        .iter()
        .map(|u| {
            let args = g.row(u.target).unwrap();
            let xs = std::array::from_fn(|i| {
                let a = args.uses()[i];
                (arg(a.record), arg(g.get(a.target).unwrap().record))
            });
            (xs, arg(g.get(u.target).unwrap().record))
        })
        .collect();
    match fits(&rows, None).as_slice() {
        [Rule::Slot(i)] => ("Slot", *i),
        [Rule::Tag(i)] => ("Tag", *i),
        [] => ("Conflict", 0),
        _ => ("Ambiguous", 0),
    }
}

#[derive(Debug, PartialEq, Serialize)]
struct Trace {
    consumer: u64,
    binding: u64,
    use_id: u64,
    producer: u64,
    value: Option<usize>,
}

fn read(g: &Graph<'_>, id: u64) -> Option<Trace> {
    let row = g.row(id).unwrap();
    let (binding, operands) = row.uses().split_first().unwrap();
    let rule = g.get(binding.target).unwrap().record;
    let u = match rule.label {
        "Slot" => operands[arg(rule)],
        "Tag" => *operands
            .iter()
            .find(|a| arg(a.record) == arg(rule))
            .unwrap(),
        "Ambiguous" | "Conflict" => return None,
        _ => panic!("unfitted rule"),
    };
    // Resolve the occurrence and standing before reading its payload.
    let value = (u.record.label != "Withdrawn").then(|| arg(g.get(u.target).unwrap().record));
    Some(Trace {
        consumer: id,
        binding: binding.target,
        use_id: u.id,
        producer: u.target,
        value,
    })
}

fn cases() -> impl Iterator<Item = (usize, usize, usize)> {
    (0..4).flat_map(|s| (0..4).flat_map(move |c| (0..4).map(move |r| (s, c, r))))
}
pub fn write(path: &Path) -> String {
    let mut repo = Repository::create(path, Durability::System).unwrap();
    let mut store = Store::new();
    let lessons: Vec<_> = (0..4)
        .flat_map(|s| (0..6).map(move |c| lesson(s, c)))
        .collect();
    let source = knotrail::pin(&serde_json::to_vec(&("express/1", lessons)).unwrap());
    let input = load(&store, source, declarations().into_iter().map(Ok)).unwrap();
    repo.publish("model", &input, &[]).unwrap();
    let mut tip = input.admit(&mut store).unwrap();
    let training = replay::reopen(&store, &hex(tip)).unwrap();
    let mut fit = vec![];
    for seed in 0..4 {
        for cue in 0..6 {
            let b = binding(seed, cue);
            let (name, x) = infer(&training, b);
            fit.push(Edit::PutNode(b, body(name, b, x)));
        }
    }
    let mut mutations = vec![fit];
    for mode in ["redirect", "withdraw", "restore"] {
        let mut changes = vec![];
        for (s, c, r) in cases() {
            let id = reader(s, c, r, 0);
            let tag = truth(s, c, r);
            let other = (tag + 1) % 4;
            let mut use_ = edge(id, tag, 1 + other as u64);
            if mode == "withdraw" {
                use_.body = body("Withdrawn", use_.id, tag);
            }
            changes.push(Edit::ReplaceEdge(use_));
            if mode == "redirect" {
                changes.push(Edit::ReplaceEdge(edge(id, other, 1 + tag as u64)));
            }
        }
        mutations.push(changes);
    }
    for edits in mutations {
        let change = commit(&store, &[tip], &edits).unwrap();
        repo.publish("model", &change, &[]).unwrap();
        tip = change.admit(&mut store).unwrap();
    }
    hex(tip)
}

pub fn verify(path: &Path, expected: &str) -> Json {
    let repo = Repository::open(path, Durability::System).unwrap();
    let tip = repo.head("model").unwrap().unwrap();
    assert_eq!(hex(tip), expected, "stale reference checkpoint");
    let mut store = repo.load(Verify::Now).unwrap();
    let mut pins = vec![tip];
    for _ in 0..4 {
        let graph = replay::reopen(&store, &hex(*pins.last().unwrap())).unwrap();
        let parents = graph.parents().unwrap();
        assert_eq!(parents.len(), 1);
        pins.push(parents[0]);
    }
    pins.reverse();
    let restored = replay::reopen(&store, &hex(tip)).unwrap().state();
    assert_eq!(
        restored,
        replay::reopen(&store, &hex(pins[2])).unwrap().state()
    );
    assert_ne!(pins[2], tip);
    let mut traces = vec![];
    for (stage, &pin) in pins.iter().enumerate().skip(1) {
        for pulse in 0..=4 {
            let observed = if pulse == 0 {
                pin
            } else {
                commit(
                    &store,
                    &[pin],
                    &[Edit::PutNode(pulse, body("Payload", pulse, 12))],
                )
                .unwrap()
                .admit(&mut store)
                .unwrap()
            };
            let g = replay::reopen(&store, &hex(observed)).unwrap();
            for (s, c, r) in cases() {
                for side in 0..2 {
                    let consumer = reader(s, c, r, side);
                    let tag = truth(s, c, r);
                    let target = if side == 0 && stage >= 2 {
                        (tag + 1) % 4
                    } else {
                        tag
                    };
                    let producer = 1 + target as u64;
                    let value = if side == 0 && stage == 3 {
                        None
                    } else if producer == pulse {
                        Some(12)
                    } else {
                        Some(7)
                    };
                    let answer = read(&g, consumer).unwrap();
                    assert_eq!(
                        answer,
                        Trace {
                            consumer,
                            binding: binding(s, c),
                            use_id: consumer * 10 + tag as u64,
                            producer,
                            value
                        }
                    );
                    traces.push((stage, pulse, answer));
                }
            }
            for seed in 0..4 {
                for (cue, status) in [(4, "Ambiguous"), (5, "Conflict")] {
                    let rule = g.get(binding(seed, cue)).unwrap().record;
                    assert_eq!(rule.label, status);
                    assert_eq!(read(&g, reader(seed, cue, 0, 0)), None);
                }
            }
        }
    }
    let g = replay::reopen(&store, expected).unwrap();
    for seed in 0..4 {
        for cue in 0..6 {
            let id = binding(seed, cue);
            let rule = g.get(id).unwrap().record;
            assert_eq!((rule.label, arg(rule)), infer(&g, id));
        }
    }
    json!({"protocol":"express/1","pins":pins.into_iter().map(hex).collect::<Vec<_>>(),"traces":traces.len(),
    "withdrawn":traces.iter().filter(|r|r.2.value.is_none()).count(),
    "ordered_traces":hex(knotrail::pin(&serde_json::to_vec(&traces).unwrap()))})
}
