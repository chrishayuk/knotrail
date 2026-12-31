//! INVESTIGATE-002. The evaluator alone computes comparative bills.
#![forbid(unsafe_code)]
use serde_json::{json, Value};
use std::collections::VecDeque;

include!("world.rs");
mod online;
use online::{Agent, Income, Offer, Rule, Rule::*};

const REPEATS: usize = 8;
const EXAM: usize = 20000;
const TRAIN: usize = 10000;
const LEARN: [Rule; 8] = [
    LogOnly, Online, Explore, Cold, Inverted, Recent, Margin, Flipped,
];
const EXTRA: [Rule; 8] = [
    Fixed(Adapt),
    Hand,
    LogOnly,
    Explore,
    Brake,
    Recent,
    Margin,
    Flipped,
];
const ARMS: [Rule; 13] = [
    Fixed(Never),
    Fixed(Always),
    Fixed(Static),
    Fixed(Adapt),
    Suspended,
    Periodic8,
    Random8,
    Hand,
    LogOnly,
    Online,
    Explore,
    Cold,
    Inverted,
];

#[derive(Copy, Clone, Debug, PartialEq)]
enum Regime {
    Normal,
    Delayed,
    Silent,
    Dear,
    Disrupted,
}
use Regime::*;
const REGIMES: [Regime; 5] = [Normal, Delayed, Silent, Dear, Disrupted];

struct Schedule {
    events: Vec<Event>,
    offers: [Offer; N],
    lag: usize,
}
impl Schedule {
    fn new(panel: Panel, seed: usize, kind: Regime, p: Prices) -> Self {
        let mut events = stream(panel, seed);
        let mut quote = Rng(1609186 + seed as u64);
        let mut trial = Rng(742918 + seed as u64);
        for e in &mut events {
            if kind == Disrupted && panel == MissingPair && e.key == 2 {
                e.count = 512;
            }
            e.receipt &= kind != Silent;
        }
        let offers = std::array::from_fn(|i| {
            let key = events[i].key;
            let base = (!(panel == MissingPair && key == 2)).then(|| prior(key));
            let blocks = if kind == Dear {
                512
            } else if quote.draw(2) == 1 {
                256
            } else {
                16
            };
            Offer {
                key,
                base,
                fee: blocks * p.old,
                coin: trial.draw(16),
            }
        });
        Self {
            events,
            offers,
            lag: if kind == Delayed { 4 } else { 1 },
        }
    }
}

// The tariff is known beforehand. The observer only sees actual metered
// units of the chosen service. The diagnostic never sees the unused arm.
fn receipt(selected_unit_bill: i64, delivered: i64) -> bool {
    selected_unit_bill == 11109 && delivered >= 2208
}

macro_rules! ledger{
 ($($field:ident),*)=>{
 #[derive(Default,Debug,Clone,Copy,PartialEq)]
 struct Bill{$($field:i64),*}
 impl Bill{
  fn add(&mut self,b:&Self){$(self.$field+=b.$field;)*}
  fn report(&self)->Value{
   assert_eq!(self.total()+self.net(),self.incumbent);
   assert_eq!(self.requests,self.missing+self.late+self.released);
   let mut o=json!({"total":self.total(),"net":self.net()});
   $(o[stringify!($field)]=self.$field.into();)*
   o
  }
 }
 }
}
ledger!(
    initial,
    prior_use,
    plans,
    service,
    monitor,
    fees,
    incumbent,
    decision_count,
    investments,
    ordinary,
    trials,
    wrong,
    missed,
    unsupported_votes,
    requests,
    missing,
    late,
    released,
    paid_overrides,
    override_fees,
    override_plans,
    override_service,
    override_monitor,
    override_net,
    trial_direct,
    failed_trials,
    learned_uses,
    added_trials,
    vetoed_trials,
    unsupported_table,
    reads,
    writes,
    gross_saved,
    gross_lost
);
impl Bill {
    fn total(&self) -> i64 {
        self.initial + self.prior_use + self.plans + self.service + self.monitor + self.fees
    }
    fn net(&self) -> i64 {
        self.gross_saved - self.gross_lost
    }
}

