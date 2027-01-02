mod recovery;
mod source;
use knotrail::{ordered2::*, Id, Pin};
use learn_persistence::{Model, R};
use recovery::Event;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as J};
use source::{Arm, Offer, Rule};
use std::{
    collections::BTreeMap,
    io::{self, BufRead},
    path::Path,
};
const BRANCH: &str = "reliability";
fn hex(p: Pin) -> String {
    p.iter().map(|x| format!("{x:02x}")).collect()
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Training {
    sources: Vec<Vec<Offer>>,
    recovery: Vec<Vec<i64>>,
}
#[derive(Serialize)]
struct Policy {
    source: Rule,
    stopping: BTreeMap<usize, u8>,
    schedules: BTreeMap<usize, [usize; 2]>,
}
fn valid(o: &Offer) -> bool {
    o.target.abs_diff(0) == 1
        && o.signs.iter().all(|v| v.abs_diff(0) == 1)
        && o.band.iter().chain(&o.fees).all(|v| (0..=1000).contains(v))
        && (0..3).all(|i| (0..i).all(|j| o.roots[i] != o.roots[j] || o.signs[i] == o.signs[j]))
}
fn int(r: Record<'_>, key: &str) -> R<i64> {
    if let Some(Value::Int(i)) = r.get(key) {
        Ok(i)
    } else {
        Err("property".into())
    }
}
fn attrs(id: Id, tag: &str, props: &[(&str, i64)]) -> R<Edit> {
    let v = props
        .iter()
        .map(|&(k, x)| (k, Value::Int(x)))
        .collect::<Vec<_>>();
    Ok(Edit::PutNode(id, Body::new(tag, id, &v)?))
}
fn row(id: Id, refs: &[(Id, &str)]) -> R<Edit> {
    let e = refs
        .iter()
        .enumerate()
        .map(|(i, &(target, role))| -> R<EdgeDecl> {
            let id = id * 4096 + i as Id;
            Ok(EdgeDecl {
                id,
                target,
                port: 0,
                weight: 1.,
                body: Body::new(role, id, &[])?,
            })
        })
        .collect::<R<_>>()?;
    Ok(Edit::SetRow(id, e))
}
fn evidence(t: &Training) -> R<Vec<Edit>> {
    if t.sources.is_empty() || t.recovery.is_empty() || t.sources.len() + t.recovery.len() > 1024 {
        return Err("populations".into());
    }
    let mut e = vec![attrs(1, "Teaching", &[])?];
    let mut refs = vec![];
    let mut next = 10000;
    for g in &t.sources {
        if g.is_empty() || g.len() > 128 || !g.iter().all(valid) {
            return Err("source stream".into());
        }
        let id = next;
        next += 1;
        refs.push((id, "Source"));
        e.push(attrs(id, "Session", &[])?);
        let mut steps = vec![];
        for o in g {
            let [a, b, c] = o.signs;
            let [x, y, z] = o.roots;
            let [i, j, k] = o.band;
            let [u, v, w] = o.fees;
            e.push(attrs(
                next,
                "Sale",
                &[
                    ("a", a),
                    ("b", b),
                    ("c", c),
                    ("ra", x),
                    ("rb", y),
                    ("rc", z),
                    ("ba", i),
                    ("bb", j),
                    ("bc", k),
                    ("fa", u),
                    ("fb", v),
                    ("fc", w),
                    ("target", o.target),
                ],
            )?);
            steps.push((next, "Step"));
            next += 1;
        }
        e.push(row(id, &steps)?)
    }
    for g in &t.recovery {
        if !(3..=64).contains(&g.len()) || !g.iter().all(|x| x.abs_diff(0) == 1) {
            return Err("recovery stream".into());
        }
        let id = next;
        next += 1;
        refs.push((id, "Recovery"));
        e.push(attrs(id, "Dormant", &[])?);
        let mut steps = vec![];
        for &v in g {
            e.push(attrs(next, "Assessment", &[("sign", v)])?);
            steps.push((next, "Observation"));
            next += 1;
        }
        e.push(row(id, &steps)?)
    }
    e.push(row(1, &refs)?);
    Ok(e)
}
fn training(g: &Graph) -> R<Training> {
    let mut sources = vec![];
    let mut recovery = vec![];
    for u in g.row(1)?.uses() {
        let steps = g.row(u.target)?;
        if u.record.label == "Source" {
            let mut seq = vec![];
            for v in steps.uses() {
                let r = g.get(v.target)?.record;
                let fields = |[a, b, c]: [&str; 3]| -> R<[i64; 3]> {
                    Ok([int(r, a)?, int(r, b)?, int(r, c)?])
                };
                seq.push(Offer {
                    target: int(r, "target")?,
                    signs: fields(["a", "b", "c"])?,
                    roots: fields(["ra", "rb", "rc"])?,
                    band: fields(["ba", "bb", "bc"])?,
                    fees: fields(["fa", "fb", "fc"])?,
                });
            }
            sources.push(seq)
        } else {
            recovery.push(
                steps
                    .uses()
                    .iter()
                    .map(|v| int(g.get(v.target)?.record, "sign"))
                    .collect::<R<_>>()?,
            );
        }
    }
    Ok(Training { sources, recovery })
}
fn learn(t: &Training) -> R<(Vec<Edit>, Policy)> {
    let mut e = vec![attrs(2, "Selection", &[("correct", 40), ("wrong", -80)])?];
    let mut refs = vec![(1, "Evidence")];
    let mut top = i64::MIN;
    let mut source = None;
    let mut winner = 0;
    for (j, r) in source::rules().into_iter().enumerate() {
        let v = t
            .sources
            .iter()
            .map(|g| source::run(g, Arm::Adaptive(r), false).0.net)
            .sum();
        let id = 10 + j as Id;
        e.push(attrs(
            id,
            "SourceRule",
            &[
                ("memory", r.memory as i64),
                ("revisit", r.revisit as i64),
                ("invert", r.invert as i64),
                ("pair", r.pair as i64),
                ("score", v),
            ],
        )?);
        refs.push((id, "Candidate"));
        if v > top {
            top = v;
            source = Some(r);
            winner = id
        }
    }
    refs.push((winner, "Chosen"));
    let mut gs: BTreeMap<usize, Vec<Vec<Event>>> = BTreeMap::new();
    for g in &t.recovery {
        gs.entry(g.len()).or_default().push(
            g.iter()
                .map(|&x| Event {
                    earned: if x > 0 { 4. } else { -8. },
                    useful: x > 0,
                })
                .collect(),
        );
    }
    let mut stopping = BTreeMap::new();
    let mut schedules = BTreeMap::new();
    let mut next = 200000;
    for (n, grp) in gs {
        let (w, scores) = recovery::best(&grp);
        let root = 100 + n as Id;
        refs.push((root, "Timing"));
        e.push(attrs(
            root,
            "Schedule",
            &[("length", n as i64), ("price", 1)],
        )?);
        let mut attempts = vec![];
        for (p, v) in scores {
            e.push(attrs(
                next,
                "Trial",
                &[
                    ("first", p[0] as i64),
                    ("second", p[1] as i64),
                    ("value", v),
                ],
            )?);
            attempts.push((next, if p == w { "Selected" } else { "Other" }));
            next += 1;
        }
        let mut top = i64::MIN;
        let mut mask = 0;
        for m in 0..4u8 {
            let score = grp
                .iter()
                .map(|s| recovery::conditional(s, w, 1., m).net as i64)
                .sum::<i64>();
            if score > top {
                top = score;
                mask = m;
            }
            attempts.push((next, "StopCandidate"));
            e.push(attrs(
                next,
                "Conditional",
                &[("mask", m as i64), ("score", score)],
            )?);
            next += 1;
        }
        attempts.push((next - 4 + mask as Id, "StopWinner"));
        stopping.insert(n, mask);
        e.push(row(root, &attempts)?);
        schedules.insert(n, w);
    }
    e.push(row(2, &refs)?);
    Ok((
        e,
        Policy {
            source: source.ok_or("no winner")?,
            schedules,
            stopping,
        },
    ))
}
fn fit(path: &Path, t: &Training) -> R<String> {
    if path.try_exists()? {
        return Err("fresh database required".into());
    }
    let mut s = Store::new();
    let c = commit(&s, &[], &evidence(t)?)?;
    let p = c.clone().admit(&mut s)?;
    let (edits, _) = learn(&training(&Graph::open(&s, p)?)?)?;
    let d = commit(&s, &[p], &edits)?;
    let mut repo = Repository::create(path, Durability::Device)?;
    repo.publish(BRANCH, &c, &[])?;
    repo.publish(BRANCH, &d, &[])?;
    Ok(hex(d.pin()))
}
fn load(path: &Path, pin: &str) -> R<Policy> {
    let repo = Repository::open(path, Durability::Device)?;
    let head = repo.head(BRANCH)?.ok_or("empty")?;
    if hex(head) != pin {
        return Err("wrong pin".into());
    }
    let s = repo.load(Verify::Now)?;
    let g = Graph::open(&s, head)?;
    let [p] = g.parents()?[..] else {
        return Err("unknown lineage".into());
    };
    let t = training(&Graph::open(&s, p)?)?;
    let (edits, policy) = learn(&t)?;
    if commit(&s, &[], &evidence(&t)?)?.pin() != p || commit(&s, &[p], &edits)?.pin() != head {
        return Err("replay".into());
    }
    Ok(policy)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields, tag = "op", rename_all = "lowercase")]
