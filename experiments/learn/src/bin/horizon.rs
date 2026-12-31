//! Long and counterfactual histories, using the frozen cumulative search.
#![forbid(unsafe_code)]
#[path = "cumulative/search.rs"]
mod search;
#[allow(dead_code)]
#[path = "cumulative/world.rs"]
mod world;

use knotrail_learn::qualify;
use search::{discover, Arm, Cost, Library};
use serde::Serialize;
use serde_json::{json, Value};
use std::rc::Rc;
use world::{catalogue, shuffle, Input, Lesson, Maps, Program, Rule, Work, World};

const SEEDS: u64 = 16;
type Key = Rule;
type Panel = Vec<(String, Option<i64>)>;

struct Lab {
    seed: u64,
    maps: Maps,
    ids: [u8; 8],
    colours: [u8; 16],
}

#[derive(Serialize)]
struct Attempt {
    trials: Cost,
    acquired: Option<Rule>,
    held_exact: bool,
    held_work: Work,
    source: Option<usize>,
    lesson: String,
}
fn digest(x: &impl Serialize) -> String {
    knotrail::pin(&serde_json::to_vec(x).unwrap())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl Lab {
    fn new(seed: u64) -> Self {
        let mut ids = std::array::from_fn(|i| i as u8);
        let mut colours = std::array::from_fn(|i| i as u8);
        shuffle(&mut ids, seed * 1000 + 701);
        shuffle(&mut colours, seed * 1000 + 702);
        Self {
            seed,
            ids,
            colours,
            maps: World::new(seed, false).maps,
        }
    }

    // Target formulas are independent of the program interpreter.
    fn panel(&self, key: Key, held: bool) -> Vec<Lesson> {
        let apply = |id: u8, x: u8| self.maps[id as usize][x as usize];
        let start = if held { 8 } else { 0 };
        self.colours[start..start + 8]
            .iter()
            .flat_map(|&x| {
                [false, true].map(|flag| {
                    let y = match key {
                        Rule::Compose(a, b) => apply(b, apply(a, x)),
                        Rule::Branch(a, b, c) => {
                            if flag {
                                apply(c, x)
                            } else {
                                apply(b, apply(a, x))
                            }
                        }
                        Rule::Select(a, b) => apply(if flag { b } else { a }, x),
                        _ => unreachable!(),
                    };
                    Lesson {
                        input: Input::Tile(x, flag),
                        votes: [y; 3],
                        count: 1,
                    }
                })
            })
            .collect()
    }

    fn hits(&self, key: Key, p: Option<&Program>, work: &mut Work) -> usize {
        self.panel(key, true)
            .iter()
            .filter(|l| p.is_some_and(|f| f.run(&self.maps, l.input, work) == l.label()))
            .count()
    }

    fn attempt(
        &self,
        index: usize,
        key: Key,
        arm: Arm,
        bank: &Library,
    ) -> (Option<Rc<Program>>, Attempt) {
        let family = match key {
            Rule::Select(..) => 1,
            Rule::Compose(..) => 2,
            Rule::Branch(..) => 3,
            _ => unreachable!(),
        };
        let lesson = self.panel(key, false);
        let (mut p, a) = discover(
            family,
            self.seed * 10000 + index as u64,
            arm,
            bank,
            &self.maps,
            &lesson,
        );
        // The original eight-stage API uses its stage index to choose the grammar.
        // Give a new certificate its actual history index before any later reuse.
        if let Some(ref mut owned) = p {
            Rc::get_mut(owned).unwrap().stage = index;
        }
        let mut held_work = Work::default();
        let held_exact = self.hits(key, p.as_deref(), &mut held_work) == 16;
        (
            p,
            Attempt {
                trials: a.work,
                acquired: a.winner,
                held_exact,
                held_work,
                source: a.parent_stage,
                lesson: digest(&lesson),
            },
        )
    }

    fn schedule(&self, donor: bool) -> Vec<Key> {
        let offset = if donor { 4 } else { 0 };
        let family = &self.ids[offset..offset + 4];
        let mut pairs = vec![];
        for &a in family {
            for &b in family {
                if a != b {
                    pairs.push((a, b));
                }
            }
        }
        shuffle(&mut pairs, self.seed * 1000 + 703);
        let mut out = vec![];
        for (i, &(a, b)) in pairs.iter().take(10).enumerate() {
            let mut third = self.ids;
            shuffle(&mut third, self.seed * 1000 + 704 + i as u64);
            out.push(Rule::Compose(a, b));
            for c in third {
                out.push(Rule::Branch(a, b, c));
            }
            out.push(Rule::Branch(a, b, third[0]));
        }
        out
    }

    fn trajectory(
        &self,
        keys: &[Key],
        arm: Arm,
        recent: bool,
        donor: &Library,
    ) -> (Library, Value) {
        let mut bank = Library::new();
        let mut deployed: Vec<(Key, Rc<Program>)> = vec![];
        let mut steps = vec![];
        let mut audit = Work::default();
        let mut active = None;
        let mut before = Panel::new();
        let mut after = Panel::new();
        for (i, &key) in keys.iter().enumerate() {
            let eligible: Library = match arm {
                Arm::Unrelated => donor.iter().filter(|p| p.stage < i).cloned().collect(),
                Arm::Empty | Arm::Exhaustive => vec![],
                _ if recent => bank[bank.len().saturating_sub(16)..].to_vec(),
                _ => bank.clone(),
            };
            let (next, trial) = self.attempt(i, key, arm, &eligible);
            let previous = active.clone();
            if let Some(p) = next {
                deployed.retain(|(k, _)| *k != key);
                deployed.push((key, p.clone()));
                bank.push(p.clone());
                active = Some(p);
            }
            if i > 0 {
                let prior_key = keys[i - 1];
                for (panel, program) in [
                    (&mut before, previous.as_deref()),
                    (&mut after, active.as_deref()),
                ] {
                    let score = program.map(|p| self.hits(prior_key, Some(p), &mut audit) as i64);
                    panel.push((i.to_string(), score));
                }
            }
            let hits = self.hits(key, active.as_deref(), &mut audit);
            steps.push(json!({"stage":i+1,"eligible":eligible.len(),"search":trial,
                "active_hits":hits,"active_stage":active.as_ref().map(|p|p.stage+1)}));
        }
        let mut shared = Panel::new();
        let mut keyed = Panel::new();
        for (i, &key) in keys.iter().enumerate().filter(|(i, _)| i % 10 != 9) {
            let retrieved = deployed
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, p)| p.as_ref());
            for (panel, p) in [(&mut shared, active.as_deref()), (&mut keyed, retrieved)] {
                let score = p.map(|v| self.hits(key, Some(v), &mut audit) as i64);
                panel.push((i.to_string(), score));
            }
        }
        let exact = |p: &Panel| p.iter().filter(|(_, x)| *x == Some(16)).count();
        let outcome = json!({"arm":if recent {json!("recent")} else {json!(arm)},
            "previous_task":qualify(&before,&after).unwrap(),"previous_exact_before":exact(&before),
            "previous_exact_after":exact(&after),"shared_exact":exact(&shared),"keyed_exact":exact(&keyed),
            "keyed_minus_shared":qualify(&shared,&keyed).unwrap(),"audit":audit,"steps":steps});
        (bank, outcome)
    }
}

