//! Discovery sees ordered training examples through a counterexample teacher.
use super::world::{catalogue, shuffle, Lesson, Maps, Program, Rule, Work};
use serde::Serialize;
use std::{cmp::Reverse, rc::Rc};

pub const CAP: usize = 48;
#[derive(Clone, Copy, Debug, Serialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Arm {
    Empty,
    Inherited,
    Shuffled,
    Unrelated,
    Exhaustive,
}
pub const ARMS: [Arm; 5] = [
    Arm::Empty,
    Arm::Inherited,
    Arm::Shuffled,
    Arm::Unrelated,
    Arm::Exhaustive,
];

#[derive(Default, Clone, Copy, Debug, Serialize, PartialEq)]
pub struct Cost {
    pub catalogue: usize,
    pub priority_scores: usize,
    pub priority_source_checks: usize,
    pub candidates: usize,
    pub teacher_queries: usize,
    pub counterexamples: usize,
    pub reports_revealed: usize,
    pub teacher_rows: usize,
    pub teacher_witness_reads: usize,
    pub cached_rows: usize,
    pub source_checks: usize,
    pub execution: Work,
}
#[derive(Serialize)]
pub struct Acquisition {
    pub cap: usize,
    pub matches: usize,
    pub first_certificate: Option<Cost>,
    pub work: Cost,
    pub counterexample_ids: Vec<usize>,
    pub winner: Option<Rule>,
    pub parent_stage: Option<usize>,
}

pub type Library = Vec<Rc<Program>>;

pub(super) fn schedule(
    rules: Vec<Rule>,
    memory: &Library,
    arm: Arm,
    seed: u64,
    work: &mut Cost,
) -> Vec<Rule> {
    if memory.is_empty() {
        return rules;
    }
    work.priority_source_checks += memory.len();
    let known = memory.iter().fold(0, |bits, p| bits | p.rule.atoms());
    let mut keys: Vec<_> = rules
        .iter()
        .map(|&r| {
            let recent = memory.iter().rposition(|p| {
                work.priority_source_checks += 1;
                p.rule == r
            });
            let linked = memory.iter().any(|p| {
                work.priority_source_checks += 1;
                Some(p.rule) == r.part()
            });
            (
                Reverse(recent),
                Reverse(linked),
                (r.atoms() & !known).count_ones(),
            )
        })
        .collect();
    if arm == Arm::Shuffled {
        shuffle(&mut keys, seed + 7919)
    }
    let mut pairs = keys.into_iter().zip(rules).collect::<Vec<_>>();
    pairs.sort_by_key(|(priority, _)| *priority);
    pairs.into_iter().map(|(_, r)| r).collect()
}

pub(super) fn compile(stage: usize, rule: Rule, memory: &Library, cost: &mut Cost) -> Program {
    let parent = memory
        .iter()
        .rev()
        .find(|p| {
            cost.source_checks += 1;
            p.rule == rule || Some(p.rule) == rule.part()
        })
        .cloned();
    Program {
        rule,
        stage,
        parent,
    }
}

pub fn discover(
    stage: usize,
    seed: u64,
    arm: Arm,
    memory: &Library,
    maps: &Maps,
    evidence: &[Lesson],
) -> (Option<Rc<Program>>, Acquisition) {
    let all = catalogue(stage, seed);
    let limit = if arm == Arm::Exhaustive {
        all.len()
    } else {
        CAP.min(all.len())
    };
    let mut work = Cost {
        catalogue: all.len(),
        priority_scores: if memory.is_empty() { 0 } else { all.len() },
        ..Cost::default()
    };
    let ordered = schedule(all, memory, arm, seed, &mut work);
    evaluate(ordered, limit, arm, maps, evidence, work, |rule, w| {
        compile(stage, rule, memory, w)
    })
}

pub(super) fn evaluate(
    ordered: Vec<Rule>,
    limit: usize,
    arm: Arm,
    maps: &Maps,
    evidence: &[Lesson],
    mut work: Cost,
    mut build: impl FnMut(Rule, &mut Cost) -> Program,
) -> (Option<Rc<Program>>, Acquisition) {
    let mut cache: Vec<usize> = vec![];
    let mut accepted = None;
    let mut first = None;
    let mut matches = 0;
    for rule in ordered.into_iter().take(limit) {
        work.candidates += 1;
        let candidate = build(rule, &mut work);
        if cache.iter().any(|&i| {
            work.cached_rows += 1;
            let row = evidence[i];
            candidate.run(maps, row.input, &mut work.execution) != row.label()
        }) {
            continue;
        }
        work.teacher_queries += 1;
        let disproof = evidence.iter().position(|&row| {
            work.teacher_rows += 1;
            work.teacher_witness_reads += row.count;
            candidate.run(maps, row.input, &mut work.execution) != row.label()
        });
        if let Some(i) = disproof {
            // Every returned example is new because cached rows were checked.
            assert!(!cache.contains(&i));
            cache.push(i);
            work.counterexamples += 1;
            work.reports_revealed += evidence[i].count;
        } else {
            matches += 1;
            if accepted.is_none() {
                first = Some(work);
                accepted = Some(Rc::new(candidate));
            }
            if arm != Arm::Exhaustive {
                break;
            }
        }
    }
    let report = Acquisition {
        cap: limit,
        matches,
        first_certificate: first,
        work,
        counterexample_ids: cache,
        winner: accepted.as_ref().map(|p| p.rule),
        parent_stage: accepted
            .as_ref()
            .and_then(|p| p.parent.as_ref())
            .map(|p| p.stage + 1),
    };
    (accepted, report)
}
