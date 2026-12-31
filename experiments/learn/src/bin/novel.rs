//! Unseen composition and contextual promotion. Research consumer only.
#![forbid(unsafe_code)]
#[path = "novel/promotion.rs"]
mod promotion;
#[path = "novel/scale.rs"]
mod scale;
use promotion::{Catalogue, Signal};
use serde::Serialize;
use serde_json::{json, Value};
use std::{collections::HashSet, hint::black_box};

type Map = [u8; 32];
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 32) as usize
    }
    fn shuffle<T>(&mut self, x: &mut [T]) {
        for i in (1..x.len()).rev() {
            x.swap(i, self.next() % (i + 1));
        }
    }
}

struct World {
    maps: [Map; 16],
    inverse: std::cell::OnceCell<[Map; 16]>,
    revision: u64,
}
impl World {
    fn new(seed: u64) -> Self {
        let mut rng = Rng(seed * 117 + 57);
        let maps: [Map; 16] = std::array::from_fn(|_| {
            let mut m = std::array::from_fn(|i| i as u8);
            rng.shuffle(&mut m);
            m
        });
        Self {
            maps,
            inverse: Default::default(),
            revision: seed,
        }
    }
    fn inverses(&self) -> &[Map; 16] {
        self.inverse.get_or_init(|| {
            let mut inverse = [[0; 32]; 16];
            for (i, m) in self.maps.iter().enumerate() {
                for (j, &v) in m.iter().enumerate() {
                    inverse[i][v as usize] = j as u8;
                }
            }
            inverse
        })
    }
    // Independent teacher and novelty audit. No goal identity enters discovery.
    fn truth(&self, p: usize, s: Option<usize>) -> Map {
        let ab = self.maps[p / 16].map(|x| self.maps[p % 16][x as usize]);
        match s {
            Some(c) => ab.map(|x| self.maps[c][x as usize]),
            None => ab,
        }
    }
    fn audit(&self) -> HashSet<Map> {
        let mut functions: HashSet<_> = self.maps.into_iter().collect();
        assert_eq!(functions.len(), 16);
        for p in 0..256 {
            assert!(functions.insert(self.truth(p, None)));
            for c in 0..16 {
                assert!(functions.insert(self.truth(p, Some(c))));
            }
        }
        functions
    }
}
#[derive(Clone, Copy)]
struct Pair(usize);
impl Pair {
    fn run(self, w: &World, x: usize) -> usize {
        let y = w.maps[self.0 / 16][x] as usize;
        w.maps[self.0 % 16][y] as usize
    }
}
#[derive(Clone, Copy, Debug)]
enum Policy {
    Fresh,
    Uncapped,
    Recent,
    Context,
    Raw,
    OrderOnly,
    AllPairs,
    Stale,
    Join,
    LearnedJoin,
}
use Policy::*;
#[derive(Clone, Copy, Debug, PartialEq)]
enum Task {
    Novel,
    Disjoint,
    Missing,
    Mix(usize),
    Changed,
}
use Task::*;
#[derive(Clone, Copy)]
struct Config {
    kind: Task,
    policy: Policy,
    budget: usize,
    width: usize,
    corrupt: usize,
}
fn config(policy: Policy) -> Config {
    Config {
        kind: Novel,
        policy,
        budget: 16,
        width: 2,
        corrupt: 0,
    }
}