fn controls(lab: &Lab) -> Value {
    let [a, b, c, d, e, ..] = lab.ids;
    let target = Rule::Branch(a, b, c);
    // Prepare actual successful prior fits. No intended rule is inserted by hand.
    let mut setup = vec![];
    let mut acquire = |key: Key| {
        let (p, r) = lab.attempt(setup.len(), key, Arm::Exhaustive, &vec![]);
        assert!(r.held_exact && r.acquired == Some(key));
        setup.push(r);
        p.unwrap()
    };
    let base = acquire(Rule::Compose(a, b));
    let old = acquire(target);
    let neutral: Library = catalogue(1, lab.seed + 801)
        .into_iter()
        .take(48)
        .map(&mut acquire)
        .collect();
    let other: Library = catalogue(3, lab.seed + 802)
        .into_iter()
        .filter(|k| *k != target)
        .take(80)
        .map(&mut acquire)
        .collect();
    let at = |key, arm, bank: &Library| lab.attempt(200, key, arm, bank).1;
    let inherited = |b: &Library| at(target, Arm::Inherited, b);
    let mut wrong = vec![];
    for n in (0..=48).step_by(8) {
        let mut bank = vec![base.clone()];
        bank.extend_from_slice(&neutral[n..]);
        bank.extend_from_slice(&other[..n]);
        wrong.push(json!({"misleading":n,"search":inherited(&bank)}));
    }
    let changed: Vec<_> = [target, Rule::Branch(a, d, c), Rule::Branch(d, e, c)]
        .into_iter()
        .enumerate()
        .map(|(n, key)| {
            json!({
                "changed":n,"inherited":at(key,Arm::Inherited,&vec![base.clone()]),
                "empty":at(key,Arm::Empty,&vec![]),"exhaustive":at(key,Arm::Exhaustive,&vec![])
            })
        })
        .collect();
    let mut delayed = vec![];
    for n in [1, 8, 24, 48, 80] {
        let mut library = vec![old.clone()];
        library.extend_from_slice(&other[..n]);
        let full = inherited(&library);
        let recent = inherited(&library[library.len().saturating_sub(16)..].to_vec());
        let direct = lab.hits(target, Some(&library[0]), &mut Work::default());
        library.rotate_left(1);
        delayed.push(
            json!({"gap":n,"direct_hits":direct,"full":full,"recent":recent,
            "promoted":inherited(&library),"empty":at(target,Arm::Empty,&vec![])}),
        );
    }
    json!({"seed":lab.seed,"setup":setup,"misleading":wrong,"changed":changed,"delayed":delayed})
}

