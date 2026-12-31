//! BENCH-017/018. Acquire references on flat lessons, freeze, then compose.
#![forbid(unsafe_code)]

use knotrail::ordered2::{commit, load, Body, EdgeDecl, Edit, Graph, Record, Store, Value};
use knotrail_learn::{qualify, replay};
use serde::Serialize;
use serde_json::{json, Value as Json};

fn hex(pin: knotrail::Pin) -> String {
    pin.iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
enum Rule {
    Slot(usize),
    Tag(usize),
}
type Model = [Option<Rule>; 7];
type Row = ([(usize, usize); 4], usize); // (tag, observed value) in slot order, then answer

// Teacher only. Cues 0/2 refer by tag, 1/3 by position. Cue 6 is an
// earlier task with the same meaning as 0. No cue number enters fits().
fn truth(seed: usize, cue: usize, rotation: usize) -> usize {
    let key = (seed + cue % 6) % 4;
    if cue & 1 == 0 {
        key
    } else {
        (key + rotation) % 4
    }
}

fn lesson(seed: usize, cue: usize) -> Vec<Row> {
    let mut rows = vec![];
    for rotation in 0..4 {
        for bit in 0..2 {
            let value = |tag: usize| 10 * cue + ((tag >> bit) & 1);
            let inputs = std::array::from_fn(|slot| {
                let tag = (slot + rotation) % 4;
                (tag, value(tag))
            });
            rows.push((inputs, value(truth(seed, cue, rotation))));
        }
    }
    if cue == 4 {
        rows.truncate(1);
    } else if cue == 5 {
        let (inputs, y) = rows[0];
        rows.push((inputs, if y == 50 { 51 } else { 50 }));
    }
    rows
}

fn fits(rows: &[Row], omitted: Option<Rule>) -> Vec<Rule> {
    (0..4)
        .map(Rule::Slot)
        .chain((0..4).map(Rule::Tag))
        .filter(|&rule| {
            Some(rule) != omitted
                && rows.iter().all(|(inputs, y)| {
                    let pair = match rule {
                        Rule::Slot(i) => inputs[i],
                        Rule::Tag(i) => *inputs.iter().find(|&&(t, _)| t == i).unwrap(),
                    };
                    pair.1 == *y
                })
        })
        .collect()
}

fn unique(rules: &[Rule]) -> Option<Rule> {
    match rules {
        [only] => Some(*only),
        _ => None,
    }
}

const ARMS: [&str; 4] = ["selective", "slot_only", "first_match", "withheld"];
fn train(seed: usize) -> ([Model; 4], Json) {
    let lessons: [_; 7] = std::array::from_fn(|cue| lesson(seed, cue));
    let prior = unique(&fits(&lessons[6], None)).unwrap();
    let consistent = lessons.each_ref().map(|rows| fits(rows, None));
    let selective = consistent.each_ref().map(|r| unique(r));
    // Independent position-only empirical risk minimizer. Prefer lower slot on ties.
    let slot_only = lessons.each_ref().map(|rows| {
        (0..4)
            .min_by_key(|&s| rows.iter().filter(|(xs, y)| xs[s].1 != *y).count())
            .map(Rule::Slot)
    });
    let first = lessons.each_ref().map(|rows| {
        let (xs, y) = rows[0];
        xs.iter()
            .find(|&&(_, v)| v == y)
            .map(|&(tag, _)| Rule::Tag(tag))
    });
    let mut withheld = [None; 7];
    withheld[6] = Some(prior);
    for cue in 0..6 {
        withheld[cue] = unique(&fits(&lessons[cue], Some(prior)));
    }
    let models = [selective, slot_only, first, withheld];
    let receipt = json!({
        "seed": seed,
        "teaching_pin": hex(knotrail::pin(&serde_json::to_vec(&lessons).unwrap())),
        "prior": prior,
        "surviving_rules": consistent,
        "models_in_arm_order": models,
    });
    (models, receipt)
}

fn body(label: &str, id: u64, arg: usize) -> Body {
    Body::new(label, id, &[("arg", Value::Uint(arg as u64))]).unwrap()
}

fn edge(owner: u64, tag: usize, target: u64) -> EdgeDecl {
    let id = owner * 10 + tag as u64;
    EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.,
        body: body("Operand", id, tag),
    }
}

fn arg(record: Record<'_>) -> usize {
    let Some(Value::Uint(v)) = record.get("arg") else {
        panic!("missing argument")
    };
    v as usize
}