#[derive(Default, Serialize, Debug, PartialEq)]
struct Cost {
    startup_trials: usize,
    startup_reads: usize,
    index_entries: usize,
    index_reads: usize,
    inverse_build: usize,
    inverse_reads: usize,
    postings: usize,
    offers: usize,
    trials: usize,
    teacher_reads: usize,
    primitives: usize,
    certificates: usize,
    parent_winners: usize,
    prior_calls: usize,
    held_exact: usize,
}
struct Course {
    base: Vec<usize>,
    goals: Vec<(usize, usize)>,
}
fn course(seed: u64, kind: Task) -> Course {
    let mut rng = Rng(seed * 37 + 4231);
    let mut pairs: Vec<_> = (0..256).collect();
    rng.shuffle(&mut pairs);
    let base = pairs[..100].to_vec();
    let offset = if kind == Missing { 100 } else { 0 };
    let mut chosen = pairs[offset..offset + 100].to_vec();
    if let Mix(count) = kind {
        chosen[..count].copy_from_slice(&pairs[100..100 + count]);
    }
    let mut suffixes = [[0usize; 16]; 100];
    for row in &mut suffixes {
        *row = std::array::from_fn(|i| i);
        rng.shuffle(row);
    }
    let mut rounds = suffixes.map(IntoIterator::into_iter);
    let mut goals = vec![];
    for _ in 0..if matches!(kind, Novel | Mix(_)) { 9 } else { 1 } {
        let mut order: Vec<_> = (0..100).collect();
        rng.shuffle(&mut order);
        goals.extend(
            order
                .into_iter()
                .map(|i| (chosen[i], rounds[i].next().unwrap())),
        );
    }
    Course { base, goals }
}

fn acquire_base(world: &World, y: &[u8], rng: &mut Rng, cost: &mut Cost) -> Pair {
    let start = rng.next();
    for j in 0..256 {
        let pair = Pair((start + j) % 256);
        cost.startup_trials += 1;
        if y.iter().enumerate().all(|(i, &v)| {
            cost.startup_reads += 1;
            pair.run(world, i) == v as usize
        }) {
            return pair;
        }
    }
    unreachable!()
}