struct Record {
    bill: Bill,
    phases: [Bill; 3],
    costs: [i64; N],
    actions: [bool; N],
    trace: Vec<Value>,
}
fn run(s: &Schedule, agent: &mut Agent, p: Prices, trace: bool) -> Record {
    let mut q = VecDeque::new();
    let mut out = Record {
        bill: Bill::default(),
        phases: [Bill::default(); 3],
        costs: [0; N],
        actions: [false; N],
        trace: Vec::new(),
    };
    agent.reset();
    for (t, (offer, event)) in s.offers.iter().zip(&s.events).enumerate() {
        let mut row = Bill {
            decision_count: 1,
            ..Default::default()
        };
        while q.front().is_some_and(|(due, _)| *due <= t) {
            let (_, income) = q.pop_front().unwrap();
            row.writes += i64::from(agent.receive(t, income));
            row.released += 1;
        }
        // Nothing downstream of this call can alter the current choice.
        let d = agent.choose(t, *offer);
        let old = if event.sibling { p.sibling } else { p.old };
        let selected = if event.sibling {
            p.sibling
        } else if d.deploy {
            p.new
        } else {
            p.old
        };
        let held = event.count * old;
        let preferred =
            event.count * (old - if event.sibling { p.sibling } else { p.new }) > p.plan;
        row.requests = i64::from(d.monitor);
        let mut due = None;
        if d.monitor {
            assert!(d.deploy);
            if event.receipt {
                due = Some(t + s.lag);
                q.push_back((
                    t + s.lag,
                    Income {
                        key: offer.key,
                        base: offer.base,
                        tag: d.tag,
                        won: receipt(selected, event.count),
                    },
                ));
                row.late = i64::from(t + s.lag >= N);
            } else {
                row.missing = 1;
            }
        }
        row.initial = p.common;
        row.prior_use = (demand(offer.key & 2 != 0) + demand(offer.key & 1 != 0)) * p.old;
        row.plans = p.plan * i64::from(d.deploy);
        row.service = selected * event.count;
        row.monitor = (p.old + p.new) * row.requests;
        row.fees = offer.fee * i64::from(d.tag.is_some());
        row.incumbent = p.common + row.prior_use + held;
        row.investments = i64::from(d.deploy);
        row.trials = i64::from(d.tag.is_some());
        row.ordinary = row.investments - row.trials;
        row.wrong = i64::from(d.deploy && !preferred);
        row.missed = i64::from(!d.deploy && preferred);
        row.unsupported_votes = i64::from(d.vote.is_none());
        row.learned_uses = i64::from(d.estimate.is_some());
        row.added_trials = i64::from(d.estimate == Some(true) && !d.reference);
        row.vetoed_trials = i64::from(d.estimate == Some(false) && d.reference);
        row.reads = i64::from(d.read);
        row.unsupported_table = row.reads - row.learned_uses;
        let net = row.incumbent - row.total();
        row.gross_saved = net.max(0);
        row.gross_lost = (-net).max(0);
        row.trial_direct = net * row.trials;
        row.failed_trials = row.wrong * row.trials;
        if d.explore {
            row.paid_overrides = 1;
            row.override_fees = row.fees;
            row.override_plans = row.plans;
            row.override_service = row.service;
            row.override_monitor = row.monitor;
            row.override_net = net;
        }
        if trace {
            out.trace.push(json!([
                offer.key,
                offer.fee,
                d.vote,
                d.estimate,
                d.deploy,
                d.tag,
                d.explore,
                due,
                row.total(),
                net
            ]));
        }
        out.costs[t] = row.total();
        out.actions[t] = d.deploy;
        out.bill.add(&row);
        out.phases[t / PHASE].add(&row);
    }
    out
}

