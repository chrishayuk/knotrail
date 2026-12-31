//! INVESTIGATE/1, independent of production code.
#![forbid(unsafe_code)]
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};

// Verbatim prices, event generator, policies and rolling state from INVENT-007.
include!("world.rs");

const LIMIT: usize = 12;
const FUTURE: usize = 16;
const SUPPORT: i64 = 8;
const TEACH: usize = 2000;
const TUNE: usize = 3000;
const REPLICATE: usize = 1000;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Setting {
    Zero,
    Regular,
    Dear,
    Variable,
    Delayed,
    Outage,
}
use Setting::*;
const SETTINGS: [Setting; 6] = [Zero, Regular, Dear, Variable, Delayed, Outage];
impl Setting {
    fn lag(self) -> usize {
        if self == Delayed {
            4
        } else {
            1
        }
    }
    fn blocks(self, high: bool) -> i64 {
        match self {
            Zero => 0,
            Regular => 64,
            Dear => 512,
            _ if high => 256,
            _ => 16,
        }
    }
}

struct World {
    events: Vec<Event>,
    missing_pair: bool,
    trials: [u64; N],
    quotes: [bool; N],
    samples: [usize; 8],
}
impl World {
    fn new(panel: Panel, seed: usize) -> Self {
        let mut trial = Rng(742918 + seed as u64);
        let mut quote = Rng(1609186 + seed as u64);
        let mut sample = Rng(39071981 + seed as u64);
        Self {
            events: stream(panel, seed),
            missing_pair: panel == MissingPair,
            trials: std::array::from_fn(|_| trial.draw(8)),
            quotes: std::array::from_fn(|_| quote.draw(2) == 1),
            samples: std::array::from_fn(|i| 9 * i + sample.draw(9) as usize),
        }
    }
    fn base(&self, key: usize) -> Option<bool> {
        (!(self.missing_pair && key == 2)).then(|| prior(key))
    }
}

#[derive(Debug, Copy, Clone, PartialEq)]
enum Rule {
    Legacy(Policy),
    Early,
    Periodic(usize),
    Random(u64),
    Suspended,
    Immediate,
    Future,
    Hand,
}
use Rule::*;
const STATIC: [Rule; 9] = [
    Legacy(Adapt),
    Early,
    Periodic(2),
    Periodic(4),
    Periodic(8),
    Random(2),
    Random(4),
    Random(8),
    Suspended,
];
impl Rule {
    fn name(self) -> String {
        match self {
            Legacy(p) => format!("{p:?}"),
            _ => format!("{self:?}"),
        }
    }
    fn policy(self) -> Policy {
        match self {
            Legacy(p) => p,
            _ => Adapt,
        }
    }
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Copy, Clone)]
struct Features {
    base: Option<bool>,
    suspended: bool,
    challenge: bool,
    expensive: bool,
}

#[derive(Default, Clone)]
struct PairStats {
    n: i64,
    immediate: i64,
    net: i64,
    win: i64,
    loss: i64,
}
type Table = BTreeMap<Features, PairStats>;
fn purchase(r: Rule, table: &Table, x: Features, position: usize, coin: u64) -> bool {
    match r {
        Legacy(_) => false,
        Early => true,
        Periodic(period) => position.is_multiple_of(period),
        Random(k) => coin < 8 / k,
        Suspended => x.suspended,
        Hand => {
            x.base.is_none()
                || (!x.expensive
                    && ((x.suspended && !x.challenge && x.base == Some(true))
                        || (x.challenge && x.base == Some(false))))
        }
        Immediate | Future => table.get(&x).is_some_and(|v| {
            v.n >= SUPPORT
                && if r == Immediate {
                    v.immediate > 0
                } else {
                    v.net > 0
                }
        }),
    }
}

