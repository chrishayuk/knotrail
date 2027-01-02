//! Local research fixtures. Never treat aggregate reports as observations.
#![forbid(unsafe_code)]
use learn_credit::{compare, decompose, digest, Arm, Contrast, Plan, Receipt};
use serde_json::{json, Value};
use std::{fs, path::Path};
use Arm::*;

fn fixture(
    name: &str,
    cases: Vec<String>,
    unit: &str,
    assumptions: &str,
    arms: &[(Arm, &str)],
) -> Plan {
    Plan {
        protocol: "LEARN-CREDIT/1".into(),
        producer: "synthetic/1".into(),
        consumer: name.into(),
        use_id: format!("{name}/slot-0"),
        origin_pin: digest(include_bytes!("main.rs")),
        evidence_pin: digest(&serde_json::to_vec(&cases).unwrap()),
        budget: "deterministic paired evaluation".into(),
        seed: None,
        unit: unit.into(),
        assumptions: assumptions.into(),
        cases,
        interventions: arms
            .iter()
            .map(|(arm, method)| (*arm, digest(method.as_bytes())))
            .collect(),
    }
}

fn capture(plan: &Plan, arm: Arm, values: impl IntoIterator<Item = Option<f64>>) -> Receipt {
    let vals = values.into_iter().collect::<Vec<_>>();
    assert_eq!(vals.len(), plan.cases.len());
    let rows = plan.cases.iter().cloned().zip(vals).collect();
    Receipt::capture(plan, arm, rows).unwrap()
}
fn pair(plan: &Plan, kind: Contrast, before: Receipt, after: Receipt) -> Value {
    let measured = compare(plan, kind, &before, &after).unwrap();
    json!({"plan":plan,"receipts":[before,after],"measured":measured})
}
fn cases(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("root-{i}")).collect()
}

fn execution() -> Value {
    // Each triple contains base, own and rival probability of the observed outcome.
    let data: [[f64; 3]; 5] = [
        [0.5, 0.9, 0.2],
        [0.5, 0.2, 0.8],
        [0.6, 0.6, 0.3],
        [0.4, 0.7, 0.4],
        [0.5, 0.1, 0.1],
    ];
    let mut p=fixture("mixture",cases(data.len()),"log2 probability",
        "Enabled weights 1/4 base, 1/4 own, 1/2 rival. B sends own share to base, W sends it to rival. Controls replace only the own payload.",
        &[(Enabled,"own"),(Base,"base"),(Withheld,"redistributed"),(Shuffled,"rotate one"),(Rival,"opposite rival")]);
    p.evidence_pin = digest(&serde_json::to_vec(&data).unwrap());
    let arm = |role| {
        capture(
            &p,
            role,
            data.iter().enumerate().map(|(i, &[base, own, rival])| {
                let payload = match role {
                    Enabled => own,
                    Base => base,
                    Withheld => rival,
                    Shuffled => data[(i + 1) % data.len()][1],
                    Rival => 1. - rival,
                    _ => unreachable!(),
                };
                Some((0.25 * base + 0.25 * payload + 0.5 * rival).log2())
            }),
        )
    };
    let (e, b, w, s, r) = (
        arm(Enabled),
        arm(Base),
        arm(Withheld),
        arm(Shuffled),
        arm(Rival),
    );
    json!({"plan":p,"inputs":data,"receipts":[e,b,w,s,r],"credit":decompose(&p,&e,&b,&w).unwrap(),
           "shuffled":compare(&p,Contrast::ShuffledControl,&s,&e).unwrap(),
           "rival":compare(&p,Contrast::RivalControl,&r,&e).unwrap()})
}

fn continuation() -> Value {
    let mut p = fixture(
        "walk",
        cases(5),
        "negative terminal distance to 3",
        "Common first move +1. The policy then holds or repeats +1, with a fixed final horizon.",
        &[(Once, "+1 then hold"), (Repeat, "+1 twice")],
    );
    p.budget = "two transitions per root".into();
    let play = |arm| {
        capture(
            &p,
            arm,
            (0i32..5).map(|x| {
                let mut position = x;
                for t in 0..2 {
                    if t == 0 || arm == Repeat {
                        position += 1
                    }
                }
                Some(-f64::from((3 - position).abs()))
            }),
        )
    };
    pair(&p, Contrast::Continuation, play(Once), play(Repeat))
}

fn acquisition() -> Value {
    let mut p=fixture("integer search",(1..=4).map(|n|format!("add-{n}")).collect(),"solved task",
        "Search two-instruction programs. Replace increment zero with increment two. All four ordered pairs are tested. Held input 7 is for scoring only.",
        &[(Denied,"steps 0,1"),(Offered,"steps 1,2")]);
    p.budget = "four candidates per task, two increments per candidate".into();
    let run = |arm, ops: [i32; 2]| {
        capture(
            &p,
            arm,
            (1..=4).map(|n| {
                let candidates = ops.into_iter().flat_map(|x| ops.map(|y| [x, y]));
                let fit = candidates
                    .filter(|[x, y]| 1 + x + y == 1 + n)
                    .collect::<Vec<_>>();
                Some(if fit.first().is_some_and(|[x, y]| 7 + x + y == 7 + n) {
                    1.
                } else {
                    0.
                })
            }),
        )
    };
    pair(
        &p,
        Contrast::Acquisition,
        run(Denied, [0, 1]),
        run(Offered, [1, 2]),
    )
}