fn sample(seed: u64) -> Value {
    let lab = Lab::new(seed);
    let goals = lab.schedule(false);
    let (donor, donor_run) = lab.trajectory(&lab.schedule(true), Arm::Inherited, false, &vec![]);
    let mut arms: Vec<_> = search::ARMS
        .into_iter()
        .map(|arm| lab.trajectory(&goals, arm, false, &donor).1)
        .collect();
    arms.push(lab.trajectory(&goals, Arm::Inherited, true, &donor).1);
    json!({"seed":seed,"goals":goals,"maps":digest(&lab.maps),"arms":arms,
        "donor":donor_run,"controls":controls(&lab)})
}
// Conditional comparisons never update the next stage's discovery bank.
fn forks(seed: u64) -> Value {
    let lab = Lab::new(seed);
    let mut bank = Library::new();
    let mut rows = vec![];
    for (i, &key) in lab.schedule(false).iter().enumerate() {
        let (new, full) = lab.attempt(i, key, Arm::Inherited, &bank);
        let recent = bank[bank.len().saturating_sub(16)..].to_vec();
        let mut positions: Vec<_> = (0..bank.len()).collect();
        shuffle(&mut positions, seed * 10_000 + 500 + i as u64);
        positions.truncate(16);
        positions.sort_unstable();
        let sampled = positions.iter().map(|&j| bank[j].clone()).collect();
        let mut exact_offers = vec![];
        for p in &bank {
            if std::mem::discriminant(&p.rule) == std::mem::discriminant(&key)
                && !exact_offers.contains(&p.rule)
            {
                exact_offers.push(p.rule);
            }
        }
        let alternative = |lib: &Library| lab.attempt(i, key, Arm::Inherited, lib).1;
        let row = json!({"stage":i+1,"distinct_prior":exact_offers.len(),"seen":exact_offers.contains(&key),
            "sample_indices":positions,"full":full,"recent":alternative(&recent),
            "sampled":alternative(&sampled),"fresh":lab.attempt(i,key,Arm::Empty,&vec![]).1});
        rows.push(row);
        if let Some(p) = new {
            bank.push(p);
        }
    }
    json!({"seed":seed,"cases":rows})
}

