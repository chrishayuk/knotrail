//! Sensitivity pass specified after viewing the primary panel.
use super::*;

pub(super) fn alternate(panel: Panel, seed: usize) -> World {
    let mut w = World::new(panel, seed);
    let mut x = (seed as u64 + 1).wrapping_mul(0x9e3779b97f4a7c15);
    let mut draw = || {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        x.wrapping_mul(2685821657736338717) >> 32
    };
    w.quotes = std::array::from_fn(|_| draw() % 2 == 1);
    w.trials = std::array::from_fn(|_| draw() % 8);
    w.samples = std::array::from_fn(|i| 9 * i + (draw() % 9) as usize);
    w
}

fn pool(t: &Table, field: fn(&mut Features) -> &mut bool) -> Table {
    let mut coarse = Table::new();
    for (&x, v) in t {
        for b in [false, true] {
            let mut key = x;
            *field(&mut key) = b;
            let u = coarse.entry(key).or_default();
            u.n += v.n;
            u.net += v.net;
            u.immediate += v.immediate;
        }
    }
    coarse
}

pub(super) fn repeat(p: Prices) -> Value {
    let mut runs = Vec::new();
    let focus = Features {
        base: Some(false),
        suspended: false,
        challenge: true,
        expensive: false,
    };
    for first in (4000..4512).step_by(64) {
        let (fit, data) = teach(Variable, p, first);
        let price_free = pool(&fit, |x| &mut x.expensive);
        let challenge_free = pool(&fit, |x| &mut x.challenge);
        let cell = &fit[&focus];
        let mut run = json!({"start":first,"visits":data["visits"],"pairs":data["pairs"],
  "cell":{"n":cell.n,"direct":cell.immediate,"later":cell.net-cell.immediate,"net":cell.net,
  "immediate":purchase(Immediate,&fit,focus,0,0),"future":purchase(Future,&fit,focus,0,0)}});
        for (label, r, table) in [
            ("no_trials", Legacy(Adapt), &fit),
            ("static", Suspended, &fit),
            ("hand", Hand, &fit),
            ("immediate", Immediate, &fit),
            ("future", Future, &fit),
            ("pool_price", Future, &price_free),
            ("pool_challenge", Future, &challenge_free),
        ] {
            let study = Study {
                setting: Variable,
                prices: p,
                table,
            };
            let mut ledger = Ledger::default();
            for panel in PANELS {
                let mut subtotal = Ledger::default();
                for seed in 5000..5032 {
                    let w = alternate(panel, seed);
                    subtotal.add(&study.run(&w, r, N, None).ledger);
                }
                ledger.add(&subtotal);
                run[label][format!("{panel:?}")] = json!(subtotal.net());
            }
            run[label]["all"] =
                json!({"net":ledger.net(),"trials":ledger.trials,"total":ledger.cost()});
        }
        runs.push(run);
    }
    Value::Array(runs)
}

pub(super) fn suppress_receipt(study: &Study) -> Value {
    let mut rows = Vec::new();
    let mut extra = 0;
    for panel in PANELS {
        for seed in REPLICATE..REPLICATE + STREAMS {
            let mut w = World::new(panel, seed);
            let deployed = study.run(&w, Future, N, None);
            let Some(t) = deployed
                .steps
                .iter()
                .position(|s| s.trial && s.vote == Some(false))
            else {
                continue;
            };
            let declined = study.run(&w, Future, N, Some((t, false)));
            assert!(!declined.steps[t].commit);
            let available = w.events[t].receipt;
            w.events[t].receipt = false;
            let silent = study.run(&w, Future, N, None);
            for i in 0..=t {
                assert_eq!(deployed.steps[i].commit, silent.steps[i].commit);
                assert_eq!(deployed.steps[i].cost, silent.steps[i].cost);
                if i < t {
                    assert_eq!(deployed.steps[i].cost, declined.steps[i].cost);
                }
            }
            let direct = declined.steps[t].cost - deployed.steps[t].cost;
            let information = silent.ledger.cost() - deployed.ledger.cost();
            let total = declined.ledger.cost() - deployed.ledger.cost();
            let other = declined.ledger.cost() - silent.ledger.cost() - direct;
            assert_eq!(total, direct + other + information);
            extra += declined.ledger.cost() + silent.ledger.cost();
            rows.push(json!([
                format!("{panel:?}"),
                seed,
                t,
                available,
                direct,
                information,
                other,
                total,
                deployed.ledger.cost(),
                silent.ledger.cost(),
                declined.ledger.cost()
            ]));
        }
    }
    json!({"rows":rows,"additional_visits":extra})
}
