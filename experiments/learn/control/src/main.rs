mod peers;
mod wait;
use knotrail::{ordered2::*, Id, Pin};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::BTreeMap,
    io::{self, BufRead},
    path::Path,
};
type R<T> = Result<T, Box<dyn std::error::Error>>;
fn hex(p: Pin) -> String {
    p.iter().map(|x| format!("{x:02x}")).collect()
}
const BRANCH: &str = "control";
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
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Training {
    times: Vec<u64>,
    signals: Vec<Vec<u8>>,
}
fn valid(g: &[u8]) -> bool {
    g.len() == 96
        && g.iter().all(|&x| {
            x < 128
                && (0..2).all(|i| {
                    let dup = x & (8 << i) != 0;
                    (x & (32 << i) == 0 || dup) && (!dup || ((x & 1 != 0) == (x & (2 << i) != 0)))
                })
        })
}
fn evidence(data: &Training) -> R<Vec<Edit>> {
    if data.times.is_empty()
        || data.times.len() > 512
        || data.signals.is_empty()
        || data.signals.len() > 256
        || !data.signals.iter().all(|s| valid(s))
    {
        return Err("invalid teaching episodes".into());
    }
    let mut e = vec![
        attrs(1, "Teaching", &[])?,
        attrs(2, "Weak", &[])?,
        attrs(3, "Useful", &[])?,
    ];
    let mut g = vec![];
    for x in 0..128 {
        let flag = |i: u32| ((x as i64) >> i) & 1;
        e.push(attrs(
            100 + x,
            "Observation",
            &[
                ("primary", flag(0)),
                ("left", flag(1)),
                ("right", flag(2)),
                ("leftCopy", flag(3)),
                ("rightCopy", flag(4)),
                ("leftShared", flag(5)),
                ("rightShared", flag(6)),
            ],
        )?);
    }
    for (i, &s) in data.times.iter().enumerate() {
        let id = 1000 + i as Id;
        e.push(attrs(id, "Recovery", &[])?);
        g.push((id, "Duration"));
        let steps = (0..64)
            .map(|t| (2 + ((s >> t) & 1) as Id, "Step"))
            .collect::<Vec<_>>();
        e.push(row(id, &steps)?)
    }
    for (i, s) in data.signals.iter().enumerate() {
        let id = 2000 + i as Id;
        e.push(attrs(id, "Corroboration", &[])?);
        g.push((id, "Signals"));
        let steps = s
            .iter()
            .map(|&x| (100 + x as Id, "Step"))
            .collect::<Vec<_>>();
        e.push(row(id, &steps)?)
    }
    e.push(row(1, &g)?);
    Ok(e)
}
fn teach(g: &Graph) -> R<Vec<Edit>> {
    let mut a = vec![];
    let mut b = vec![];
    for u in g.row(1)?.uses() {
        let steps = g.row(u.target)?;
        if u.record.label == "Duration" {
            let mut x = 0u64;
            if steps.uses().len() != 64 {
                return Err("horizon".into());
            }
            for (t, v) in steps.uses().iter().enumerate() {
                if g.get(v.target)?.record.label == "Useful" {
                    x |= 1u64 << t
                }
            }
            a.push(x);
        } else {
            let mut s = vec![];
            for v in steps.uses() {
                let rec = g.get(v.target)?.record;
                let mut x = 0u8;
                for (i, k) in [
                    "primary",
                    "left",
                    "right",
                    "leftCopy",
                    "rightCopy",
                    "leftShared",
                    "rightShared",
                ]
                .iter()
                .enumerate()
                {
                    x |= (int(rec, k)? as u8) << i;
                }
                s.push(x)
            }
            b.push(s)
        }
    }
    let fit = wait::learn(&a);
    let (r, trials) = peers::learn(&b);
    let mut e = vec![attrs(
        5,
        "Control",
        &[
            ("conditional", fit.scores[0]),
            ("fixed", fit.scores[1]),
            ("reserved", fit.scores[2]),
            ("branchSteps", fit.branching_steps as i64),
            ("fixedSteps", fit.fixed_steps as i64),
        ],
    )?];
    let mut refs = vec![(1, "Evidence")];
    for (j, (label, tr)) in [
        ("Adaptive", fit.adaptive),
        ("Fixed", fit.best),
        ("Constrained", fit.constrained),
    ]
    .iter()
    .enumerate()
    {
        let root = 10 + j as Id * 10;
        refs.push((root, *label));
        for (i, &t) in tr.iter().enumerate() {
            let id = root + i as Id;
            e.push(attrs(id, "Audit", &[("time", t as i64)])?);
            if i < 3 {
                let l = root + 2 * i as Id + 1;
                e.push(row(id, &[(l, "Weak"), (l + 1, "Useful")])?)
            }
        }
    }
    for (j, (p, value)) in trials.iter().enumerate() {
        let id = 300 + j as Id;
        e.push(attrs(
            id,
            "Judge",
            &[
                ("memory", p.memory as i64),
                ("interval", p.interval as i64),
                ("score", *value),
            ],
        )?);
        refs.push((id, if *p == r { "Selected" } else { "Alternative" }));
    }
    e.push(row(5, &refs)?);
    Ok(e)
}
fn read(g: &Graph) -> R<(wait::Fit, peers::Rule)> {
    let r = g.get(5)?.record;
    let link = |id: Id, k: &str| -> R<Id> {
        g.row(id)?
            .uses()
            .iter()
            .find(|x| x.record.label == k)
            .map(|x| x.target)
            .ok_or("edge".into())
    };
    let tree = |label: &str| -> R<wait::Tree> {
        let mut ids = [0; 7];
        ids[0] = link(5, label)?;
        let mut tr = [0; 7];
        for i in 0..7 {
            let id = ids[i];
            tr[i] = int(g.get(id)?.record, "time")? as usize;
            if i < 3 {
                ids[2 * i + 1] = link(id, "Weak")?;
                ids[2 * i + 2] = link(id, "Useful")?;
            }
        }
        Ok(tr)
    };
    let p = g.get(link(5, "Selected")?)?.record;
    Ok((
        wait::Fit {
            adaptive: tree("Adaptive")?,
            best: tree("Fixed")?,
            constrained: tree("Constrained")?,
            scores: [
                int(r, "conditional")?,
                int(r, "fixed")?,
                int(r, "reserved")?,
            ],
            branching_steps: int(r, "branchSteps")? as u64,
            fixed_steps: int(r, "fixedSteps")? as u64,
        },
        peers::Rule {
            memory: int(p, "memory")? as usize,
            interval: int(p, "interval")? as usize,
        },
    ))
}
fn save(path: &Path, data: &Training) -> R<Pin> {
    if path.try_exists()? {
        return Err("requires new path".into());
    }
    let mut s = Store::new();
    let c = commit(&s, &[], &evidence(data)?)?;
    let parent = c.clone().admit(&mut s)?;
    let d = commit(&s, &[parent], &teach(&Graph::open(&s, parent)?)?)?;
    let mut repo = Repository::create(path, Durability::Device)?;
    repo.publish(BRANCH, &c, &[])?;
    repo.publish(BRANCH, &d, &[])?;
    let q = d.clone().admit(&mut s)?;
    // Optional research branch. Only the frozen programme meets this precondition.
    if read(&Graph::open(&s, q)?)?.0.adaptive == [28, 32, 40, 36, 48, 44, 52] {
        let alt = commit(&s, &[q], &[attrs(13, "Audit", &[("time", 56)])?])?;
        let future = alt.clone().admit(&mut s)?;
        repo.branch_at("reserve", q, &s)?;
        repo.publish("reserve", &alt, &[])?;
        let back = commit(&s, &[future], &[attrs(13, "Audit", &[("time", 36)])?])?;
        repo.branch_at("restored", future, &s)?;
        repo.publish("restored", &back, &[])?;
    }
    Ok(d.pin())
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Req {
    Fit {
        data: Training,
    },
    Read,
    Different {
        rows: Vec<Vec<u8>>,
    },
    Fork {
        rows: Vec<u64>,
    },
    Waiting {
        rows: Vec<u64>,
    },
    Sources {
        rows: Vec<Vec<u8>>,
    },
    Next {
        observations: Vec<bool>,
    },
    Compare {
        baseline: Vec<(String, Option<f64>)>,
        proposals: BTreeMap<String, Vec<Option<f64>>>,
    },
}
fn main() -> R<()> {
    let args: Vec<_> = std::env::args().collect();
    let path = Path::new(args.get(1).ok_or("path")?);
    let mut lines = io::stdin().lock().lines();
    if args.len() == 2 {
        let Req::Fit { data } = serde_json::from_str(&lines.next().ok_or("fit")??)? else {
            return Err("fit".into());
        };
        println!("{}", hex(save(path, &data)?));
        return Ok(());
    }
    let repo = Repository::open(path, Durability::Device)?;
    let head = repo.head(BRANCH)?.ok_or("head")?;
    if hex(head) != args[2] {
        return Err("stale pin".into());
    }
    let s = repo.load(Verify::Now)?;
    let g = Graph::open(&s, head)?;
    let [p] = g.parents()?[..] else {
        return Err("parent".into());
    };
    if args.get(3).is_some_and(|s| s == "verify")
        && commit(&s, &[p], &teach(&Graph::open(&s, p)?)?)?.pin() != head
    {
        return Err("cannot reproduce".into());
    }
    let (w, r) = read(&g)?;
    for l in lines {
        let resp = match serde_json::from_str::<Req>(&l?)? {
            Req::Read => json!({"pin":hex(head),"evidence":hex(p),"tree":w,"rule":r}),
            Req::Fork { rows } => {
                let q = repo.head("reserve")?.ok_or("unsupported")?;
                let z = repo.head("restored")?.ok_or("no restore")?;
                let alt = Graph::open(&s, q)?;
                let back = Graph::open(&s, z)?;
                let (edited, peer) = read(&alt)?;
                let mut original = w.adaptive;
                original[3] = 56;
                if edited.adaptive != original
                    || edited.best != w.best
                    || edited.constrained != w.constrained
                    || peer != r
                    || back.state() != g.state()
                    || back.commit() == head
                    || alt.parents()?[..] != [head]
                    || back.parents()?[..] != [q]
                {
                    return Err("branch verification".into());
                }
                let restored = read(&back)?.0;
                let mut out = vec![];
                for (i, x) in rows.into_iter().enumerate() {
                    let run = |tree| wait::play(x, Some(tree), false, true, i % 2 == 1);
                    let first = run(&w.adaptive);
                    let changed = run(&edited.adaptive);
                    if first != run(&restored.adaptive) {
                        return Err("drift".into());
                    }
                    out.push([first, changed])
                }
                json!({"variant":hex(q),"restored":hex(z),"pairs":out})
            }
            Req::Waiting { rows } => json!(rows
                .iter()
                .enumerate()
                .map(|(j, &x)| wait::test(x, &w, j % 2 == 1))
                .collect::<Vec<_>>()),
            Req::Different { rows } => {
                if !rows.iter().all(|x| valid(x)) {
                    return Err("invalid".into());
                }
                json!(rows
                    .iter()
                    .map(|s| [
                        peers::run(s, r, peers::Policy::Different),
                        peers::run(
                            s,
                            peers::Rule { interval: 8, ..r },
                            peers::Policy::Different
                        )
                    ])
                    .collect::<Vec<_>>())
            }
            Req::Sources { rows } => {
                if !rows.iter().all(|x| valid(x)) {
                    return Err("invalid sources".into());
                }
                json!(rows.iter().map(|x| peers::test(x, r)).collect::<Vec<_>>())
            }
            Req::Next { observations } => {
                if observations.len() > 3 {
                    return Err("budget".into());
                }
                let i = observations
                    .into_iter()
                    .fold(0, |i, x| 2 * i + 1 + x as usize);
                json!({"next":w.adaptive.get(i)})
            }
            Req::Compare {
                baseline,
                proposals,
            } => {
                let mut out = json!({});
                for (k, values) in proposals {
                    if values.len() != baseline.len() {
                        return Err("coverage".into());
                    }
                    let paired = baseline
                        .iter()
                        .zip(values)
                        .map(|((id, _), v)| (id.clone(), v))
                        .collect::<Vec<_>>();
                    out[k] = json!(knotrail_learn::qualify_scores(&baseline, &paired)?)
                }
                out
            }
            Req::Fit { .. } => return Err("immutable".into()),
        };
        println!("{resp}");
    }
    Ok(())
}