struct Archive {
    eligible: Vec<Pair>,
    index: Catalogue,
    direct: knotrail::postings::Postings<Signal, usize>,
}
impl Archive {
    fn prepare(w: &World, bank: &[Pair], cfg: Config, t: &mut Cost) -> Self {
        let mut eligible = bank.to_vec();
        if cfg.kind == Disjoint {
            eligible.clear();
        }
        if matches!(cfg.policy, Fresh | Uncapped) {
            eligible.clear();
        }
        if matches!(cfg.policy, AllPairs | Join) {
            eligible = (0..256).map(Pair).collect();
        }
        let mut direct = knotrail::postings::Postings::new();
        let mut index = Catalogue::new(cfg.width, w.revision);
        if !matches!(cfg.policy, Recent) {
            for (position, &p) in eligible.iter().enumerate() {
                let mut s = [0; 4];
                for (i, y) in s.iter_mut().take(cfg.width).enumerate() {
                    *y = p.run(w, i) as u8;
                }
                t.index_reads += 2 * cfg.width;
                if matches!(cfg.policy, Join | LearnedJoin) {
                    direct.insert(s, position);
                    t.index_entries += 1;
                    continue;
                }
                t.index_entries += (1 << cfg.width) - 1;
                index.push(s);
            }
        }
        Self {
            eligible,
            index,
            direct,
        }
    }
    fn select(&self, w: &World, observations: &[u8], cfg: Config, t: &mut Cost) -> Vec<usize> {
        if matches!(cfg.policy, Uncapped) || self.eligible.is_empty() || cfg.budget == 0 {
            return vec![];
        }
        if matches!(cfg.policy, Recent) {
            return (0..self.eligible.len()).rev().take(cfg.budget).collect();
        }
        let mut queries = [[0; 4]; 16];
        let n = if matches!(cfg.policy, Raw) { 1 } else { 16 };
        for (c, q) in queries.iter_mut().take(n).enumerate() {
            for i in 0..cfg.width {
                let v = (observations[i] + u8::from(i < cfg.corrupt)) % 32;
                q[i] = if n == 1 {
                    v
                } else {
                    t.inverse_reads += 1;
                    w.inverses()[c][v as usize]
                };
            }
        }
        // Deliberately bypass revision protection in the stale diagnostic only.
        let revision = if matches!(cfg.policy, Stale) {
            w.revision - 1000
        } else {
            w.revision
        };
        self.index
            .select(revision, &queries[..n], cfg.budget, &mut t.postings)
    }
}
#[derive(Clone, Copy)]
struct Program {
    pair: Pair,
    suffix: usize,
    source: Option<usize>,
}
impl Program {
    fn run(self, w: &World, bank: &[Pair], x: usize) -> u8 {
        let pair = self.source.map_or(self.pair, |i| bank[i]);
        w.maps[self.suffix][pair.run(w, x)]
    }
}
fn search(
    w: &World,
    archive: &Archive,
    y: &[u8],
    cfg: Config,
    rng: &mut Rng,
    t: &mut Cost,
) -> Option<Program> {
    if matches!(cfg.policy, Join | LearnedJoin) {
        for (c, inv) in w.inverses().iter().enumerate() {
            let key: Signal = std::array::from_fn(|i| inv[y[i] as usize]);
            t.inverse_reads += 4;
            if let Some(bucket) = archive.direct.bucket(&key) {
                for p in bucket.owners() {
                    t.postings += 1;
                    t.trials += 1;
                    let prog = Program {
                        pair: archive.eligible[p],
                        suffix: c,
                        source: matches!(cfg.policy, LearnedJoin).then_some(p),
                    };
                    if y.iter().enumerate().all(|(i, &label)| {
                        t.teacher_reads += 1;
                        t.primitives += 3;
                        t.prior_calls += usize::from(prog.source.is_some());
                        prog.run(w, &archive.eligible, i) == label
                    }) {
                        t.certificates += 1;
                        t.parent_winners += usize::from(prog.source.is_some());
                        return Some(prog);
                    }
                }
            }
        }
        return search(w, archive, y, config(Uncapped), rng, t);
    }
    let promoted = archive.select(w, y, cfg, t);
    t.offers += promoted.len();
    let mut suffixes: [usize; 16] = std::array::from_fn(|i| i);
    rng.shuffle(&mut suffixes);
    let start = rng.next();
    let stride = rng.next() | 1;
    let cap = if matches!(cfg.policy, Uncapped) {
        4096
    } else {
        48
    };
    let initial = promoted.len() * 16;
    let mut tested = 0;
    for j in 0..initial + 4096 {
        if tested == cap {
            break;
        }
        let proposal = if j < initial {
            let i = promoted[j % promoted.len()];
            Program {
                pair: archive.eligible[i],
                suffix: suffixes[j / promoted.len()],
                source: (!matches!(cfg.policy, OrderOnly | AllPairs)).then_some(i),
            }
        } else {
            let ordinal = (start + (j - initial) * stride) % 4096;
            let pair = Pair(ordinal / 16);
            if promoted.iter().any(|&i| archive.eligible[i].0 == pair.0) {
                continue;
            }
            Program {
                pair,
                suffix: ordinal % 16,
                source: None,
            }
        };
        tested += 1;
        t.trials += 1;
        if y.iter().enumerate().all(|(i, &label)| {
            t.teacher_reads += 1;
            t.primitives += 3;
            t.prior_calls += usize::from(proposal.source.is_some());
            proposal.run(w, &archive.eligible, i) == label
        }) {
            t.certificates += 1;
            t.parent_winners += usize::from(proposal.source.is_some());
            return Some(proposal);
        }
    }
    None
}