fn computational() -> Value {
    let mut p = fixture(
        "counter",
        cases(7),
        "finished within budget",
        "Same counter target. Choose unit decrement or saturating decrement by two.",
        &[(Reference, "decrement"), (Alternative, "double decrement")],
    );
    p.budget = "three decrements".into();
    let run = |arm, step| {
        capture(
            &p,
            arm,
            (0u32..7).map(|mut n| {
                for _ in 0..3 {
                    n = n.saturating_sub(step)
                }
                Some(if n == 0 { 1. } else { 0. })
            }),
        )
    };
    pair(
        &p,
        Contrast::Computational,
        run(Reference, 1),
        run(Alternative, 2),
    )
}

fn load(root: &Path, file: &str, pin: &str) -> Value {
    let bytes = fs::read(root.join(file)).expect("missing INVENT record");
    assert_eq!(digest(&bytes), pin, "unexpected INVENT record");
    serde_json::from_slice(&bytes).unwrap()
}
fn invent(root: &Path) -> Value {
    let retry_pin = "0877c2928aa982f7cdb03f332d62570cf589e9d77ceb7d29b7a18c58564f69b5";
    let audit_pin = "a234c56748d8d72c97c25ba4f1c91e9688156949ef2bd15430ac617824e646cf";
    let retry = load(root, "retry.json", retry_pin);
    let audit = load(root, "audit.json", audit_pin);
    assert_eq!(retry["pin"], audit["power"]["audit"]["pin"]);
    let outcomes = retry["counterfactual"].as_array().unwrap();
    assert_eq!(outcomes.len(), 49);
    let mut ids = Vec::new();
    for row in outcomes {
        let x = row["point"][0].as_u64().unwrap();
        let y = row["point"][1].as_u64().unwrap();
        assert!(x <= 6 && y <= 6);
        ids.push(format!("{x}^{y}"));
        let correct = json!(x.pow(y as u32));
        assert_eq!(row["after"][0], correct);
        assert_eq!(row["larger_child_budget"][0], correct);
        if row["before"][0].is_null() {
            assert_eq!(row["failed"]["visits"], 96);
        } else {
            assert_eq!(row["before"][0], correct)
        }
    }
    let rules = &retry["retry"]["trials"][0];
    let mut cp=fixture("power caller",ids,"completed correctly at fixed fuel",
        "Counterfactual helper replacement with caller and inputs fixed. Failure to finish is an observed feasibility failure. The 32768-fuel run is a diagnostic only.",
        &[(Reference,"before"),(Alternative,"after")]);
    cp.producer = "INVENT-004/retry".into();
    cp.origin_pin = retry["pin"].as_str().unwrap().into();
    cp.evidence_pin = retry_pin.into();
    cp.use_id = "power/child-slot".into();
    cp.budget = "child fuel 96".into();
    for (arm, name) in [(Reference, "before"), (Alternative, "after")] {
        assert_eq!(rules[name][1], 96);
        cp.interventions
            .insert(arm, digest(&serde_json::to_vec(&rules[name]).unwrap()));
    }
    let resource = |p: &Plan, metric: u8| {
        let run = |arm, key: &str| {
            capture(
                p,
                arm,
                outcomes.iter().map(|row| {
                    let present = !row[key][0].is_null();
                    match metric {
                        0 => Some(if present { 1. } else { 0. }),
                        1 => present.then_some(1.),
                        _ => Some(-row[key][1].as_f64().unwrap()),
                    }
                }),
            )
        };
        pair(
            p,
            Contrast::Computational,
            run(Reference, "before"),
            run(Alternative, "after"),
        )
    };
    let feasible = resource(&cp, 0);
    cp.unit = "correct conditional on completion".into();
    cp.assumptions = "Same child substitution, no output means missing correctness.".into();
    let conditional = resource(&cp, 1);
    cp.unit = "negative recorded visits".into();
    cp.assumptions = "Same child substitution, counts work even when execution fails.".into();
    let work = resource(&cp, 2);
    let reuse = &audit["reuse"];
    let (enabled, denied, replay) = (&reuse["enabled"], &reuse["denied"], &reuse["replayed"]);
    assert_eq!(enabled["parent"], retry["helper"]);
    assert_eq!(enabled["program"], replay["program"]);
    assert_eq!(replay["signatures"], 1);
    assert_eq!(enabled["signatures"], 1);
    assert_eq!(denied["signatures"], 0);
    let checks = replay["rows"].as_array().unwrap();
    assert_eq!(checks.len(), 100);
    for (i, row) in checks.iter().enumerate() {
        let (x, y) = (i / 10 + 7, i % 10 + 7);
        assert_eq!(row[0], x * x * y);
    }
    let mut ap=fixture("square-times search",vec!["x*x*y".into()],"qualified acquisition",
        "One diagnostic search with a larger available instruction vocabulary when offered. Unequal candidate and visit counts. No constant-work or lifetime savings claim.",
        &[(Denied,"direct only"),(Offered,"power-derived helper")]);
    ap.producer = "INVENT-004/audit".into();
    ap.origin_pin = retry["helper"].as_str().unwrap().into();
    ap.evidence_pin = audit_pin.into();
    ap.use_id = "discovery/offer".into();
    ap.budget = "size 3, child fuel 96, full arm-specific enumeration".into();
    let acquired = pair(
        &ap,
        Contrast::Acquisition,
        capture(&ap, Denied, [Some(0.)]),
        capture(&ap, Offered, [Some(1.)]),
    );
    json!({"acquisition":acquired,"held_cases":checks.len(),"denied_cost":denied["stats"],"offered_cost":enabled["stats"],
           "feasibility":feasible,"conditional_accuracy":conditional,"work":work,"larger_budget_correct":outcomes.len()})
}

fn main() {
    let mut result = json!({"execution":execution(),"continuation":continuation(),"acquisition":acquisition(),"computational":computational()});
    if let Some(path) = std::env::args().nth(1) {
        result["invent004"] = invent(Path::new(&path));
    }
    println!("{}", serde_json::to_string_pretty(&result).unwrap());
}
