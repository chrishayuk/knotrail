use super::*;

#[test]
fn all_selected_feedback_007_reference_arms_match() {
    let original: Value = serde_json::from_str(include_str!("../007-reference.json")).unwrap();
    let s = Study {
        prices: Prices::read(),
        setting: Zero,
        table: &Table::default(),
    };
    let mut comparisons = 0;
    for panel in PANELS {
        for policy in POLICIES {
            let mut result = Ledger::default();
            for seed in 0..STREAMS {
                result.add(
                    &s.run(&World::new(panel, seed), Legacy(policy), N, None)
                        .ledger,
                );
            }
            let row = result.report();
            let reference = &original[format!("{panel:?}")][format!("{policy:?}")];
            for (k, v) in reference.as_object().unwrap() {
                assert_eq!(&row[k], v, "{panel:?}/{policy:?}/{k}");
                comparisons += 1;
            }
        }
    }
    assert_eq!(comparisons, 7 * 9 * 12);
}

#[test]
fn independent_event_billing_including_misses_and_outages() {
    let p = Prices::read();
    let empty = Table::default();
    for setting in SETTINGS {
        let s = Study {
            prices: p,
            setting,
            table: &empty,
        };
        for panel in PANELS {
            let w = World::new(panel, 1024);
            for r in STATIC {
                let scored = s.run(&w, r, N, None);
                let mut baseline = 0;
                let mut paid = 0;
                let mut quota = 0;
                for (t, (e, action)) in w.events.iter().zip(scored.steps).enumerate() {
                    let prior_blocks = [1024, 4608, 4608, 8192][e.key];
                    let past = 3_285_680 + 16_990 * prior_blocks;
                    let old = if e.sibling { 5371 } else { 16990 };
                    let service = if action.commit && !e.sibling {
                        11109
                    } else {
                        old
                    };
                    let fixed = if action.commit {
                        12_984_908 + 28_099
                    } else {
                        0
                    };
                    let fee = if action.trial {
                        assert!(action.commit && action.vote != Some(true));
                        quota += 1;
                        let blocks = match setting {
                            Zero => 0,
                            Regular => 64,
                            Dear => 512,
                            _ if w.quotes[t] => 256,
                            _ => 16,
                        };
                        blocks * 16_990
                    } else {
                        0
                    };
                    if setting == Outage && t > 0 && scored.steps[t - 1].trial {
                        assert!(!action.commit);
                    }
                    assert_eq!(action.fee, fee);
                    let cost = past + fixed + fee + e.count * service;
                    assert_eq!(action.cost, cost);
                    paid += cost;
                    baseline += past + e.count * old;
                }
                assert!(quota <= 12);
                assert_eq!(scored.ledger.cost(), paid);
                assert_eq!(scored.ledger.net(), baseline - paid);
                assert_eq!(scored.ledger.trial_wins + scored.ledger.trial_losses, quota);
            }
        }
    }
}

#[test]
fn same_prefix_and_no_pending_label_or_unpaid_cue() {
    let mut world = World::new(Stable, 42);
    let mut opposite = World::new(Stable, 42);
    for w in [&mut world, &mut opposite] {
        for e in &mut w.events {
            e.key = 1;
        }
    }
    for e in &mut world.events {
        e.count = 4096;
        e.diagnostic_high = false;
    }
    for e in &mut opposite.events {
        e.count = 512;
        e.diagnostic_high = true;
    }
    let s = Study {
        prices: Prices::read(),
        setting: Delayed,
        table: &Table::default(),
    };
    let a = s.run(&world, Future, 12, None);
    let b = s.run(&opposite, Future, 12, None);
    for t in 0..4 {
        assert!(a.steps[t].commit && b.steps[t].commit);
    }
    assert!(a.steps[4].commit && !b.steps[4].commit);
    assert_eq!(b.ledger.requests, 4);
    assert_eq!(b.ledger.released, 4);
}