macro_rules! ledger {
 ($($name:ident),*)=>{
 #[derive(Default,Clone,Copy,Debug,PartialEq,Eq)]
 struct Ledger{$($name:i64),*}
 impl Ledger{
  fn add(&mut self,v:&Self){$(self.$name+=v.$name;)*}
  fn report(&self)->Value{
   assert_eq!(self.baseline-self.cost(),self.net());
   assert_eq!(self.trials,self.rejected_trials+self.suspended_trials);
   assert_eq!(self.requests,self.released+self.missing+self.late);
   let mut v=json!({"net_saved":self.net(),"total":self.cost()});
     $(v[stringify!($name)]=self.$name.into();)*
     v
  }
 }
 }
}
ledger!(
    decisions,
    investments,
    missed_savings,
    unprofitable_investments,
    unsupported_or_suspended,
    declines,
    trials,
    rejected_trials,
    suspended_trials,
    trial_wins,
    trial_losses,
    trial_direct,
    blocked,
    blocked_positive,
    probes,
    probed_then_declined,
    requests,
    released,
    missing,
    late,
    gross_saved,
    gross_added,
    baseline,
    initial,
    prior_visits,
    plans,
    service,
    feedback,
    diagnostics,
    fees
);
impl Ledger {
    fn cost(&self) -> i64 {
        self.initial
            + self.prior_visits
            + self.plans
            + self.service
            + self.feedback
            + self.diagnostics
            + self.fees
    }
    fn net(&self) -> i64 {
        self.gross_saved - self.gross_added
    }
}

#[derive(Clone, Copy, Default)]
struct Step {
    key: usize,
    vote: Option<bool>,
    features: Option<Features>,
    commit: bool,
    trial: bool,
    fee: i64,
    due: Option<usize>,
    cost: i64,
    net: i64,
}
impl Step {
    fn row(&self) -> Value {
        json!([
            self.key,
            self.vote,
            self.features.map(|v| v.challenge),
            self.commit,
            self.trial,
            self.fee,
            self.due,
            self.cost,
            self.net
        ])
    }
}
struct Run {
    ledger: Ledger,
    phases: [Ledger; 3],
    steps: [Step; N],
}
struct Study<'a> {
    setting: Setting,
    prices: Prices,
    table: &'a Table,
}
impl Study<'_> {
    fn run(&self, w: &World, r: Rule, end: usize, intervene: Option<(usize, bool)>) -> Run {
        let mut ledger = Ledger::default();
        let mut phases = [Ledger::default(); 3];
        let mut steps = [Step::default(); N];
        let mut cells = [Cell::default(); 4];
        let mut queue = VecDeque::<(usize, usize, bool)>::new();
        let mut challenge_until = 0;
        let mut outage = false;
        let mut position = 0;
        let p = self.prices;
        let policy = r.policy();
        for (t, e) in w.events[..end].iter().enumerate() {
            let mut row = Ledger {
                decisions: 1,
                ..Default::default()
            };
            while queue.front().is_some_and(|v| v.0 <= t) {
                let (_, key, won) = queue.pop_front().unwrap();
                cells[key].observe(won);
                if w.base(key).is_some_and(|b| b != won) {
                    challenge_until = t + 12;
                }
                row.released += 1;
            }
            let key = e.key;
            let base = w.base(key);
            let vote = if policy == Hindsight {
                None
            } else {
                cells[key].predict(policy, base)
            };
            let probe = vote.is_none() && matches!(policy, Conditional | Probe);
            let blocks = self.setting.blocks(w.quotes[t]);
            let features =
                (!outage && vote != Some(true) && policy == Adapt && ledger.trials < LIMIT as i64)
                    .then_some(Features {
                        base,
                        suspended: vote.is_none(),
                        challenge: t < challenge_until,
                        expensive: blocks > 128,
                    });
            let trial = features.is_some_and(|x| {
                position += 1;
                if let Some((_, forced)) = intervene.filter(|v| v.0 == t) {
                    forced
                } else {
                    purchase(r, self.table, x, position, w.trials[t])
                }
            });
            let selected = trial
                || if probe {
                    e.diagnostic_high
                } else {
                    vote.unwrap_or(false)
                };
            let decision = !outage && selected;
            // Evaluation begins here. The paid sensor belongs only to the two legacy sensor controls.
            let (old, new) = if e.sibling {
                (p.sibling, p.sibling)
            } else {
                (p.old, p.new)
            };
            let won = e.count * (old - new) > p.plan;
            let commit = if policy == Hindsight { won } else { decision };
            let request = commit && matches!(policy, Adapt | Monitor | Conditional | Defer);
            let due = (request && e.receipt).then_some(t + self.setting.lag());
            if let Some(time) = due {
                queue.push_back((time, key, won));
            }
            row.investments = i64::from(commit);
            row.missed_savings = i64::from(!commit && won);
            row.unprofitable_investments = i64::from(commit && !won);
            row.unsupported_or_suspended =
                i64::from(vote.is_none() && !matches!(policy, Probe | Hindsight));
            row.declines = i64::from(features.is_some() && !trial);
            row.trials = i64::from(trial);
            row.rejected_trials = i64::from(trial && vote == Some(false));
            row.suspended_trials = i64::from(trial && vote.is_none());
            row.trial_wins = i64::from(trial && won);
            row.trial_losses = i64::from(trial && !won);
            row.blocked = i64::from(outage);
            row.blocked_positive = i64::from(outage && vote == Some(true));
            row.probes = i64::from(probe);
            row.probed_then_declined = i64::from(probe && !commit);
            row.requests = i64::from(request);
            row.missing = i64::from(request && !e.receipt);
            row.late = i64::from(due.is_some_and(|time| time >= end));
            row.initial = p.common;
            row.prior_visits = (demand(key & 2 != 0) + demand(key & 1 != 0)) * p.old;
            row.plans = p.plan * row.investments;
            row.service = e.count * if commit { new } else { old };
            row.feedback = row.requests * (p.old + p.new);
            row.diagnostics = row.probes * 64 * p.old;
            row.fees = row.trials * blocks * p.old;
            row.baseline = p.common + row.prior_visits + e.count * old;
            let net = row.baseline - row.cost();
            row.gross_saved = net.max(0);
            row.gross_added = (-net).max(0);
            row.trial_direct = row.trials * net;
            steps[t] = Step {
                key,
                vote,
                features,
                commit,
                trial,
                fee: row.fees,
                due,
                cost: row.cost(),
                net,
            };
            ledger.add(&row);
            phases[t / PHASE].add(&row);
            outage = self.setting == Outage && trial;
        }
        Run {
            ledger,
            phases,
            steps,
        }
    }
}