fn main() {
    let confirm = match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => false,
        [arg] if arg == "confirm" => true,
        _ => panic!("usage: horizon [confirm]"),
    };
    let start = if confirm { SEEDS + 1 } else { 1 };
    let records: Vec<_> = (start..start + SEEDS).map(sample).collect();
    let mut report = json!({"protocol":"horizon/1","histories":records});
    if confirm {
        let checks: Vec<_> = (start..start + SEEDS).map(forks).collect();
        for (h, f) in report["histories"].as_array().unwrap().iter().zip(&checks) {
            let inherited = h["arms"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["arm"] == "inherited")
                .unwrap();
            for i in 0..100 {
                assert_eq!(inherited["steps"][i]["search"], f["cases"][i]["full"]);
            }
        }
        report["forks"] = json!(checks);
    }
    println!("{report}");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tasks_are_distinct_except_for_declared_repeats() {
        for seed in 1..=2 * SEEDS {
            let lab = Lab::new(seed);
            let keys = lab.schedule(false);
            let donor = lab.schedule(true);
            assert_eq!(keys.len(), 100);
            for (i, &key) in keys.iter().enumerate() {
                assert!(!donor.contains(&key));
                if i % 10 == 9 {
                    assert_eq!(keys[i - 8], key);
                } else {
                    assert!(!keys[..i].contains(&key));
                }
                let teaching = lab.panel(key, false);
                let held = lab.panel(key, true);
                assert_eq!((teaching.len(), held.len()), (16, 16));
                let p = Program {
                    rule: key,
                    stage: i,
                    parent: None,
                };
                for r in &held {
                    assert!(!teaching.iter().any(|l| l.input == r.input));
                    assert_eq!(p.run(&lab.maps, r.input, &mut Work::default()), r.label());
                }
            }
        }
    }
    #[test]
    fn only_prior_successes_are_eligible_and_failed_search_preserves_execution() {
        let h = sample(1);
        let donor = h["donor"]["steps"].as_array().unwrap();
        let arms = h["arms"].as_array().unwrap();
        for a in arms {
            let mut active = Value::Null;
            let mut earlier = 0usize;
            for (i, step) in a["steps"].as_array().unwrap().iter().enumerate() {
                let expected = match a["arm"].as_str().unwrap() {
                    "empty" | "exhaustive" => 0,
                    "recent" => earlier.min(16),
                    "unrelated" => donor[..i]
                        .iter()
                        .filter(|d| !d["search"]["acquired"].is_null())
                        .count(),
                    _ => earlier,
                };
                assert_eq!(step["eligible"], expected);
                let s = &step["search"];
                assert_eq!(s["lesson"], arms[0]["steps"][i]["search"]["lesson"]);
                if let Some(index) = s["source"].as_u64() {
                    assert!((1..=i as u64).contains(&index));
                }
                if s["acquired"].is_null() {
                    assert!(!s["held_exact"].as_bool().unwrap());
                } else {
                    active = json!(i + 1);
                    earlier += 1;
                }
                assert_eq!(step["active_stage"], active);
                let work = &s["trials"];
                let n = work["candidates"].as_u64().unwrap();
                if a["arm"] == "exhaustive" {
                    assert_eq!(work["catalogue"], n);
                } else {
                    assert!(n <= search::CAP as u64);
                }
            }
        }
    }
    #[test]
    fn paired_controls_preserve_lessons_and_do_not_mutate_the_bank() {
        let lab = Lab::new(SEEDS + 1);
        let base = lab
            .trajectory(&lab.schedule(false), Arm::Inherited, false, &vec![])
            .1;
        let f = forks(SEEDS + 1);
        for (i, row) in f["cases"].as_array().unwrap().iter().enumerate() {
            assert_eq!(row["full"], base["steps"][i]["search"]);
            for arm in ["recent", "sampled", "fresh"] {
                assert_eq!(row["full"]["lesson"], row[arm]["lesson"]);
            }
            if i <= 16 {
                assert_eq!(row["full"], row["recent"]);
                assert_eq!(row["recent"], row["sampled"]);
            }
        }
    }
}
