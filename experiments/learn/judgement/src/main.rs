mod native;
mod policy;
#[allow(dead_code)]
#[path = "../../invent-control/src/search.rs"]
mod search;
#[allow(dead_code)]
#[path = "../../invent-control/src/simulator.rs"]
mod simulator;
use learn_invent_control::*;
use policy::*;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    io::{self, BufRead},
    path::Path,
};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Episode {
    fit: Banks,
    review: Banks,
    more: Banks,
    check: Banks,
    outcome: Banks,
}
impl Episode {
    fn verify(&self) {
        for (bank, n) in [
            (&self.fit, 128),
            (&self.review, 128),
            (&self.more, 512),
            (&self.check, 512),
            (&self.outcome, 512),
        ] {
            assert!(bank.iter().all(|b| b.len() == n));
        }
    }
}
#[derive(Default, Clone, Copy, Debug, Serialize, PartialEq)]
struct ResultCard {
    pay: i64,
    effective: i64,
    harm: i64,
    grants: i64,
    bill: i64,
    assessment: i64,
}
impl ResultCard {
    fn credit(&mut self, d: &Decision, held: Option<Pair>, cost: Bill) {
        self.bill += d.bill.milli();
        self.assessment += cost.milli();
        self.pay -= d.bill.milli();
        if let Some(y) = held {
            self.grants += 1;
            self.effective += i64::from(y.effect > 0);
            self.harm += i64::from(!y.tolerates(0));
            self.pay += if gate(y, d.bill) {
                y.forecast()
            } else {
                -y.forecast().abs()
            };
        }
    }
}
// The higher-level contract is fixed outside the evidence strategy.
fn replace(a: ResultCard, b: ResultCard) -> bool {
    b.pay > a.pay && b.effective >= a.effective && b.harm <= a.harm
}
fn winner(xs: &[ResultCard]) -> usize {
    (0..xs.len()).min_by_key(|&i| (-xs[i].pay, i)).unwrap()
}
fn source() -> Policy {
    let v: serde_json::Value =
        serde_json::from_str(include_str!("../../invent-control/original.json")).unwrap();
    serde_json::from_value(v["policy"].clone()).unwrap()
}
fn next(lines: &mut impl Iterator<Item = io::Result<String>>) -> R<Episode> {
    let x: Episode = serde_json::from_str(&lines.next().ok_or("insufficient evidence")??)?;
    x.verify();
    Ok(x)
}
fn run(ep: &Episode, options: &[Rule], stats: &mut [ResultCard]) -> R<serde_json::Value> {
    let p = source();
    let (choices, bad) = search::candidates(p);
    let mut start = Bill {
        edits: (choices.len() + bad) as i64,
        ..Default::default()
    };
    let fit = survey(p, &choices, &ep.fit, &mut start);
    let session = Session {
        base: p,
        choices: &choices,
        fit: &fit,
        start,
        review: &ep.review,
        more: &ep.more,
    };
    let mut results = vec![];
    for (&rule, card) in options.iter().zip(stats) {
        let d = session.decide(rule, &ep.check);
        let mut cost = Bill::default();
        let observed = if d.granted {
            Some(compare(
                p,
                choices[d.choice.unwrap()],
                &ep.outcome,
                &mut cost,
            ))
        } else {
            None
        };
        card.credit(&d, observed, cost);
        results.push(json!({"search":start,"decision":d,"realised":observed,"study_only":cost}));
    }
    Ok(json!(results))
}
fn main() -> R<()> {
    let a: Vec<_> = std::env::args().collect();
    let db = Path::new(&a[2]);
    let mut lines = io::stdin().lock().lines();
    match a[1].as_str() {
        "fit" => {
            let rules = rules();
            let mut phases = vec![];
            let mut records = vec![];
            for _ in 0..2 {
                let mut totals = vec![ResultCard::default(); rules.len()];
                for _ in 0..16 {
                    records.push(run(&next(&mut lines)?, &rules, &mut totals)?);
                }
                phases.push(totals);
            }
            let ids = [winner(&phases[0]), winner(&phases[1])];
            let mut check = [ResultCard::default(); 2];
            let mut meta = vec![];
            for _ in 0..16 {
                meta.push(run(&next(&mut lines)?, &ids.map(|i| rules[i]), &mut check)?);
            }
            let approved = replace(check[0], check[1]);
            let pins = native::write(db, &rules, &phases, ids, check, approved)?;
            println!(
                "{}",
                json!({"rules":rules,"phases":phases,"ids":ids,"meta":check,"approved":approved,"pins":pins,"fit_trace":records,"meta_trace":meta})
            );
        }
        "test" => {
            let (mut options, mut labels) = native::read(db, &a[3])?;
            for (label, rule) in [
                (
                    "strict",
                    Rule {
                        band: 0,
                        width: 1,
                        buy: 0,
                    },
                ),
                (
                    "net",
                    Rule {
                        band: 3,
                        width: 1,
                        buy: 0,
                    },
                ),
                (
                    "full",
                    Rule {
                        band: 3,
                        width: 4,
                        buy: 2,
                    },
                ),
                (
                    "adaptive",
                    Rule {
                        band: 2,
                        width: 4,
                        buy: 1,
                    },
                ),
            ] {
                options.push(rule);
                labels.push(label.into())
            }
            let mut totals = vec![ResultCard::default(); options.len()];
            let mut tests = vec![];
            for _ in 0..a[4].parse::<usize>()? {
                tests.push(run(&next(&mut lines)?, &options, &mut totals)?)
            }
            println!(
                "{}",
                json!({"labels":labels,"rules":options,"scores":totals,"runs":tests})
            );
        }
        "offers" => {
            let (rules, _) = native::read(db, &a[3])?;
            for line in lines.by_ref() {
                let fit: Vec<Pair> = serde_json::from_str(&line?)?;
                if fit.is_empty() || fit.len() > 10000 {
                    return Err("candidate count".into());
                }
                for p in &fit {
                    if p.n != fit[0].n
                        || !(1..=1000000).contains(&p.n)
                        || p.effect.unsigned_abs() > p.n as u64
                        || p.delta.unsigned_abs() > 1_000_000_000
                        || p.protected.iter().zip(p.discordant).any(|(v, d)| {
                            d < 0 || d > p.n || v.unsigned_abs() > d as u64 || (d - v) % 2 != 0
                        })
                    {
                        return Err("invalid pairs".into());
                    }
                }
                println!(
                    "{}",
                    json!({"screen":rules[2].shortlist(&fit),"purchase_if_reviewed":fit.iter().map(|p|rules[2].purchase(*p)).collect::<Vec<_>>()})
                );
            }
        }
        "panel" => {
            let ep = next(&mut lines)?;
            let p = source();
            let (ps, _) = search::candidates(p);
            let mut cost = Bill::default();
            let small = survey(p, &ps, &ep.fit, &mut cost);
            let mut large = small.clone();
            for (x, y) in large.iter_mut().zip(survey(p, &ps, &ep.more, &mut cost)) {
                x.merge(y)
            }
            println!(
                "{}",
                json!({"policies":ps,"small":small,"large":large,"work":cost})
            );
        }
        _ => return Err("mode".into()),
    }
    assert!(lines.next().is_none());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn evidence() -> Pair {
        Pair {
            n: 128,
            delta: 50,
            effect: 5,
            ..Default::default()
        }
    }
    #[test]
    fn objectives_independent() {
        let p = evidence();
        assert!(gate(p, Bill::default()));
        assert!(!gate(Pair { effect: 0, ..p }, Bill::default()));
        assert!(!gate(
            Pair {
                protected: [0, 0, 0, -1],
                ..p
            },
            Bill::default()
        ));
        assert!(!gate(
            p,
            Bill {
                audits: 100000,
                ..Default::default()
            }
        ));
    }
    #[test]
    fn permissive_review_never_overrides_gate() {
        let p = Pair {
            protected: [-1, 0, 0, 0],
            discordant: [3, 0, 0, 0],
            ..evidence()
        };
        assert!(rules()[5].purchase(p));
        assert!(p.tolerates(1));
        assert!(!gate(p, Bill::default()));
    }
    #[test]
    fn more_evidence_can_change_both_directions() {
        let mut p = evidence();
        let q = Pair {
            protected: [-1, 0, 0, 0],
            discordant: [3, 0, 0, 0],
            ..p
        };
        p.merge(q);
        assert!(!gate(p, Bill::default()));
        p.merge(Pair {
            protected: [1, 0, 0, 0],
            ..q
        });
        assert!(gate(p, Bill::default()));
    }
    #[test]
    fn meta_contract_has_a_veto() {
        let a = ResultCard {
            effective: 2,
            ..Default::default()
        };
        assert!(!replace(a, a));
        assert!(!replace(
            a,
            ResultCard {
                pay: 10,
                harm: 1,
                ..a
            }
        ));
        assert!(!replace(
            a,
            ResultCard {
                pay: 10,
                effective: 1,
                ..a
            }
        ));
        assert!(replace(a, ResultCard { pay: 1, ..a }));
    }
    #[test]
    fn selection_uses_stable_ties() {
        let r = rules()[0];
        let x = evidence();
        assert_eq!(r.shortlist(&[Pair { effect: 0, ..x }, x, x]), vec![1]);
        assert_eq!(rules()[2].shortlist(&[x, x]), vec![0, 1]);
    }
}