fn teach(setting: Setting, p: Prices, first: usize) -> (Table, Value) {
    let empty = Table::default();
    let study = Study {
        setting,
        prices: p,
        table: &empty,
    };
    let mut table = Table::default();
    let mut screening = Ledger::default();
    let mut yes = Ledger::default();
    let mut no = Ledger::default();
    let mut pairs = 0;
    for panel in PANELS.into_iter().filter(|v| *v != Blackout) {
        for seed in first..first + 64 {
            let w = if first == TEACH {
                World::new(panel, seed)
            } else {
                stress::alternate(panel, seed)
            };
            let original = study.run(&w, Random(4), N, None);
            screening.add(&original.ledger);
            for t in w.samples {
                let Some(x) = original.steps[t].features else {
                    continue;
                };
                let end = N.min(t + 1 + FUTURE);
                let buy = study.run(&w, Random(4), end, Some((t, true)));
                let pass = study.run(&w, Random(4), end, Some((t, false)));
                assert_eq!(buy.steps[t].features, Some(x));
                assert_eq!(pass.steps[t].features, Some(x));
                assert!(buy.steps[t].trial && !pass.steps[t].trial);
                for j in 0..t {
                    assert_eq!(buy.steps[j].cost, pass.steps[j].cost);
                    assert_eq!(buy.steps[j].commit, pass.steps[j].commit);
                }
                yes.add(&buy.ledger);
                no.add(&pass.ledger);
                // Billing, not evaluation labels, supplies teaching outcomes.
                let net = pass.ledger.cost() - buy.ledger.cost();
                let v = table.entry(x).or_default();
                v.n += 1;
                v.immediate += pass.steps[t].cost - buy.steps[t].cost;
                v.net += net;
                v.win += i64::from(net > 0);
                v.loss += i64::from(net < 0);
                pairs += 1;
            }
        }
    }
    let rows = table
        .iter()
        .map(|(x, s)| {
            json!({
              "base":x.base,"suspended":x.suspended,"challenge":x.challenge,"expensive":x.expensive,
              "pairs":s.n,"direct":s.immediate,"later":s.net-s.immediate,"net":s.net,
              "positive":s.win,"negative":s.loss,"buy_now":purchase(Immediate,&table,*x,0,0),
              "buy_with_continuation":purchase(Future,&table,*x,0,0)
            })
        })
        .collect::<Vec<_>>();
    (
        table,
        json!({"screening":screening.report(),"buy":yes.report(),"pass":no.report(),
   "visits":screening.cost()+yes.cost()+no.cost(),"pairs":pairs,"rows":rows}),
    )
}

