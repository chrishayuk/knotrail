//! BENCH-013. Deterministic audit by default. Timing requires an explicit arm.
#![forbid(unsafe_code)]
#[path = "cumulative/search.rs"]
mod search;
#[path = "cumulative/world.rs"]
mod world;

use knotrail_learn::qualify;
use search::{discover, Acquisition, Arm, Cost, Library, ARMS};
use serde::Serialize;
use serde_json::{json, Value};
use std::{hint::black_box, rc::Rc, time::Instant};
use world::{catalogue, Lesson, Maps, Program, Work, World, ROUTE, STAGES};

const HISTORIES: u64 = 16;
type Routes = [Option<Rc<Program>>; 6];

#[derive(Clone, Copy)]
enum Policy {
    Original(Arm),
    Fresh,
}
fn policies() -> impl Iterator<Item = Policy> {
    ARMS.into_iter()
        .map(Policy::Original)
        .chain([Policy::Fresh])
}
impl Policy {
    fn name(self) -> String {
        match self {
            Self::Original(a) => serde_json::to_value(a).unwrap().as_str().unwrap().into(),
            Self::Fresh => "fresh".into(),
        }
    }
}

// The reference implementation only exposes bounded stop or exhaustive scan.
// This sixth arm stops the original no-memory traversal on first success.
// Check every counter against exhaustive.first_certificate in tests and audit.
fn fresh(
    stage: usize,
    seed: u64,
    maps: &Maps,
    rows: &[Lesson],
) -> (Option<Rc<Program>>, Acquisition) {
    let rules = catalogue(stage, seed);
    let mut work = Cost {
        catalogue: rules.len(),
        ..Cost::default()
    };
    let mut cache = Vec::<usize>::new();
    let mut winner = None;
    for rule in rules {
        work.candidates += 1;
        let candidate = Program {
            stage,
            rule,
            parent: None,
        };
        if cache.iter().any(|&i| {
            work.cached_rows += 1;
            candidate.run(maps, rows[i].input, &mut work.execution) != rows[i].label()
        }) {
            continue;
        }
        work.teacher_queries += 1;
        let miss = rows.iter().position(|&row| {
            work.teacher_rows += 1;
            work.teacher_witness_reads += row.count;
            candidate.run(maps, row.input, &mut work.execution) != row.label()
        });
        if let Some(i) = miss {
            assert!(!cache.contains(&i));
            cache.push(i);
            work.counterexamples += 1;
            work.reports_revealed += rows[i].count;
        } else {
            winner = Some(Rc::new(candidate));
            break;
        }
    }
    let receipt = Acquisition {
        cap: work.catalogue,
        matches: usize::from(winner.is_some()),
        first_certificate: winner.is_some().then_some(work),
        work,
        counterexample_ids: cache,
        winner: winner.as_ref().map(|p| p.rule),
        parent_stage: None,
    };
    (winner, receipt)
}