fn run<const CHECK: bool>(seed: u64, cfg: Config) -> (Cost, String) {
    let mut rng = Rng(seed * 3021);
    let course = course(seed, cfg.kind);
    let current = World::new(seed);
    let mut cost = Cost::default();
    let mut bank = vec![];
    let mut visited = HashSet::new();
    for &p in &course.base {
        let y = current.truth(p, None);
        let got = acquire_base(&current, &y[..16], &mut rng, &mut cost);
        if CHECK {
            assert_eq!(got.0, p);
            assert!(visited.insert(y));
        }
        bank.push(got);
    }
    let other = match cfg.kind {
        Disjoint => Some(World::new(seed + 2000)),
        Changed => Some(World::new(seed + 1000)),
        _ => None,
    };

    let w = other.as_ref().unwrap_or(&current);
    let archive = Archive::prepare(
        if matches!(cfg.policy, Stale) {
            &current
        } else {
            w
        },
        &bank,
        cfg,
        &mut cost,
    );
    let mut hits = String::new();
    let mut retained = vec![];
    for &(p, c) in &course.goals {
        let y = w.truth(p, Some(c));
        let winner = search(w, &archive, &y[..16], cfg, &mut rng, &mut cost);
        if CHECK {
            assert!(visited.insert(y));
            let ok =
                winner.is_some_and(|r| (16..32).all(|x| r.run(w, &archive.eligible, x) == y[x]));
            hits.push(if ok { '1' } else { '0' });
            cost.held_exact += usize::from(ok);
            assert_eq!(winner.is_some(), ok);
        }
        retained.push(winner);
    }
    if CHECK {
        for (&(p, c), r) in course.goals.iter().zip(&retained) {
            if let Some(r) = r {
                assert_eq!(
                    w.truth(p, Some(c)),
                    std::array::from_fn(|i| r.run(w, &archive.eligible, i))
                );
            }
        }
        for (&p, &f) in course.base.iter().zip(&bank) {
            assert_eq!(
                current.truth(p, None),
                std::array::from_fn(|i| f.run(&current, i) as u8)
            );
        }
    }
    cost.inverse_build = 512 * usize::from(w.inverse.get().is_some());
    black_box((bank, retained, archive));
    (cost, hits)
}
fn measure(cfg: Config, start: u64) -> Value {
    let mut results = vec![];
    for seed in start..start + 16 {
        let (work, tape) = run::<true>(seed, cfg);
        results.push(json!({"seed":seed,"work":work,"tape":tape}));
    }
    json!({"policy":format!("{:?}",cfg.policy),"family":format!("{:?}",cfg.kind),"budget":cfg.budget,"width":cfg.width,"corrupt":cfg.corrupt,"histories":results})
}
fn science(start: u64) -> Value {
    for seed in start..start + 16 {
        let original = World::new(seed).audit();
        for rev in [seed + 1000, seed + 2000] {
            assert!(original.is_disjoint(&World::new(rev).audit()));
        }
        let bank = course(seed, Novel).base;
        let atoms: HashSet<_> = bank.iter().flat_map(|p| [p / 16, p % 16]).collect();
        assert_eq!(atoms.len(), 16);
    }
    let mut results = vec![];
    for policy in [Fresh, Uncapped, Recent, Raw, Context, OrderOnly, AllPairs] {
        results.push(measure(config(policy), start));
    }
    for kind in [Disjoint, Missing, Changed] {
        for policy in [Fresh, Uncapped, Recent, Context, AllPairs] {
            results.push(measure(
                Config {
                    kind,
                    ..config(policy)
                },
                start,
            ));
        }
    }
    results.push(measure(
        Config {
            kind: Changed,
            ..config(Stale)
        },
        start,
    ));
    for corrupt in 1..=2 {
        results.push(measure(
            Config {
                corrupt,
                ..config(Context)
            },
            start,
        ));
    }
    for width in [1, 2, 4] {
        for budget in [0, 1, 2, 4, 8, 16, 32, 64, 100] {
            if width == 2 && budget == 16 {
                continue;
            }
            results.push(measure(
                Config {
                    width,
                    budget,
                    ..config(Context)
                },
                start,
            ));
        }
    }
    for policy in [Recent, Raw, OrderOnly, AllPairs, Join] {
        results.push(measure(
            Config {
                width: 4,
                budget: 2,
                ..config(policy)
            },
            start,
        ));
    }
    for kind in [Missing, Disjoint, Changed] {
        for policy in [Context, AllPairs] {
            results.push(measure(
                Config {
                    kind,
                    width: 4,
                    budget: 2,
                    ..config(policy)
                },
                start,
            ));
        }
    }
    json!({"protocol":"novel/1","rows":results})
}