fn tune(study: &Study) -> (Rule, Value) {
    let mut best = (i64::MAX, STATIC[0]);
    let mut tuned = json!({});
    let mut visits = 0;
    for r in STATIC {
        let mut s = Ledger::default();
        for panel in PANELS.into_iter().filter(|v| *v != Blackout) {
            for seed in TUNE..TUNE + 16 {
                let result = study.run(&World::new(panel, seed), r, N, None);
                s.add(&result.ledger);
            }
        }
        if s.cost() < best.0 {
            best = (s.cost(), r);
        }
        visits += s.cost();
        tuned[r.name()] = json!({"total":s.cost(),"net":s.net(),"trials":s.trials});
    }
    (
        best.1,
        json!({"winner":best.1.name(),"visits":visits,"arms":tuned}),
    )
}

#[derive(Default, Clone)]
struct Score {
    ledger: Ledger,
    phases: [Ledger; 3],
    better: i64,
    worse: i64,
    saved: i64,
    lost: i64,
    n: i64,
    stream_net: Vec<i64>,
}
impl Score {
    fn record(&mut self, v: &Run, control: &Run) {
        self.ledger.add(&v.ledger);
        for (s, r) in self.phases.iter_mut().zip(v.phases.iter()) {
            s.add(r);
        }
        assert_eq!(v.ledger.baseline, control.ledger.baseline);
        let delta = control.ledger.cost() - v.ledger.cost();
        self.n += 1;
        self.better += i64::from(delta > 0);
        self.worse += i64::from(delta < 0);
        self.saved += delta.max(0);
        self.lost += (-delta).max(0);
        self.stream_net.push(v.ledger.net());
    }
    fn report(&self, detail: bool) -> Value {
        let mut v = self.ledger.report();
        v["vs_static"] = json!([
            self.better,
            self.worse,
            self.n - self.better - self.worse,
            self.saved,
            self.lost
        ]);
        v["phases"] = json!(self.phases.map(|s| [
            s.net(),
            s.investments,
            s.trials,
            s.missed_savings,
            s.unprofitable_investments
        ]));
        if detail {
            v["stream_net"] = json!(self.stream_net);
        }
        v
    }
}
fn examine(study: &Study, static_best: Rule, offset: usize) -> Value {
    let mut policies = STATIC.to_vec();
    policies.extend([Immediate, Future]);
    // Other original controls have neither trials nor a special setting effect, except receipt delay.
    if study.setting == Zero {
        policies.extend(POLICIES.into_iter().filter(|p| *p != Adapt).map(Legacy))
    }
    let mut out = json!({});
    let mut global = vec![Score::default(); policies.len()];
    for panel in PANELS {
        let mut scores = vec![Score::default(); policies.len()];
        for seed in offset..offset + STREAMS {
            let w = World::new(panel, seed);
            let control = study.run(&w, static_best, N, None);
            for (i, &r) in policies.iter().enumerate() {
                let v = study.run(&w, r, N, None);
                scores[i].record(&v, &control);
                global[i].record(&v, &control);
                if offset == REPLICATE && seed == offset && panel == Reversal && r == Future {
                    out["trace"] = json!(v.steps.iter().map(Step::row).collect::<Vec<_>>());
                }
            }
        }
        for (&r, s) in policies.iter().zip(&scores) {
            let detail = matches!(r, Immediate | Future) || r == static_best;
            if detail || study.setting == Zero || r == Legacy(Adapt) {
                out[format!("{panel:?}")][r.name()] = s.report(detail);
            }
        }
    }
    for (&r, s) in policies.iter().zip(global) {
        out["all"][r.name()] = s.report(false);
    }
    out
}
mod stress;
fn main() {
    let p = Prices::read();
    let mut results = json!({"protocol":"INVESTIGATE/1","seed_groups":{"teaching":[TEACH,TEACH+63],"tuning":[TUNE,TUNE+15],"known":[0,31],"replication":[REPLICATE,REPLICATE+STREAMS-1]}});
    for setting in SETTINGS {
        let (table, fit) = teach(setting, p, TEACH);
        let study = Study {
            setting,
            prices: p,
            table: &table,
        };
        let (best, tuning) = tune(&study);
        let known = examine(&study, best, 0);
        let replication = examine(&study, best, REPLICATE);
        if setting == Variable {
            results["receipt_intervention"] = stress::suppress_receipt(&study);
        }
        results[format!("{setting:?}")] =
            json!({"fit":fit,"tuning":tuning,"known":known,"replication":replication});
    }
    results["stress"] = stress::repeat(p);
    println!("{}", serde_json::to_string(&results).unwrap());
}

#[cfg(test)]
mod tests;
