//! Isolated eight-step learning experiment. No files, timers or network.
#![forbid(unsafe_code)]
#[path = "cumulative/search.rs"]
mod search;
#[path = "cumulative/world.rs"]
mod world;

use knotrail_learn::{qualify, Matched};
use search::{discover, Acquisition, Arm, Library, ARMS, CAP};
use serde::Serialize;
use serde_json::{json, Value};
use std::rc::Rc;
use world::{Program, Work, World, ROUTE, STAGES};

const HISTORIES: usize = 16;
type Routes = [Option<Rc<Program>>; 6];
type Scores = Vec<(String, Option<i64>)>;

fn pin(v: &impl Serialize) -> String {
    knotrail::pin(&serde_json::to_vec(v).unwrap())
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

struct Probe {
    scores: Scores,
    perfect: Vec<bool>,
    work: Work,
    outputs: Vec<Option<u8>>,
}
fn assess(world: &World, last: usize, routes: &Routes) -> Probe {
    let mut work = Work::default();
    let mut scores = Vec::new();
    let mut perfect = Vec::new();
    let mut outputs = Vec::new();
    for (i, &slot) in ROUTE.iter().take(last + 1).enumerate() {
        let mut ok = true;
        for (j, (x, y)) in world.held(i).into_iter().enumerate() {
            let prediction = routes[slot]
                .as_ref()
                .map(|p| p.run(&world.maps, x, &mut work));
            outputs.push(prediction);
            let score = prediction.map(|v| i64::from(v == y));
            scores.push((format!("{i}/{j}"), score));
            ok &= score == Some(1);
        }
        perfect.push(ok);
    }
    Probe {
        scores,
        perfect,
        work,
        outputs,
    }
}

#[derive(Serialize)]
struct Stage {
    stage: usize,
    name: &'static str,
    active_route: usize,
    active_source: Option<usize>,
    outputs_before: String,
    outputs_after: String,
    eligibility: Vec<usize>,
    lesson: String,
    acquisition: Acquisition,
    assessment_before: Work,
    assessment_after: Work,
    target_hits: usize,
    target_rows: usize,
    target_exact: bool,
    retained: Vec<usize>,
    gained: Vec<usize>,
    lost: Vec<usize>,
    panel_change: Matched,
    #[serde(skip)]
    scores: Scores,
}

fn run(seed: u64, w: &World, arm: Arm, donor: &Library) -> (Library, Vec<Stage>) {
    let mut archive = Library::new();
    let mut routes: Routes = Default::default();
    let mut records = vec![];
    for (i, &slot) in ROUTE.iter().enumerate() {
        let evidence = w.teaching(i);
        let memory = match arm {
            Arm::Empty | Arm::Exhaustive => vec![],
            Arm::Inherited | Arm::Shuffled => archive.clone(),
            Arm::Unrelated => donor.iter().filter(|p| p.stage < i).cloned().collect(),
        };
        // No test inputs or outcomes are supplied to the discovery procedure.
        let (winner, acquisition) =
            discover(i, seed * 100 + i as u64, arm, &memory, &w.maps, &evidence);
        let before = assess(w, i, &routes);
        if let Some(p) = winner {
            archive.push(p.clone());
            routes[slot] = Some(p);
        }
        let after = assess(w, i, &routes);
        let mut retained = vec![];
        let mut gained = vec![];
        let mut lost = vec![];
        for j in 0..=i {
            match (before.perfect[j], after.perfect[j]) {
                (true, true) if j < i => retained.push(j + 1),
                (false, true) => gained.push(j + 1),
                (true, false) => lost.push(j + 1),
                _ => {}
            }
        }
        let target_rows = w.held(i).len();
        let target_hits = after
            .scores
            .iter()
            .rev()
            .take(target_rows)
            .filter(|(_, s)| *s == Some(1))
            .count();
        let panel_change = qualify(&before.scores, &after.scores).expect("identical panel order");
        records.push(Stage {
            stage: i + 1,
            name: STAGES[i],
            active_route: slot,
            active_source: routes[slot].as_ref().map(|p| p.stage + 1),
            outputs_before: pin(&before.outputs),
            outputs_after: pin(&after.outputs),
            eligibility: memory.iter().map(|p| p.stage + 1).collect(),
            lesson: pin(&evidence),
            acquisition,
            assessment_before: before.work,
            assessment_after: after.work,
            target_hits,
            target_rows,
            target_exact: after.perfect[i],
            retained,
            gained,
            lost,
            panel_change,
            scores: after.scores,
        });
    }
    (archive, records)
}

fn experiment(count: usize) -> Value {
    let mut histories = vec![];
    let mut records = vec![];
    let mut all = vec![];
    for h in 1..=count {
        let seed = h as u64;
        let world = World::new(seed, false);
        let donor = World::new(seed, true);
        let (donor_bank, donor_rows) = run(seed, &donor, Arm::Inherited, &vec![]);
        let arms: Vec<_> = ARMS
            .iter()
            .map(|&a| run(seed, &world, a, &donor_bank).1)
            .collect();
        let panels: Vec<_> = (0..8).map(|i| pin(&world.held(i))).collect();
        histories
            .push(json!({"seed":seed,"maps":pin(&world.maps),"panels":panels,"donor":donor_rows}));
        for (arm, stages) in arms.iter().enumerate() {
            for (i, row) in stages.iter().enumerate() {
                let empty = &arms[0][i];
                assert_eq!(row.lesson, empty.lesson);
                let delta = qualify(&empty.scores, &row.scores).unwrap();
                records.push(json!({"seed":seed,"arm":ARMS[arm],"stage":row,
                    "scores":pin(&row.scores),"vs_empty":delta}));
            }
        }
        all.push(arms);
    }
    let mut summary = vec![];
    for (i, &name) in STAGES.iter().enumerate() {
        for (a, &arm) in ARMS.iter().enumerate() {
            let rows: Vec<_> = all.iter().map(|history| &history[a][i]).collect();
            let total = |field: fn(&Stage) -> usize| rows.iter().map(|r| field(r)).sum::<usize>();
            let work = |field: fn(&search::Cost) -> usize| {
                rows.iter()
                    .map(|r| field(&r.acquisition.work))
                    .sum::<usize>()
            };
            let first = |field: fn(&search::Cost) -> usize| {
                rows.iter()
                    .filter_map(|r| r.acquisition.first_certificate.as_ref())
                    .map(field)
                    .sum::<usize>()
            };
            let mut paired = 0;
            let (mut own_work, mut base_work) = (0, 0);
            let (mut own_queries, mut base_queries) = (0, 0);
            for history in &all {
                let both = (
                    history[a][i].acquisition.first_certificate,
                    history[0][i].acquisition.first_certificate,
                );
                if let (Some(own), Some(base)) = both {
                    paired += 1;
                    own_work += own.candidates;
                    base_work += base.candidates;
                    own_queries += own.teacher_queries;
                    base_queries += base.teacher_queries;
                }
            }
            summary.push(json!({
              "stage":i+1,"name":name,"arm":arm,
              "certificates":total(|r|r.acquisition.winner.is_some() as usize),
              "exact":total(|r|r.target_exact as usize),
              "newly_certified_exact":total(|r|(r.target_exact && r.acquisition.winner.is_some()) as usize),
              "catalogue":work(|c|c.catalogue),
              "prior_key_checks":work(|c|c.priority_source_checks),
              "link_checks":work(|c|c.source_checks),
              "cached_rows":work(|c|c.cached_rows),
              "teacher_rows":work(|c|c.teacher_rows),
              "teacher_witness_reads":work(|c|c.teacher_witness_reads),
              "hits":total(|r|r.target_hits),"rows":total(|r|r.target_rows),
              "retained":total(|r|r.retained.len()),"gained":total(|r|r.gained.len()),"lost":total(|r|r.lost.len()),
              "both_certified_vs_empty":{"histories":paired,"candidates":[own_work,base_work],"queries":[own_queries,base_queries]},
              "first_certificate_candidates":first(|c|c.candidates),
              "first_certificate_queries":first(|c|c.teacher_queries),
              "trials":work(|c|c.candidates),"queries":work(|c|c.teacher_queries),
              "counterexamples":work(|c|c.counterexamples),"reports":work(|c|c.reports_revealed),
              "primitives":work(|c|c.execution.primitives),"prior_calls":work(|c|c.execution.calls_to_prior),
            }));
        }
    }
    json!({"protocol":"learn-bench-cumulative/1","histories":count,"bounded_candidates":CAP,"summary":summary,"fixtures":histories,"runs":records})
}

fn main() {
    println!("{}", experiment(HISTORIES));
}

#[cfg(test)]
mod tests {
    use super::*;
    use world::{catalogue, Input, Rule};
    #[test]
    fn training_and_qualification_have_separate_cases() {
        for seed in 1..=HISTORIES as u64 {
            let w = World::new(seed, false);
            for (stage, n) in [8, 64, 64, 512, 512, 512, 64, 256].into_iter().enumerate() {
                let lessons = w.teaching(stage);
                let panel = w.held(stage);
                assert!(lessons
                    .iter()
                    .all(|l| panel.iter().all(|(x, _)| *x != l.input)));
                let rules = catalogue(stage, seed);
                assert_eq!(rules.len(), n);
                // Representation check independent of which candidate was selected.
                assert!(rules.into_iter().any(|rule| {
                    let p = Program {
                        stage,
                        rule,
                        parent: None,
                    };
                    let mut work = Work::default();
                    lessons
                        .iter()
                        .all(|l| p.run(&w.maps, l.input, &mut work) == l.label())
                        && panel
                            .iter()
                            .all(|&(x, y)| p.run(&w.maps, x, &mut work) == y)
                }));
            }
            assert!(w
                .teaching(7)
                .iter()
                .all(|l| matches!(l.input, Input::Fork(..))));
            assert!(w.held(7).iter().all(|(x, _)| !matches!(x, Input::Fork(..))));
        }
    }

    #[test]
    fn a_conflicting_vote_is_real_and_order_independent() {
        let w = World::new(2, false);
        let examples = w.teaching(6);
        assert!(examples.iter().any(|e| e.votes[0] != e.label()));
        for mut row in examples {
            let y = row.label();
            assert_eq!(row.votes.iter().filter(|&&v| v == y).count(), 2);
            for _ in 0..3 {
                row.votes.rotate_left(1);
                assert_eq!(row.label(), y)
            }
        }
    }

    #[test]
    fn parent_is_executed_and_both_primitive_calls_are_charged() {
        let w = World::new(3, false);
        let prior = Rc::new(Program {
            stage: 2,
            rule: Rule::Compose(4, 7),
            parent: None,
        });
        let rule = Rule::Branch(4, 7, 1);
        let linked = Program {
            rule,
            stage: 3,
            parent: Some(prior),
        };
        let flat = Program {
            rule,
            stage: 3,
            parent: None,
        };
        let mut work = Work::default();
        for x in 0..16 {
            for flag in [true, false] {
                let input = Input::Tile(x, flag);
                assert_eq!(
                    linked.run(&w.maps, input, &mut work),
                    flat.run(&w.maps, input, &mut Work::default())
                );
            }
        }
        assert_eq!(
            work,
            Work {
                primitives: 48,
                calls_to_prior: 16
            }
        );
    }

    #[test]
    fn raw_and_exhaustive_share_the_same_search_prefix() {
        for seed in 1..=HISTORIES as u64 {
            let w = World::new(seed, false);
            let baseline = run(seed, &w, Arm::Empty, &vec![]).1;
            let reference = run(seed, &w, Arm::Exhaustive, &vec![]).1;
            for (a, b) in baseline.iter().zip(reference) {
                let (x, y) = (&a.acquisition, b.acquisition);
                assert_eq!(x.work.candidates.min(CAP), x.work.candidates);
                assert_eq!(y.work.candidates, y.work.catalogue);
                assert!(y.matches >= 1);
                if x.winner.is_some() {
                    assert_eq!(x.winner, y.winner);
                    assert_eq!(x.first_certificate, y.first_certificate);
                } else {
                    assert!(y.first_certificate.unwrap().candidates > CAP);
                    assert_eq!(a.outputs_before, a.outputs_after);
                }
            }
        }
    }

    #[test]
    fn receipts_conserve_work_and_only_active_aliases_can_regress() {
        let w = World::new(4, false);
        let donor = run(4, &World::new(4, true), Arm::Inherited, &vec![]).0;
        for arm in ARMS {
            let (_, stages) = run(4, &w, arm, &donor);
            for (i, s) in stages.into_iter().enumerate() {
                let a = &s.acquisition;
                let c = a.work;
                assert!(c.candidates <= a.cap);
                assert_eq!(c.teacher_queries, a.matches + c.counterexamples);
                assert_eq!(a.counterexample_ids.len(), c.counterexamples);
                let witnesses = if i == 6 { 3 } else { 1 };
                assert_eq!(c.teacher_witness_reads, witnesses * c.teacher_rows);
                assert_eq!(c.reports_revealed, witnesses * c.counterexamples);
                assert!(s.eligibility.iter().all(|&stage| stage <= i));
                assert!(s.lost.iter().all(|j| ROUTE[j - 1] == s.active_route));
                assert!(s
                    .acquisition
                    .parent_stage
                    .is_none_or(|id| s.eligibility.contains(&id)));
            }
        }
    }

    #[test]
    fn disproof_prevents_publication_even_after_exhaustion() {
        let w = World::new(7, false);
        let mut evidence = w.teaching(0);
        let mut contradiction = evidence[0];
        contradiction.votes[0] = (contradiction.votes[0] + 1) % 16;
        evidence.push(contradiction);
        let (winner, receipt) = discover(0, 7, Arm::Exhaustive, &vec![], &w.maps, &evidence);
        assert!(winner.is_none() && receipt.first_certificate.is_none());
        assert_eq!(receipt.work.candidates, receipt.work.catalogue);
        assert_eq!(receipt.matches, 0);
    }

    #[test]
    fn deterministic_replay_matches_every_receipt() {
        assert_eq!(experiment(2), experiment(2));
    }
}