enum Request {
    Next {
        pin: String,
        history: Vec<source::Seen>,
        roots: [i64; 3],
        band: [i64; 3],
    },
    Resume {
        pin: String,
        n: usize,
        observations: Vec<Option<bool>>,
        conditional: bool,
    },
    Fit {
        data: Training,
    },
    Read {
        pin: String,
    },
    Recovery {
        pin: String,
        events: Vec<Event>,
        fee: f64,
    },
    Sources {
        pin: String,
        rows: Vec<Offer>,
        trace: bool,
    },
}
fn run(req: Request, db: &Path, cache: &mut Option<(String, Policy)>, inc: &Option<Model>) -> R<J> {
    let p = match req {
        Request::Fit { ref data } => fit(db, data)?,
        Request::Next { ref pin, .. }
        | Request::Resume { ref pin, .. }
        | Request::Read { ref pin }
        | Request::Recovery { ref pin, .. }
        | Request::Sources { ref pin, .. } => pin.clone(),
    };
    if cache.is_none() {
        *cache = Some((p.clone(), load(db, &p)?))
    }
    let (pin, m) = cache.as_ref().unwrap();
    if *pin != p {
        return Err("wrong pin".into());
    }
    match req {
        Request::Next {
            history,
            roots,
            band,
            ..
        } => Ok(json!({"pin":p,"offer":source::next(m.source,&history,roots,band)?})),
        Request::Resume {
            n,
            observations,
            conditional,
            ..
        } => {
            let schedule = m.schedules.get(&n).ok_or("unsupported duration")?;
            if observations.len() >= n {
                return Err("complete".into());
            }
            let mut active = false;
            for i in 0..=observations.len() {
                let audit = i == schedule[0]
                    || (i == schedule[1]
                        && (!conditional
                            || (m.stopping[&n]
                                >> observations[schedule[0]].ok_or("missing first receipt")?
                                    as u8)
                                & 1
                                == 1));
                let kind = if audit {
                    "audit"
                } else if active {
                    "use"
                } else {
                    "skip"
                };
                if i == observations.len() {
                    return Ok(json!({"pin":p,"action":kind}));
                }
                if (active || audit) != observations[i].is_some() {
                    return Err("missing or unissued feedback".into());
                }
                active = observations[i].unwrap_or(false);
            }
            unreachable!()
        }
        Request::Recovery { events, fee, .. } => {
            if !(0.0..=1000.).contains(&fee) || events.iter().any(|x| x.earned.abs() > 1e9) {
                return Err("reward".into());
            }
            let plan = *m.schedules.get(&events.len()).ok_or("unsupported length")?;
            Ok(
                json!({"pin":p,"schedule":plan,"out":recovery::evaluate(&events,plan,fee,m.stopping[&events.len()])}),
            )
        }
        Request::Sources { rows, trace, .. } => {
            if rows.is_empty() || rows.len() > 128 || !rows.iter().all(valid) {
                return Err("unusable rows".into());
            }
            let r = m.source;
            let mut results = json!({});
            for (k, rule) in [
                ("selected", r),
                ("invert", Rule { invert: true, ..r }),
                (
                    "short_flip",
                    Rule {
                        memory: 6,
                        invert: true,
                        ..r
                    },
                ),
                ("blind", Rule { aware: false, ..r }),
                ("no_pair", Rule { pair: false, ..r }),
                ("no_flip", Rule { invert: false, ..r }),
                ("no_refresh", Rule { revisit: 0, ..r }),
                ("keep_buying", Rule { stop: false, ..r }),
                ("corroborate", Rule { pair: true, ..r }),
                (
                    "corroborate_blind",
                    Rule {
                        pair: true,
                        aware: false,
                        ..r
                    },
                ),
            ] {
                let (t, log) = source::run(&rows, Arm::Adaptive(rule), trace && k == "selected");
                results[k] = json!(t);
                if !log.is_empty() {
                    results["trace"] = json!(log);
                }
            }
            for i in 0..3 {
                results[format!("fixed{i}")] = json!(source::run(&rows, Arm::Fixed(i), false).0);
                if let Some(b) = inc {
                    results[format!("inc{i}")] =
                        json!(source::run(&rows, Arm::Incumbent(b, i), false).0);
                }
            }
            results["off"] = json!(source::run(&rows, Arm::Off, false).0);
            Ok(json!({"pin":p,"out":results}))
        }
        _ => Ok(json!({"pin":p,"policy":m})),
    }
}
fn main() -> R<()> {
    let args: Vec<_> = std::env::args().collect();
    if !matches!(args.len(), 2 | 4) {
        return Err("DB [INCUMBENT PIN]".into());
    }
    let inc = if args.len() == 4 {
        let repo = Repository::open(Path::new(&args[2]), Durability::Device)?;
        let s = repo.load(Verify::Now)?;
        let p = repo.head("persistence")?.ok_or("missing incumbent")?;
        if hex(p) != args[3] {
            return Err("incumbent pin".into());
        }
        Some(learn_persistence::open(&Graph::open(&s, p)?)?)
    } else {
        None
    };
    let mut cache = None;
    for l in io::stdin().lock().lines() {
        let r = serde_json::from_str(&l?)
            .map_err(Into::into)
            .and_then(|r| run(r, Path::new(&args[1]), &mut cache, &inc));
        println!("{}", r.unwrap_or_else(|e| json!({"error":e.to_string()})))
    }
    Ok(())
}
