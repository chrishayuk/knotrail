//! Singleton planning and source-only empirical downstream qualification.
//! No hidden test labels. Replan on supplied prefix and remaining budget.
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::{self, BufRead},
};
type R<T> = Result<T, &'static str>;
type Key = (usize, usize, usize, usize);
type Count = (u64, u64, u64);
type Prior = BTreeMap<Key, Count>;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Panel {
    rows: Vec<Vec<i64>>,
    costs: Vec<u32>,
    observations: Vec<(usize, i64)>,
    budget: u32,
    #[serde(default)]
    depth: Option<Value>,
    #[serde(default)]
    policy: Option<String>,
    #[serde(default)]
    fallback: Option<String>,
}
#[derive(Clone, Copy, Default)]
struct Score {
    wins: usize,
    spend: u64,
    next: Option<usize>,
}
struct Action {
    q: usize,
    cost: u32,
    parts: Vec<u64>,
    pairs: usize,
}
struct Search<'a> {
    p: &'a Panel,
    cache: BTreeMap<(u64, u32, u8), Score>,
    states: usize,
}
fn size(m: u64) -> usize {
    m.count_ones() as usize
}
impl Panel {
    fn start(&self) -> R<u64> {
        if !(1..=64).contains(&self.rows.len())
            || !(1..=256).contains(&self.costs.len())
            || self.rows.iter().any(|r| r.len() != self.costs.len())
        {
            return Err("invalid dimensions");
        }
        let mut live = 0;
        if self
            .observations
            .iter()
            .any(|&(q, _)| q >= self.costs.len())
        {
            return Err("unknown probe");
        }
        for (h, r) in self.rows.iter().enumerate() {
            if self.observations.iter().all(|&(q, y)| r[q] == y) {
                live |= 1 << h;
            }
        }
        Ok(live)
    }
    fn actions(&self, live: u64, b: u32) -> Vec<Action> {
        let mut result = vec![];
        for (q, &cost) in self.costs.iter().enumerate() {
            if cost == 0 || cost > b {
                continue;
            }
            let mut parts = BTreeMap::new();
            for (h, r) in self.rows.iter().enumerate() {
                if live >> h & 1 == 1 {
                    *parts.entry(r[q]).or_insert(0u64) |= 1 << h;
                }
            }
            if parts.len() > 1 {
                let pairs = (size(live).pow(2)
                    - parts.values().map(|&v| size(v).pow(2)).sum::<usize>())
                    / 2;
                result.push(Action {
                    q,
                    cost,
                    pairs,
                    parts: parts.into_values().collect(),
                });
            }
        }
        result
    }
}
impl Search<'_> {
    fn force(&mut self, a: &Action, b: u32, d: u8) -> R<Score> {
        let mut s = Score {
            next: Some(a.q),
            ..Default::default()
        };
        for &m in &a.parts {
            let t = self.plan(m, b - a.cost, d - 1)?;
            s.wins += t.wins;
            s.spend += t.spend + size(m) as u64 * a.cost as u64;
        }
        Ok(s)
    }
    fn plan(&mut self, m: u64, b: u32, d: u8) -> R<Score> {
        if let Some(s) = self.cache.get(&(m, b, d)) {
            return Ok(*s);
        }
        self.states += 1;
        if self.states > 100000 {
            return Err("state limit");
        }
        let mut best = Score::default();
        if size(m) == 1 {
            best.wins = 1;
        } else if d > 0 && b > 0 {
            for a in self.p.actions(m, b) {
                let s = self.force(&a, b, d)?;
                if s.wins > best.wins || (s.wins == best.wins && s.spend < best.spend) {
                    best = s;
                }
            }
        }
        self.cache.insert((m, b, d), best);
        Ok(best)
    }
}
// Back off to a coarser partition family if the source never saw a shape.
fn keys(a: &Action, n: usize, b: u32) -> [Key; 4] {
    let k = a.parts.len();
    let largest = a.parts.iter().map(|&m| size(m)).max().unwrap();
    let price = (4 * a.cost as u64).div_ceil(b as u64) as usize;
    [
        (n, k, largest, price),
        (0, k, largest, price),
        (0, k, 0, price),
        (0, k, 0, 0),
    ]
}
fn train(panels: &[Panel]) -> R<(Prior, usize)> {
    let mut prior = Prior::new();
    let mut states = 0;
    for p in panels {
        let m = p.start()?;
        let mut engine = Search {
            p,
            cache: BTreeMap::new(),
            states: 0,
        };
        for a in p.actions(m, p.budget) {
            let s = engine.force(&a, p.budget, 64)?;
            for k in keys(&a, size(m), p.budget)
                .into_iter()
                .chain([(usize::MAX, a.q, 0, 0)])
            {
                let r = prior.entry(k).or_default();
                r.0 += s.wins as u64;
                r.1 += size(m) as u64;
                r.2 += s.spend;
            }
        }
        states += engine.states;
    }
    Ok((prior, states))
}
fn decide(p: Panel, prior: &Prior) -> R<Value> {
    let m = p.start()?;
    let n = size(m);
    let b = p.budget;
    let d = match p.depth.as_ref() {
        None => 2,
        Some(v) if v == "exact" => 64,
        Some(v) => match v.as_u64() {
            Some(x @ 1..=3) => x as u8,
            _ => return Err("depth"),
        },
    };
    let policy = p.policy.as_deref().unwrap_or("plan");
    let fallback = p.fallback.as_deref().unwrap_or("stop");
    if !matches!(policy, "plan" | "learned" | "greedy" | "inherited")
        || !matches!(fallback, "stop" | "split")
    {
        return Err("unknown mode");
    }
    if matches!(policy, "learned" | "inherited") && prior.is_empty() {
        return Err("source required");
    }
    let mut engine = Search {
        p: &p,
        cache: BTreeMap::new(),
        states: 0,
    };
    let plan = policy == "plan";
    let best = if plan {
        engine.plan(m, b, d)?
    } else {
        Score::default()
    };
    let mut choices = vec![];
    let mut greedy: Option<(usize, usize, u32)> = None;
    let mut inherited: Option<(usize, Count)> = None;
    for a in p.actions(m, b) {
        let mut choice = json!({"q":a.q,"cost":a.cost,"parts":a.parts.iter().map(|&m|size(m)).collect::<Vec<_>>(),"separated":a.pairs});
        if plan {
            let s = engine.force(&a, b, d)?;
            choice["success"] = json!(s.wins);
            choice["cost_sum"] = json!(s.spend);
        }
        if greedy.is_none_or(|(_, pairs, c)| {
            a.pairs * (c as usize) > pairs * (a.cost as usize)
                || (a.pairs * (c as usize) == pairs * (a.cost as usize) && a.cost < c)
        }) {
            greedy = Some((a.q, a.pairs, a.cost))
        }
        if matches!(policy, "learned" | "inherited") {
            let features = if policy == "inherited" {
                vec![(usize::MAX, a.q, 0, 0)]
            } else {
                keys(&a, n, b).to_vec()
            };
            for key in features {
                if let Some(&r) = prior.get(&key) {
                    choice["source"] = json!({"key":key,"success":r.0,"worlds":r.1,"cost_sum":r.2});
                    if inherited.is_none_or(|(_, t)| {
                        let wins = r.0 as u128 * t.1 as u128;
                        let old = t.0 as u128 * r.1 as u128;
                        wins > old
                            || (wins == old
                                && (r.2 as u128 * t.1 as u128) < t.2 as u128 * r.1 as u128)
                    }) {
                        inherited = Some((a.q, r));
                    }
                    break;
                }
            }
        }
        choices.push(choice);
    }
    let split = greedy.map(|r| r.0);
    let direct = match policy {
        "plan" => best.next,
        "learned" | "inherited" => inherited.map(|r| r.0),
        _ => split,
    };
    let next = if fallback == "split" {
        direct.or(split)
    } else {
        direct
    };
    let reason = if n == 0 {
        "contradiction"
    } else if n == 1 {
        "identified"
    } else if direct.is_some() {
        policy
    } else if next.is_some() {
        "fallback_split"
    } else if choices.is_empty() {
        if p.actions(m, u32::MAX).is_empty() {
            "no_distinguishing_probe"
        } else {
            "budget"
        }
    } else if plan {
        "unreachable"
    } else {
        "unseen_shape"
    };
    Ok(
        json!({"ok":true,"next":next,"reason":reason,"policy":policy,"survivors":(0..p.rows.len()).filter(|h|m>>h&1==1).collect::<Vec<_>>(),"choices":choices,
 "success":plan.then_some(best.wins),"cost_sum":plan.then_some(best.spend),"plan_next":best.next,"states":engine.states}),
    )
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let train_panels: Vec<Panel> = match std::env::args_os().nth(1) {
        Some(path) => serde_json::from_slice(&std::fs::read(path)?)?,
        None => vec![],
    };
    let (prior, work) = train(&train_panels)?;
    for line in io::stdin().lock().lines() {
        let r = serde_json::from_str(&line?)
            .map_err(|_| "invalid panel")
            .and_then(|p| decide(p, &prior))
            .map(|mut r| {
                r["train_states"] = json!(work);
                r
            });
        println!("{}", r.unwrap_or_else(|e| json!({"ok":false,"error":e})));
    }
    Ok(())
}