#[derive(Clone, Default)]
struct Aggregate {
    bill: Bill,
    phases: [Bill; 3],
    n: i64,
    wins: i64,
    losses: i64,
    saved: i64,
    lost: i64,
    gain: i64,
    loss: i64,
    changed_to_invest: i64,
    changed_to_decline: i64,
}
impl Aggregate {
    fn record(&mut self, arm: &Record, reference: &Record) {
        assert_eq!(arm.bill.incumbent, reference.bill.incumbent);
        self.n += 1;
        self.bill.add(&arm.bill);
        for (x, y) in self.phases.iter_mut().zip(&arm.phases) {
            x.add(y)
        }
        let net = reference.bill.total() - arm.bill.total();
        self.wins += i64::from(net > 0);
        self.losses += i64::from(net < 0);
        self.saved += net.max(0);
        self.lost += (-net).max(0);
        for t in 0..N {
            let gain = reference.costs[t] - arm.costs[t];
            self.gain += gain.max(0);
            self.loss += (-gain).max(0);
            self.changed_to_invest += i64::from(!reference.actions[t] && arm.actions[t]);
            self.changed_to_decline += i64::from(reference.actions[t] && !arm.actions[t]);
        }
    }
    fn delta(&self) -> i64 {
        self.saved - self.lost
    }
    fn report(&self) -> Value {
        assert_eq!(self.gain - self.loss, self.delta());
        let mut v = self.bill.report();
        v["vs_hand"] = json!({"net":self.delta(),"streams":self.n,"better":self.wins,"worse":self.losses,
    "tied":self.n-self.wins-self.losses,"saved":self.saved,"lost":self.lost,"decision_gain":self.gain,
    "decision_loss":self.loss,"added":self.changed_to_invest,"removed":self.changed_to_decline});
        v["phases"] =
            json!(self
                .phases
                .map(|x| [x.net(), x.investments, x.trials, x.missed, x.wrong]));
        v
    }
}
fn original(seed: usize, p: Prices) -> Schedule {
    let i = seed % 6;
    let panel = [
        Stable,
        Reversal,
        Permanent,
        Independent,
        Sibling,
        MissingPair,
    ][i];
    Schedule::new(panel, seed / 6, Normal, p)
}
fn fit(
    index: usize,
    p: Prices,
    arms: &[Rule],
    start: usize,
) -> (Vec<Agent>, Vec<Aggregate>, Value) {
    let mut agents: Vec<_> = arms.iter().map(|&r| Agent::new(r, true)).collect();
    let mut logs = vec![Aggregate::default(); arms.len()];
    let mut snapshots = json!({});
    for j in 0..42 {
        let seed = start + 100 * index + j / 6;
        let schedule = original(6 * seed + (j + j / 6 + index) % 6, p);
        let reference = run(&schedule, &mut Agent::new(Hand, false), p, false);
        for (i, (agent, &rule)) in agents.iter_mut().zip(arms).enumerate() {
            let result = run(&schedule, agent, p, false);
            logs[i].record(&result, &reference);
            if LEARN.contains(&rule) && j % 6 == 5 {
                snapshots[rule.name()][format!("{}", j + 1)] = json!({
        "table":agent.table[..if matches!(rule,Recent|Margin|Flipped){24}else{12}].iter().map(|x|[x.n,x.wins]).collect::<Vec<_>>(),
        "marginal_saved":logs[i].delta(),"total":logs[i].bill.total(),
        "overrides":logs[i].bill.paid_overrides});
            }
        }
    }
    (agents.iter().map(Agent::freeze).collect(), logs, snapshots)
}

