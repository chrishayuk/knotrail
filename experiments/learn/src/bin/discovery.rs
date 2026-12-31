//! BENCH-021 to 026 and 028. The reference and indexed paths share the teacher.
#![forbid(unsafe_code)]
#[path = "discovery/index.rs"]
mod index;
#[path = "cumulative/lab.rs"]
mod lab;
#[path = "discovery/probes.rs"]
mod probes;
#[path = "discovery/promotion.rs"]
mod promotion;
#[allow(dead_code)]
#[path = "cumulative/search.rs"]
mod search;
#[allow(dead_code)]
#[path = "cumulative/world.rs"]
mod world;
use index::{Core, Dense, Index, Table};
use lab::Lab;
use search::{discover, evaluate, Acquisition, Arm, Cost, Library, CAP};
use serde::Serialize;
use serde_json::{json, Value};
use std::{hint::black_box, rc::Rc};
use world::{catalogue, Lesson, Maps, Program, Rule, Work, World};

fn grammar(k: Rule) -> usize {
    match k {
        Rule::Compose(..) => 2,
        Rule::Branch(..) => 3,
        _ => unreachable!(),
    }
}
type Trial = (Option<Rc<Program>>, Acquisition);
trait Engine: Default {
    fn add(&mut self, p: Rc<Program>);
    fn trial(&self, g: usize, s: u64, m: &Maps, rows: &[Lesson]) -> Trial;
}
#[derive(Default)]
struct Scan(Library);
impl Engine for Scan {
    fn add(&mut self, p: Rc<Program>) {
        self.0.push(p);
    }
    fn trial(&self, g: usize, s: u64, m: &Maps, rows: &[Lesson]) -> Trial {
        discover(g, s, Arm::Inherited, &self.0, m, rows)
    }
}
#[derive(Default)]
struct Fresh(Library);
impl Engine for Fresh {
    fn add(&mut self, p: Rc<Program>) {
        self.0.push(p);
    }
    fn trial(&self, g: usize, s: u64, m: &Maps, rows: &[Lesson]) -> Trial {
        let all = catalogue(g, s);
        let n = all.len();
        evaluate(
            all,
            n,
            Arm::Empty,
            m,
            rows,
            Cost {
                catalogue: n,
                ..Cost::default()
            },
            |rule, _| Program {
                rule,
                stage: g,
                parent: None,
            },
        )
    }
}
impl<T: Table> Engine for Index<T> {
    fn add(&mut self, p: Rc<Program>) {
        self.push(p)
    }
    fn trial(&self, g: usize, s: u64, m: &Maps, rows: &[Lesson]) -> Trial {
        self.search(g, s, Arm::Inherited, m, rows)
    }
}
fn update(p: &mut Option<Rc<Program>>, i: usize) {
    if let Some(p) = p {
        Rc::get_mut(p).unwrap().stage = i;
    }
}

#[derive(Default, Serialize, Debug, PartialEq)]
struct Stats {
    certificates: usize,
    trials: usize,
    queries: usize,
    primitives: usize,
}
fn batch<E: Engine>(n: usize) -> Stats {
    let mut stats = Stats::default();
    for seed in 1..=16 {
        let mut engine = E::default();
        let mut attempt = |i, g, s, m: &Maps, rows: &[Lesson]| {
            let (mut p, a) = engine.trial(g, s, m, rows);
            stats.trials += a.work.candidates;
            stats.queries += a.work.teacher_queries;
            stats.primitives += a.work.execution.primitives;
            update(&mut p, i);
            if let Some(p) = p {
                engine.add(p);
                stats.certificates += 1;
            }
            black_box(a);
        };
        if n <= 8 {
            let w = World::new(seed, false);
            for i in 0..n {
                attempt(i, i, seed * 100 + i as u64, &w.maps, &w.teaching(i));
            }
        } else {
            let lab = Lab::new(seed);
            for (i, k) in lab.schedule(false).into_iter().take(n).enumerate() {
                attempt(
                    i,
                    grammar(k),
                    seed * 10000 + i as u64,
                    &lab.maps,
                    &lab.panel(k, false),
                );
            }
        }
        black_box(engine);
    }
    stats
}

fn normalized(mut c: Cost) -> Cost {
    c.priority_scores = 0;
    c.priority_source_checks = 0;
    c.source_checks = 0;
    c
}