type Path = Vec<(u64, u64)>; // ordered (use, target) for actual selector calls
fn execute(g: &Graph<'_>, id: u64, rules: &Model, path: &mut Path) -> Option<usize> {
    let node = g.get(id).unwrap().record;
    let a = arg(node);
    let row = g.row(id).unwrap();
    let uses = row.uses();
    match node.label {
        "Input" => Some(a),
        "Select" => {
            let chosen = match rules[a]? {
                Rule::Slot(slot) => &uses[slot],
                Rule::Tag(tag) => uses.iter().find(|u| arg(u.record) == tag)?,
            };
            path.push((chosen.id, chosen.target));
            execute(g, chosen.target, rules, path)
        }
        "Offset" => Some(a + execute(g, uses[0].target, rules, path)?),
        "Join" => Some(
            32 * execute(g, uses[0].target, rules, path)?
                + execute(g, uses[1].target, rules, path)?,
        ),
        _ => unreachable!(),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Flat,
    Nested,
    Diamond,
}

#[derive(Default)]
struct Panel {
    outputs: Vec<(String, Option<i64>)>,
    references: Vec<(String, Option<i64>)>,
    calls: usize,
    observed: Vec<(Option<usize>, Path)>,
}
impl Panel {
    fn summary(&self, base: &Self) -> Json {
        let correct = |v: &[(String, Option<i64>)]| v.iter().filter(|(_, s)| *s == Some(1)).count();
        json!({
            "cases": self.outputs.len(),
            "answered": self.outputs.iter().filter(|(_,s)| s.is_some()).count(),
            "correct_outputs": correct(&self.outputs),
            "correct_paths": correct(&self.references),
            "selector_calls": self.calls,
            "ordered_results": hex(knotrail::pin(&serde_json::to_vec(&self.observed).unwrap())),
            "outputs_vs_selective": qualify(&base.outputs, &self.outputs).unwrap(),
            "paths_vs_selective": qualify(&base.references, &self.references).unwrap(),
        })
    }
}

fn probe(
    shape: Shape,
    seed: usize,
    cue: usize,
    rotation: usize,
    models: &[Model; 4],
    panels: &mut [Panel; 4],
    pins: &mut Vec<String>,
) {
    let mut store = Store::new();
    let select = |id, c, first, shift: usize| {
        let row = (0..4)
            .map(|slot| {
                let tag = (slot + rotation + shift) % 4;
                edge(id, tag, first + tag as u64)
            })
            .collect();
        (id, body("Select", id, c), row)
    };
    let mut nodes: Vec<_> = (1..=4)
        .map(|id| (id, body("Input", id, 7), vec![]))
        .collect();
    nodes.push(select(10, cue, 1, 0));
    let left = (cue + 1) % 4;
    let right = (cue + 2) % 4;
    if shape != Shape::Flat {
        for i in 0..4 {
            let id = 11 + i as u64;
            nodes.push((id, body("Offset", id, i + 1), vec![edge(id, 0, 10)]));
        }
        nodes.push(select(20, left, 11, 1));
    }
    if shape == Shape::Diamond {
        nodes.push(select(21, right, 11, 2));
        nodes.push((
            30,
            body("Join", 30, 0),
            vec![edge(30, 0, 20), edge(30, 1, 21)],
        ));
    }
    let root = nodes.last().unwrap().0;
    let original = load(&store, [17; 32], nodes.into_iter().map(Ok))
        .unwrap()
        .admit(&mut store)
        .unwrap();
    let tag = truth(seed, cue, rotation);
    let next = (tag + 1) % 4;
    let swap = |a, b| {
        [
            Edit::ReplaceEdge(edge(10, a, 1 + b as u64)),
            Edit::ReplaceEdge(edge(10, b, 1 + a as u64)),
        ]
    };
    let pulse = |t| Edit::PutNode(1 + t as u64, body("Input", 1 + t as u64, 13));
    let mut edit = |parent, edits: &[Edit]| {
        commit(&store, &[parent], edits)
            .unwrap()
            .admit(&mut store)
            .unwrap()
    };
    let active = edit(original, &[pulse(tag)]);
    let moved = edit(original, &swap(tag, next));
    let stale = edit(moved, &[pulse(tag)]);
    let redirected = edit(moved, &[pulse(next)]);
    let sham = edit(active, &swap(next, (tag + 2) % 4));
    // Independent direct oracle. It never reads a graph or fitted rule.
    let l = truth(seed, left, rotation + 1);
    let r = truth(seed, right, rotation + 2);
    for (state, pin, source, x) in [
        ("equal", original, tag, 7),
        ("active", active, tag, 13),
        ("swap", moved, next, 7),
        ("stale", stale, next, 7),
        ("redirected", redirected, next, 13),
        ("sham", sham, tag, 13),
    ] {
        let base = (100 + tag as u64, 1 + source as u64);
        let a = (200 + l as u64, 11 + l as u64);
        let b = (210 + r as u64, 11 + r as u64);
        let (expected, route) = match shape {
            Shape::Flat => (x, vec![base]),
            Shape::Nested => (x + l + 1, vec![a, base]),
            Shape::Diamond => (32 * (x + l + 1) + x + r + 1, vec![a, base, b, base]),
        };
        let id = format!("{seed}/{cue}/{rotation}/{state}");
        pins.push(hex(pin));
        let graph = replay::reopen(&store, pins.last().unwrap()).unwrap();
        for (rules, panel) in models.iter().zip(panels.iter_mut()) {
            let mut path = vec![];
            let answer = execute(&graph, root, rules, &mut path);
            panel.calls += path.len();
            panel
                .outputs
                .push((id.clone(), answer.map(|y| i64::from(y == expected))));
            panel
                .references
                .push((id.clone(), answer.map(|_| i64::from(path == route))));
            panel.observed.push((answer, path));
        }
    }
}

fn experiment() -> Json {
    let histories: Vec<_> = (0..4).map(train).collect();
    let mut results = vec![];
    for (id, name, shape) in [
        ("BENCH-017", "flat", Shape::Flat),
        ("BENCH-018", "nested", Shape::Nested),
        ("BENCH-018", "diamond", Shape::Diamond),
    ] {
        let mut panels: [Panel; 4] = Default::default();
        let mut pins = vec![];
        for (seed, (models, _)) in histories.iter().enumerate() {
            for cue in [0, 1, 2, 3, 6] {
                if cue == 6 && shape != Shape::Flat {
                    continue;
                }
                for rotation in 0..4 {
                    probe(shape, seed, cue, rotation, models, &mut panels, &mut pins);
                }
            }
        }
        let arms = ARMS
            .into_iter()
            .zip(&panels)
            .map(|(arm, p)| (arm.to_string(), p.summary(&panels[0])))
            .collect::<serde_json::Map<_, _>>();
        results.push(json!({
            "id": id, "structure": name,
            "ordered_revisions": hex(knotrail::pin(&serde_json::to_vec(&pins).unwrap())),
            "arms": arms,
        }));
    }
    json!({
        "protocol": "selective/1", "arms": ARMS,
        "training": histories.iter().map(|(_,r)|r).collect::<Vec<_>>(),
        "panels": results,
    })
}

#[path = "selective/express.rs"]
mod express;

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [op, path] if op == "write" => return println!("{}", express::write(path.as_ref())),
        [op, path, pin] if op == "verify" => {
            return println!("{}", express::verify(path.as_ref(), pin))
        }
        [] => (),
        _ => panic!("expected no arguments, write PATH, or verify PATH PIN"),
    }
    println!("{}", serde_json::to_string_pretty(&experiment()).unwrap());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambiguity_and_contradiction_both_block_execution() {
        for seed in 0..4 {
            let (models, _) = train(seed);
            assert_eq!(fits(&lesson(seed, 4), None).len(), 4);
            assert!(fits(&lesson(seed, 5), None).is_empty());
            for cue in [4, 5] {
                let mut panels = Default::default();
                probe(Shape::Flat, seed, cue, 0, &models, &mut panels, &mut vec![]);
                assert_eq!(panels[0].observed, vec![(None, vec![]); 6]);
                assert!(panels[1].observed.iter().all(|(y, _)| y.is_some()));
            }
        }
    }

    #[test]
    fn swapping_equal_sources_moves_the_reference_before_the_value_changes() {
        let (models, _) = train(0);
        for cue in [0, 6] {
            let mut panels = Default::default();
            probe(Shape::Flat, 0, cue, 2, &models, &mut panels, &mut vec![]);
            let rows = &panels[0].observed;
            assert_eq!(rows[0], (Some(7), vec![(100, 1)]));
            assert_eq!(rows[1], (Some(13), vec![(100, 1)]));
            assert_eq!(rows[2], (Some(7), vec![(100, 2)]));
            assert_eq!(rows[3], rows[2]);
            assert_eq!(rows[4], (Some(13), vec![(100, 2)]));
            assert_eq!(rows[5], rows[1]);
            if cue == 6 {
                assert_eq!(&panels[3].observed, rows);
            } else {
                assert_eq!(panels[3].calls, 0);
            }
        }
    }

    #[test]
    fn frozen_rules_match_the_direct_oracle_on_both_unseen_structures() {
        let result = experiment();
        assert_eq!(result, experiment());
        for (i, (cases, calls, lost)) in [(480, 480, 96), (384, 768, 192), (384, 1536, 288)]
            .into_iter()
            .enumerate()
        {
            let arms = &result["panels"][i]["arms"];
            assert_eq!(arms["selective"]["correct_paths"], cases);
            assert_eq!(arms["selective"]["correct_outputs"], cases);
            assert_eq!(arms["selective"]["selector_calls"], calls);
            assert_eq!(
                arms["withheld"]["paths_vs_selective"]["lost_coverage"],
                lost
            );
        }
    }
}