#[test]
fn rejected_trials_can_establish_standing_without_free_observation() {
    let mut w = World::new(Stable, 24);
    for e in &mut w.events {
        e.key = 0;
        e.count = 4096;
    }
    let s = Study {
        prices: Prices::read(),
        setting: Regular,
        table: &Table::default(),
    };
    let refused = s.run(&w, Legacy(Adapt), N, None);
    let trial = s.run(&w, Early, N, None);
    assert_eq!(refused.ledger.released, 0);
    assert_eq!(refused.ledger.investments, 0);
    assert_eq!(trial.ledger.trials, 3);
    assert_eq!(trial.ledger.rejected_trials, 1);
    assert_eq!(trial.ledger.suspended_trials, 2);
    assert_eq!(trial.ledger.investments, 72);
    assert_eq!(trial.ledger.requests, 72);
    assert_eq!(trial.ledger.late, 1);
    for e in &mut w.events {
        e.receipt = false;
    }
    let blackout = s.run(&w, Early, N, None);
    assert_eq!(blackout.ledger.missing, 12);
    assert_eq!(blackout.ledger.investments, 12);
    assert_eq!(blackout.ledger.feedback, 12 * 28099);
}

#[test]
fn measured_price_cannot_affect_a_frozen_decision_after_the_fact() {
    let s = Study {
        prices: Prices::read(),
        setting: Variable,
        table: &Table::default(),
    };
    let mut w = World::new(Stable, 314);
    w.events[0].key = 0;
    let yes = s.run(&w, Random(4), N, Some((0, true)));
    let no = s.run(&w, Random(4), N, Some((0, false)));
    assert!(yes.steps[0].trial && !no.steps[0].commit);
    assert_eq!(yes.steps[0].features, no.steps[0].features);
    let first = no.steps[0].cost - yes.steps[0].cost;
    let later: i64 = (1..N).map(|i| no.steps[i].cost - yes.steps[i].cost).sum();
    assert_eq!(yes.ledger.net() - no.ledger.net(), first + later);
}

#[test]
fn missing_support_and_ties_abstain() {
    let mut t = Table::default();
    let x = Features {
        base: None,
        suspended: true,
        challenge: false,
        expensive: false,
    };
    for (n, net, want) in [(0, 1, false), (7, 1, false), (8, 0, false), (8, 1, true)] {
        t.insert(
            x,
            PairStats {
                n,
                net,
                immediate: -1,
                ..Default::default()
            },
        );
        assert_eq!(purchase(Future, &t, x, 1, 0), want);
        assert!(!purchase(Immediate, &t, x, 1, 0));
    }
}

#[test]
fn fitted_labels_and_costs_reconcile() {
    let (table, r) = teach(Variable, Prices::read(), TEACH);
    let root_cost = |k: &str| r[k]["total"].as_i64().unwrap();
    assert_eq!(
        r["visits"],
        root_cost("screening") + root_cost("buy") + root_cost("pass")
    );
    assert_eq!(
        table.values().map(|s| s.net).sum::<i64>(),
        root_cost("pass") - root_cost("buy")
    );
    assert_eq!(r["pairs"], table.values().map(|s| s.n).sum::<i64>());
}

#[test]
fn archived_receipt_contrasts_and_costs_reconcile() {
    let study: Value = serde_json::from_str(include_str!("../results/study.json")).unwrap();
    let mut extra = 0;
    for row in study["receipt_intervention"]["rows"].as_array().unwrap() {
        let val = |i: usize| row[i].as_i64().unwrap();
        assert_eq!(val(5), val(9) - val(8));
        assert_eq!(val(7), val(10) - val(8));
        assert_eq!(val(4) + val(5) + val(6), val(7));
        extra += val(9) + val(10);
    }
    assert_eq!(study["receipt_intervention"]["additional_visits"], extra);
    for setting in SETTINGS {
        let case = &study[format!("{setting:?}")];
        for split in ["known", "replication"] {
            let scores = &case[split]["all"];
            let control = case["tuning"]["winner"].as_str().unwrap();
            for v in scores.as_object().unwrap().values() {
                let cost = |k: &str| v[k].as_i64().unwrap();
                let sum: i64 = [
                    "initial",
                    "prior_visits",
                    "plans",
                    "service",
                    "feedback",
                    "diagnostics",
                    "fees",
                ]
                .iter()
                .map(|k| cost(k))
                .sum();
                assert_eq!(sum, cost("total"));
                assert_eq!(cost("baseline") - sum, cost("net_saved"));
                let matched = |i: usize| v["vs_static"][i].as_i64().unwrap();
                assert_eq!(matched(0) + matched(1) + matched(2), 224);
                assert_eq!(
                    matched(3) - matched(4),
                    scores[control]["total"].as_i64().unwrap() - sum
                );
            }
        }
    }
}
