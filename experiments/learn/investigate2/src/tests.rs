use super::*;

#[test]
fn four_legacy_arms_reproduce_seven_panels() {
    let p = Prices::read();
    let records: Value = serde_json::from_str(include_str!("../007-reference.json")).unwrap();
    for panel in PANELS {
        for policy in [Never, Always, Static, Adapt] {
            let mut bill = Bill::default();
            for seed in 0..32 {
                let mut agent = Agent::new(Fixed(policy), false);
                let r = run(&Schedule::new(panel, seed, Normal, p), &mut agent, p, false);
                bill.add(&r.bill);
            }
            let refrow = &records[format!("{panel:?}")][format!("{policy:?}")];
            for (k, v) in [
                ("decisions", bill.decision_count),
                ("investments", bill.investments),
                ("missed_savings", bill.missed),
                ("unprofitable_investments", bill.wrong),
                ("net_saved", bill.net()),
                ("gross_saved", bill.gross_saved),
                ("gross_added", bill.gross_lost),
                ("total", bill.total()),
                ("released", bill.released),
            ] {
                assert_eq!(refrow[k], v, "{panel:?}/{policy:?}/{k}");
            }
        }
    }
}

#[test]
fn selected_meter_is_sufficient_for_paid_sign() {
    let p = Prices::read();
    for count in [1, 512, 2207, 2208, 4096] {
        assert_eq!(receipt(p.new, count), count * (p.old - p.new) > p.plan);
        assert!(!receipt(p.sibling, count));
    }
}

#[test]
fn no_labels_on_refusals_or_silent_investments() {
    let p = Prices::read();
    let mut a = Agent::new(Explore, true);
    let r = run(&Schedule::new(Permanent, 321, Silent, p), &mut a, p, false);
    assert!(r.bill.trials > 0);
    assert!(a.table.iter().all(|b| b.n == 0));
    assert_eq!(r.bill.monitor, r.bill.missing * 28099);
    let mut s = Schedule::new(Permanent, 321, Normal, p);
    for x in &mut s.offers {
        x.key = 0;
        x.base = Some(false);
        x.coin = 1;
    }
    let r = run(&s, &mut a, p, false);
    assert_eq!(
        (r.bill.requests, r.bill.writes, r.bill.investments),
        (0, 0, 0)
    );
}

#[test]
fn blind_to_current_unreleased_outcomes() {
    let p = Prices::read();
    let mut x = Schedule::new(Stable, 100, Delayed, p);
    for offer in &mut x.offers {
        offer.key = 1;
        offer.base = Some(true);
    }
    for e in &mut x.events {
        e.count = 4096;
    }
    let a = run(&x, &mut Agent::new(Hand, false), p, false);
    for e in &mut x.events {
        e.count = 512;
    }
    let b = run(&x, &mut Agent::new(Hand, false), p, false);
    assert_eq!(a.actions[..4], b.actions[..4]);
    assert!(a.actions[4] && !b.actions[4]);
}

#[test]
fn prior_trial_receipt_expires_and_is_context_scoped() {
    let mut a = Agent::new(Echo, false);
    let x = Offer {
        key: 0,
        base: Some(false),
        fee: 256 * 16990,
        coin: 1,
    };
    a.receive(
        2,
        Income {
            base: Some(false),
            key: 0,
            won: true,
            tag: Some(1),
        },
    );
    assert!(!a.choose(3, Offer { key: 3, ..x }).deploy);
    assert!(a.choose(13, x).deploy);
    assert!(!a.choose(14, x).deploy);
    a.reset();
    assert!(!a.choose(0, x).deploy);
}

#[test]
fn passive_learning_preserves_every_training_action_and_cost() {
    let p = Prices::read();
    let mut a = Agent::new(Recent, true);
    let mut log = Agent::new(LogOnly, true);
    let mut hand = Agent::new(Hand, false);
    for panel in PANELS {
        for seed in 1230..1238 {
            let s = Schedule::new(panel, seed, Normal, p);
            let r = run(&s, &mut hand, p, false);
            for learner in [&mut a, &mut log] {
                let v = run(&s, learner, p, false);
                assert_eq!(r.actions, v.actions);
                assert_eq!(r.costs, v.costs);
                assert_eq!(v.bill.paid_overrides, 0);
            }
        }
    }
    assert!(a.table.iter().any(|b| b.n > 0));
    let mut frozen = a.freeze();
    for panel in PANELS {
        let r = run(
            &Schedule::new(panel, 1238, Normal, p),
            &mut frozen,
            p,
            false,
        );
        assert_eq!(r.bill.writes, 0);
        assert_eq!(a.table, frozen.table);
    }
}

#[test]
fn independent_work_accounting_and_quota() {
    let p = Prices::read();
    let mut agent = Agent::new(Explore, true);
    for panel in PANELS {
        for seed in 0..16 {
            let s = Schedule::new(panel, seed, Normal, p);
            let r = run(&s, &mut agent, p, true);
            let mut total = 0;
            let mut n = 0;
            for (t, v) in r.trace.iter().enumerate() {
                let o = s.offers[t];
                let e = s.events[t];
                let mut billed = 3_285_680 + [1024, 4608, 4608, 8192][o.key] * 16_990;
                if r.actions[t] {
                    billed += 12_984_908 + 28_099;
                }
                if !v[5].is_null() {
                    billed += o.fee;
                    n += 1;
                    assert!(r.actions[t]);
                }
                let rate = if e.sibling {
                    5371
                } else if r.actions[t] {
                    11109
                } else {
                    16990
                };
                billed += e.count * rate;
                assert_eq!(billed, r.costs[t]);
                total += billed;
            }
            assert!(n <= 12);
            assert_eq!(n, r.bill.trials);
            assert_eq!(total, r.bill.total());
        }
    }
}

#[test]
fn stored_paired_costs_reconcile() {
    let all: Value = serde_json::from_slice(include_bytes!("../results/study.json")).unwrap();
    for v in [&all, &all["followup"], &all["challenge"]] {
        for kind in REGIMES {
            let block = &v[format!("{kind:?}")]["all"];
            let (key, reference) = if v.get("acquisition").is_some() {
                ("vs_hand", "Hand")
            } else {
                ("vs_recent", "Recent")
            };
            for row in block.as_object().unwrap().values() {
                let cmp = &row[key];
                let delta =
                    block[reference]["total"].as_i64().unwrap() - row["total"].as_i64().unwrap();
                assert_eq!(cmp["net"], delta);
                assert_eq!(
                    cmp["saved"].as_i64().unwrap() - cmp["lost"].as_i64().unwrap(),
                    delta
                );
                assert_eq!(
                    cmp["decision_gain"].as_i64().unwrap() - cmp["decision_loss"].as_i64().unwrap(),
                    delta
                );
                assert_eq!(cmp["streams"], 1792);
            }
        }
    }
}