fn pin(value: &impl Serialize) -> String {
    knotrail::pin(&serde_json::to_vec(value).unwrap())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[derive(Default)]
struct Assessment {
    scores: Vec<(String, Option<i64>)>,
    outputs: Vec<Option<u8>>,
    hits: usize,
    target_rows: usize,
    work: Work,
}

fn assess(world: &World, stage: usize, routes: &Routes) -> Assessment {
    let mut a = Assessment::default();
    for (i, &slot) in ROUTE.iter().take(stage + 1).enumerate() {
        for (j, (x, y)) in world.held(i).into_iter().enumerate() {
            let prediction = routes[slot]
                .as_ref()
                .map(|p| p.run(&world.maps, x, &mut a.work));
            let score = prediction.map(|v| i64::from(v == y));
            a.outputs.push(prediction);
            a.scores.push((format!("{i}/{j}"), score));
            if i == stage {
                a.target_rows += 1;
                a.hits += usize::from(score == Some(1));
            }
        }
    }
    a
}

#[derive(Default, Serialize, Debug, PartialEq)]
struct Totals {
    attempts: usize,
    certified: usize,
    candidates: usize,
    queries: usize,
    primitives: usize,
    certified_exact: usize,
    held_primitives: usize,
}

#[derive(Default)]
struct Trial {
    held_ns: u128,
    donor_ns: u128,
    target: Totals,
    donor: Totals,
    rows: Option<Vec<Value>>,
}

impl Trial {
    fn history(
        &mut self,
        seed: u64,
        policy: Policy,
        donor: Option<&Library>,
        held: bool,
    ) -> Library {
        let world = World::new(seed, donor.is_none());
        let totals = if donor.is_none() {
            &mut self.donor
        } else {
            &mut self.target
        };
        let mut routes: Routes = Default::default();
        let mut bank = Library::new();
        for (stage, &slot) in ROUTE.iter().enumerate() {
            let rows = world.teaching(stage);
            let order = seed * 100 + stage as u64;
            let (winner, receipt) = match policy {
                Policy::Fresh => fresh(stage, order, &world.maps, &rows),
                Policy::Original(arm) => {
                    let memory = match arm {
                        Arm::Empty | Arm::Exhaustive => vec![],
                        Arm::Inherited | Arm::Shuffled => bank.clone(),
                        Arm::Unrelated => donor
                            .unwrap()
                            .iter()
                            .filter(|p| p.stage < stage)
                            .cloned()
                            .collect(),
                    };
                    discover(stage, order, arm, &memory, &world.maps, &rows)
                }
            };
            let before = held.then(|| {
                let start = Instant::now();
                let a = assess(&world, stage, &routes);
                self.held_ns += start.elapsed().as_nanos();
                a
            });
            let certified = winner.is_some();
            if let Some(program) = winner {
                bank.push(program.clone());
                routes[slot] = Some(program)
            }
            let work = receipt.work;
            totals.attempts += 1;
            totals.certified += usize::from(certified);
            totals.candidates += work.candidates;
            totals.queries += work.teacher_queries;
            totals.primitives += work.execution.primitives;
            if let Some(before) = before {
                let start = Instant::now();
                let after = assess(&world, stage, &routes);
                let change =
                    qualify(&before.scores, &after.scores).expect("ordered case identities");
                let exact = after.hits == after.target_rows;
                totals.certified_exact += usize::from(certified && exact);
                totals.held_primitives += before.work.primitives + after.work.primitives;
                if let Some(records) = &mut self.rows {
                    records.push(json!({
                        "seed":seed,"donor":donor.is_none(),"stage":stage+1,"name":STAGES[stage],
                        "lesson":pin(&rows),"acquisition":receipt,
                        "outputs_before":pin(&before.outputs),"outputs_after":pin(&after.outputs),
                        "assessment_before":before.work,"assessment_after":after.work,
                        "panel_change":change,"target_hits":after.hits,"target_rows":after.target_rows,
                        "target_exact":exact,"held_pairs":after.scores.len(),
                    }));
                }
                black_box((before, after, change));
                self.held_ns += start.elapsed().as_nanos();
            }
            black_box(receipt);
        }
        black_box(routes);
        bank
    }

    fn run(policy: Policy, held: bool, audit: bool) -> Self {
        let mut trial = Self {
            rows: audit.then(Vec::new),
            ..Self::default()
        };
        for seed in 1..=HISTORIES {
            let donor = if matches!(policy, Policy::Original(Arm::Unrelated)) {
                let start = Instant::now();
                let library = trial.history(seed, Policy::Original(Arm::Inherited), None, held);
                trial.donor_ns += start.elapsed().as_nanos();
                library
            } else {
                vec![]
            };
            black_box(trial.history(seed, policy, Some(&donor), held));
        }
        trial
    }
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.is_empty() {
        let mut audit = json!({});
        for p in policies() {
            let trial = Trial::run(p, true, true);
            audit[p.name()] = json!({"target":trial.target,"donor":trial.donor,"rows":trial.rows});
        }
        println!("{audit}");
        return;
    }
    assert_eq!(args.len(), 3, "expected ARM learn|qualified BATCHES");
    let p = policies()
        .find(|p| p.name() == args[0])
        .expect("unknown policy");
    let held = match args[1].as_str() {
        "learn" => false,
        "qualified" => true,
        _ => panic!("unknown mode"),
    };
    let n: usize = args[2].parse().expect("positive batches");
    assert!((1..=10000).contains(&n));
    let start = Instant::now();
    let mut first = Trial::run(p, held, false);
    for _ in 1..n {
        let t = Trial::run(p, held, false);
        assert_eq!(t.target, first.target);
        assert_eq!(t.donor, first.donor);
        first.donor_ns += t.donor_ns;
        first.held_ns += t.held_ns;
    }
    let elapsed = start.elapsed().as_nanos();
    println!(
        "{}",
        json!({"arm":p.name(),"mode":args[1],"batches":n,"target":first.target,
        "donor":first.donor,"inner_ns":elapsed,"held_ns":first.held_ns,"donor_ns":first.donor_ns})
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_matches_exhaustive_prefix_in_every_stage() {
        let reference = Trial::run(Policy::Original(Arm::Exhaustive), true, true);
        let fresh = Trial::run(Policy::Fresh, true, true);
        assert_eq!(fresh.target.attempts, 128);
        for (f, r) in fresh.rows.unwrap().iter().zip(reference.rows.unwrap()) {
            assert_eq!(
                f["acquisition"]["work"],
                r["acquisition"]["first_certificate"]
            );
            assert_eq!(f["acquisition"]["winner"], r["acquisition"]["winner"]);
            assert_eq!(f["outputs_after"], r["outputs_after"]);
            assert_eq!(f["panel_change"], r["panel_change"]);
        }
    }
    #[test]
    fn assessment_is_observational_and_donor_is_charged_once() {
        for p in policies() {
            let full = Trial::run(p, true, false);
            let lean = Trial::run(p, false, false);
            assert_eq!(full.target.attempts, 128);
            assert_eq!(
                full.donor.attempts,
                if matches!(p, Policy::Original(Arm::Unrelated)) {
                    128
                } else {
                    0
                }
            );
            for (mut measured, training) in [(full.target, lean.target), (full.donor, lean.donor)] {
                measured.certified_exact = 0;
                measured.held_primitives = 0;
                assert_eq!(measured, training);
            }
        }
    }
}