fn verify<T: Table>(
    index: &Index<T>,
    g: usize,
    s: u64,
    arm: Arm,
    m: &Maps,
    lesson: &[Lesson],
    held: &[(world::Input, u8)],
) -> Trial {
    let all = catalogue(g, s);
    let reference = search::schedule(all.clone(), &index.bank, arm, s, &mut Cost::default());
    assert_eq!(index.order(all.clone(), arm, s, all.len()), reference);
    let cap = CAP.min(all.len());
    assert_eq!(index.order(all, arm, s, cap), reference[..cap]);
    for r in reference {
        let original = search::compile(g, r, &index.bank, &mut Cost::default());
        assert_eq!(
            original.parent.map(|p| p.stage),
            index.build(r, g).parent.map(|p| p.stage)
        );
    }
    let (expected, b) = discover(g, s, arm, &index.bank, m, lesson);
    let (p, a) = index.search(g, s, arm, m, lesson);
    assert_eq!(
        (a.cap, a.matches, a.winner, a.parent_stage),
        (b.cap, b.matches, b.winner, b.parent_stage)
    );
    assert_eq!(normalized(a.work), normalized(b.work));
    assert_eq!(
        a.first_certificate.map(normalized),
        b.first_certificate.map(normalized)
    );
    assert_eq!(a.counterexample_ids, b.counterexample_ids);
    let output = |p: &Rc<Program>| {
        let mut w = Work::default();
        let ys = held
            .iter()
            .map(|(x, _)| p.run(m, *x, &mut w))
            .collect::<Vec<_>>();
        (ys, w)
    };
    assert_eq!(p.as_ref().map(output), expected.as_ref().map(output));
    (p, a)
}

fn audit<T: Table>() -> Value {
    let mut count = 0;
    let mut entries = 0;
    let mut outcomes = vec![];
    for seed in 1..=32 {
        let lab = Lab::new(seed);
        let w = World::new(seed, false);
        for arm in [Arm::Inherited, Arm::Shuffled] {
            for canonical in [true, false] {
                let mut hist = Index::<T>::default();
                let tasks = lab.schedule(false);
                let mut exact = 0;
                for (i, k) in tasks
                    .into_iter()
                    .enumerate()
                    .take(if canonical { 8 } else { 100 })
                {
                    let (g, s, m, lesson, held) = if canonical {
                        (i, seed * 100 + i as u64, &w.maps, w.teaching(i), w.held(i))
                    } else {
                        (
                            grammar(k),
                            seed * 10000 + i as u64,
                            &lab.maps,
                            lab.panel(k, false),
                            lab.panel(k, true)
                                .iter()
                                .map(|r| (r.input, r.label()))
                                .collect(),
                        )
                    };
                    let (mut p, a) = verify(&hist, g, s, arm, m, &lesson, &held);
                    count += 1;
                    entries += a.work.catalogue;
                    update(&mut p, i);
                    if let Some(p) = p {
                        exact += usize::from(
                            held.iter()
                                .all(|(x, y)| p.run(m, *x, &mut Work::default()) == *y),
                        );
                        hist.push(p);
                    }
                }
                outcomes.push(exact);
            }
        }
    }
    json!({"schedules":count,"rules":entries,"held_exact_by_seed":outcomes.chunks(4).collect::<Vec<_>>()})
}
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("time") => {
            let f = match args[1].as_str() {
                "scan" => batch::<Scan>,
                "core" => batch::<Index<Core>>,
                "dense" => batch::<Index<Dense>>,
                "fresh" => batch::<Fresh>,
                _ => panic!(),
            };
            let stages = args[2].parse().unwrap();
            let reps: usize = args[3].parse().unwrap();
            let mut answer = Stats::default();
            for _ in 0..reps {
                answer = black_box(f(black_box(stages)));
            }
            println!("{}", serde_json::to_string(&answer).unwrap());
        }
        Some("context") => println!("{}", promotion::context(&args[1])),
        Some("paired") => println!("{}", promotion::followup()),
        Some("promotion") => println!("{}", promotion::report()),
        Some("audit") => {
            let report = audit::<Dense>();
            assert_eq!(report, audit::<Core>());
            println!("{report}");
        }
        _ => panic!("expected audit, time, paired, promotion or context"),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn newer_component_beats_older_exact_then_duplicate_wins() {
        let mut index = Index::<Core>::default();
        let r = Rule::Branch(1, 2, 3);
        for (stage, rule) in [r, Rule::Compose(1, 2), r].into_iter().enumerate() {
            index.push(Rc::new(Program {
                stage,
                rule,
                parent: None,
            }));
            assert_eq!(index.build(r, 4).parent.unwrap().stage, stage);
            let all = catalogue(3, 2);
            assert_eq!(
                index.order(all.clone(), Arm::Inherited, 2, CAP),
                search::schedule(all, &index.bank, Arm::Inherited, 2, &mut Cost::default())[..CAP]
            );
        }
    }
    #[test]
    fn eight_stage_economics() {
        let a = batch::<Scan>(8);
        assert_eq!((a.trials, a.certificates), (771, 128));
        assert_eq!(batch::<Index<Core>>(8), a);
        assert_eq!(batch::<Index<Dense>>(8), a);
        assert_eq!(batch::<Fresh>(8).trials, 15953);
    }
}