fn repay(extra: i64, deployment_delta: i64, n: i64) -> Value {
    if extra <= 0 {
        return json!(0);
    }
    if deployment_delta <= 0 {
        return Value::Null;
    }
    json!((extra * n + deployment_delta - 1) / deployment_delta)
}
fn scenario(
    kind: Regime,
    schools: &[(Vec<Agent>, Vec<Aggregate>, Value)],
    p: Prices,
    arms: &[Rule],
    start: usize,
) -> Value {
    let mut all = vec![Aggregate::default(); arms.len()];
    let mut by_panel = vec![all.clone(); PANELS.len()];
    let mut result = json!({});
    for (index, (agents, _, _)) in schools.iter().enumerate() {
        let mut per_fit = vec![Aggregate::default(); arms.len()];
        for (k, &panel) in PANELS.iter().enumerate() {
            for j in 0..STREAMS {
                let s = Schedule::new(panel, start + index * 100 + j, kind, p);
                let reference = run(&s, &mut Agent::new(Hand, false), p, false);
                for (i, (&rule, frozen)) in arms.iter().zip(agents).enumerate() {
                    let mut agent = frozen.clone();
                    let example = index == 0 && j == 0 && panel == Reversal && rule == Explore;
                    let r = run(&s, &mut agent, p, example);
                    assert_eq!(agent.table, frozen.table);
                    per_fit[i].record(&r, &reference);
                    by_panel[k][i].record(&r, &reference);
                    all[i].record(&r, &reference);
                    if example {
                        result["trace"] = json!(r.trace);
                    }
                }
            }
        }
        for (i, &rule) in arms.iter().enumerate() {
            let s = &per_fit[i];
            result["fit_results"][index.to_string()][rule.name()] =
                json!([s.bill.total(), s.bill.net(), s.delta(), s.bill.trials]);
        }
    }
    for (i, &rule) in arms.iter().enumerate() {
        let current = &all[i];
        let mut v = current.report();
        let extra: i64 = schools.iter().map(|(_, stats, _)| -stats[i].delta()).sum();
        let dedicated: i64 = schools
            .iter()
            .map(|(_, stats, _)| stats[i].bill.total())
            .sum();
        v["lifetime"] = json!({"incremental_charge":extra,"incremental_saved":current.delta()-extra,
   "dedicated_charge":dedicated,"dedicated_saved":current.delta()-dedicated,
   "incremental_break_even_streams":repay(extra,current.delta(),current.n),
   "dedicated_break_even_streams":repay(dedicated,current.delta(),current.n)});
        result["all"][rule.name()] = v;
        for (j, panel) in PANELS.iter().enumerate() {
            result["panels"][format!("{panel:?}")][rule.name()] = by_panel[j][i].report();
        }
    }
    result
}
fn study(arms: &[Rule], train: usize, exam: usize, p: Prices) -> Value {
    let schools: Vec<_> = (0..REPEATS).map(|i| fit(i, p, arms, train)).collect();
    let mut out = json!({"protocol":"INVESTIGATE-002/1","fits":REPEATS,"train_start":train,"examination_start":exam});
    for (i, (_, logs, states)) in schools.iter().enumerate() {
        out["acquisition"][i.to_string()]["snapshots"] = states.clone();
        for (&rule, log) in arms.iter().zip(logs) {
            out["acquisition"][i.to_string()][rule.name()] = log.report();
        }
    }
    for regime in REGIMES {
        out[format!("{regime:?}")] = scenario(regime, &schools, p, arms, exam);
    }
    out
}
fn main() {
    let p = Prices::read();
    let mut out = study(&ARMS, TRAIN, EXAM, p);
    out["followup"] = study(&EXTRA, 30000, 40000, p);
    out["challenge"] = challenge(p);
    println!("{}", serde_json::to_string(&out).unwrap());
}

fn challenge(p: Prices) -> Value {
    let mut out = json!({"exam_start":50000});
    let rules = [Hand, Brake, Echo, EchoCheap, Recent];
    let mut totals = vec![vec![Aggregate::default(); rules.len()]; REGIMES.len()];
    for i in 0..REPEATS {
        // Deterministically reproduce the already-paid fit, never update on assessment.
        let (trained, _, _) = fit(i, p, &[Recent], 30000);
        for (g, &kind) in REGIMES.iter().enumerate() {
            let mut part = vec![Aggregate::default(); rules.len()];
            for panel in PANELS {
                for j in 0..STREAMS {
                    let s = Schedule::new(panel, 50000 + 100 * i + j, kind, p);
                    let reference = run(&s, &mut trained[0].clone(), p, false);
                    for (a, &rule) in rules.iter().enumerate() {
                        let mut agent = if rule == Recent {
                            trained[0].clone()
                        } else {
                            Agent::new(rule, false)
                        };
                        let r = run(&s, &mut agent, p, false);
                        part[a].record(&r, &reference);
                        totals[g][a].record(&r, &reference);
                    }
                }
            }
            for (j, &rule) in rules.iter().enumerate() {
                out[format!("{kind:?}")]["fit_results"][i.to_string()][rule.name()] =
                    json!(part[j].bill.net());
            }
        }
    }
    for (g, kind) in REGIMES.iter().enumerate() {
        for (&rule, s) in rules.iter().zip(&totals[g]) {
            let mut v = s.report();
            let cmp = v.as_object_mut().unwrap().remove("vs_hand").unwrap();
            v["vs_recent"] = cmp;
            out[format!("{kind:?}")]["all"][rule.name()] = v;
        }
    }
    out
}

#[cfg(test)]
mod tests;