// Only signs on the early panel are passed to promotion.
fn transfer() {
    let requests: Vec<[Signal; 8]> = serde_json::from_reader(std::io::stdin()).unwrap();
    let offers: Vec<_> = requests
        .iter()
        .enumerate()
        .map(|(case, signals)| {
            let mut idx = Catalogue::new(4, case as u64);
            for s in signals {
                idx.push(*s);
            }
            [2, 0].map(|target| {
                let q = [[target; 4]];
                let chosen = idx.select(case as u64, &q, 2, &mut 0);
                assert_eq!(chosen, promotion::brute(signals, 4, &q, 2));
                chosen
            })
        })
        .collect();
    println!("{}", serde_json::to_string(&offers).unwrap());
}

fn joined<const CHECK: bool>(count: usize, policy: Policy) -> Vec<Cost> {
    let cfg = Config {
        kind: Mix(count),
        width: 4,
        budget: 2,
        ..config(policy)
    };
    (97..=112)
        .map(|s| {
            if CHECK {
                World::new(s).audit();
            }
            let cost = run::<CHECK>(s, cfg).0;
            assert_eq!(cost.certificates, 900);
            if matches!(policy, LearnedJoin) {
                assert_eq!(cost.parent_winners, 900 - 9 * count);
            }
            cost
        })
        .collect()
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args[0].as_str() {
        "scale" => println!(
            "{}",
            scale::scale(
                args[1].parse().unwrap(),
                args[2].parse().unwrap(),
                args[3] == "crowd",
                args[4] == "audit"
            )
        ),
        "join" => {
            let policy = match args[1].as_str() {
                "learned" => LearnedJoin,
                "complete" => Join,
                _ => panic!(),
            };
            let count = args[2].parse().unwrap();
            let result = if args[3] == "audit" {
                joined::<true>(count, policy)
            } else {
                let n: usize = args[3].parse().unwrap();
                for _ in 1..n {
                    black_box(joined::<false>(count, policy));
                }
                joined::<false>(count, policy)
            };
            println!("{}", serde_json::to_string(&result).unwrap());
        }
        "transfer" => transfer(),
        "study" => println!("{}", science(65)),
        "confirm" => println!("{}", science(81)),
        "time" => {
            let policy = match args[1].trim_end_matches("-4") {
                "fresh" => Fresh,
                "uncapped" => Uncapped,
                "recent" => Recent,
                "context" => Context,
                "order" => OrderOnly,
                "all" => AllPairs,
                "join" => Join,
                _ => panic!(),
            };
            let mut costs = vec![];
            for seed in 81..97 {
                let cfg = if args[1].ends_with("-4") {
                    Config {
                        width: 4,
                        budget: 2,
                        ..config(policy)
                    }
                } else {
                    config(policy)
                };
                costs.push(black_box(run::<false>(seed, cfg).0));
            }
            println!("{}", serde_json::to_string(&costs).unwrap());
        }
        _ => panic!("expected study, confirm or time"),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn entirely_new() {
        let w = World::new(65);
        assert_eq!(w.audit().len(), 4368);
        let tasks = course(65, Novel);
        assert_eq!(tasks.base.len(), 100);
        assert_eq!(tasks.goals.iter().collect::<HashSet<_>>().len(), 900);
    }
    #[test]
    fn promotion_and_execution_are_independent() {
        let (mut a, tape) = run::<true>(66, config(Context));
        let (b, other) = run::<true>(66, config(OrderOnly));
        assert_eq!(tape, other);
        assert!(a.parent_winners > 0);
        a.parent_winners = 0;
        a.prior_calls = 0;
        assert_eq!(a, b);
    }
    #[test]
    fn eligibility_gate_excludes_every_disjoint_identity() {
        let (a, tape) = run::<true>(
            67,
            Config {
                kind: Disjoint,
                ..config(Context)
            },
        );
        let (b, other) = run::<true>(
            67,
            Config {
                kind: Disjoint,
                ..config(Fresh)
            },
        );
        assert_eq!(tape, other);
        assert_eq!(a, b);
        assert_eq!(a.offers, 0);
    }
}
