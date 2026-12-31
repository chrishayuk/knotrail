//! Variable-length observation bindings. Research only. One cold transaction per request.
use knotrail::{ordered2::*, Id, Pin};
use knotrail_learn::replay::reopen;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as J};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, BufRead},
    path::Path,
};
#[allow(dead_code)]
#[path = "invent/language.rs"]
mod language;
use language::{execute, library, Term};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const BR: &str = "bind/research";
const LIB: &str = "f1e83aa7b9e8f6f60b2516fdd6bf789c41ddab1a3cc2c8b870239a1bf3857dc9";
const MAX: u64 = 100_000_000;
type Vocabulary = BTreeSet<i64>;
#[derive(Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
struct Story {
    id: u64,
    seq: Vec<i64>,
    obs: Vec<(Vec<i64>, i64)>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    seq: Vec<i64>,
    query: Vec<i64>,
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Fit {
        source: String,
        fit: Vec<Story>,
        check: Vec<Story>,
        limit: u64,
        #[serde(default)]
        raw: bool,
    },
    Read {
        pin: String,
    },
    Audit {
        pin: String,
        rows: Vec<Row>,
        cut: Option<Id>,
    },
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize)]
struct Scan {
    offset: i64,
    skip: bool,
    port: Option<usize>,
}
#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
struct Rule {
    anchor: i64,
    left: Scan,
    right: Scan,
    gate: Option<Scan>,
}
#[derive(Default, Serialize)]
struct Cost {
    trials: u64,
    rows: u64,
    steps: u64,
    calls: u64,
    visits: u64,
    checks: u64,
}
impl Cost {
    fn call(&mut self, f: &Term, x: i64, y: i64) -> Result<i64> {
        let (z, n) = execute(f, x, y);
        self.calls += 1;
        self.visits += u64::from(n);
        if self.visits > MAX {
            return Err("visit_limit".into());
        }
        z.ok_or_else(|| "execution refused".into())
    }
}
fn locate(seq: &[i64], anchor: i64) -> Option<usize> {
    let mut hits = seq.iter().enumerate().filter(|(_, x)| **x == anchor);
    let (i, _) = hits.next()?;
    hits.next().is_none().then_some(i)
}
struct Env<'a> {
    v: &'a Vocabulary,
    lib: &'a [Term],
}
impl Rule {
    fn evaluate(
        &self,
        e: &Env,
        seq: &[i64],
        q: &[i64],
        pos: usize,
        c: &mut Cost,
    ) -> Result<Option<(i64, Vec<usize>)>> {
        c.rows += 1;
        let mut at = vec![];
        let mut values = vec![];
        for scan in [Some(self.left), Some(self.right), self.gate]
            .into_iter()
            .flatten()
        {
            let mut i = pos as i64;
            let mut n = scan.offset.abs();
            while n > 0 {
                i += scan.offset.signum();
                c.steps += 1;
                let Some(x) = seq.get(i as usize) else {
                    return Ok(None);
                };
                if !scan.skip || !e.v.contains(x) {
                    n -= 1
                }
            }
            let j = i as usize;
            at.push(j);
            values.push(if let Some(k) = scan.port {
                c.call(&e.lib[0], seq[j], *q.get(k).ok_or("port")?)?
            } else {
                seq[j]
            });
        }
        let mut z = c.call(&e.lib[1], values[0], values[1])?;
        if self.gate.is_some() {
            z = c.call(&e.lib[2], values[2], z)?
        }
        Ok(Some((z, at)))
    }
    fn exact(&self, e: &Env, examples: &[&Story], c: &mut Cost) -> Result<bool> {
        for s in examples {
            let Some(pos) = locate(&s.seq, self.anchor) else {
                return Ok(false);
            };
            for (q, y) in &s.obs {
                if self.evaluate(e, &s.seq, q, pos, c)?.map(|r| r.0) != Some(*y) {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}
fn validate(fit: &[Story], check: &[Story]) -> Result<usize> {
    let mut seen = BTreeSet::new();
    let w = fit
        .first()
        .and_then(|s| s.obs.first())
        .ok_or("empty")?
        .0
        .len();
    if !matches!(w, 0 | 2) || fit.len() < 2 || check.len() < 2 || fit.len() + check.len() > 256 {
        return Err("size".into());
    }
    for s in fit.iter().chain(check) {
        if !seen.insert(s.id)
            || !(1..=128).contains(&s.seq.len())
            || !(1..=32).contains(&s.obs.len())
            || s.obs.iter().any(|(q, _)| q.len() != w)
        {
            return Err("overlap or shape".into());
        }
    }
    Ok(w)
}
fn recurring(fit: &[Story]) -> Vocabulary {
    let mut n = BTreeMap::new();
    for s in fit {
        for x in s.seq.iter().copied().collect::<Vocabulary>() {
            *n.entry(x).or_insert(0) += 1
        }
    }
    n.into_iter()
        .filter_map(|(x, m)| (m >= 2).then_some(x))
        .collect()
}
fn relevant(data: &[Story], a: i64) -> Vec<&Story> {
    data.iter().filter(|s| s.seq.contains(&a)).collect()
}
fn learn(
    e: &Env,
    fit: &[Story],
    check: &[Story],
    raw: bool,
    limit: u64,
    c: &mut Cost,
) -> Result<Vec<(Rule, bool)>> {
    let w = validate(fit, check)?;
    let mut scans = vec![];
    for offset in [-3, -2, -1, 1, 2, 3] {
        for skip in [false, true] {
            if raw && skip {
                continue;
            }
            for k in 0..w.max(1) {
                scans.push(Scan {
                    offset,
                    skip,
                    port: (w != 0).then_some(k),
                })
            }
        }
    }
    let mut rules = vec![];
    for &anchor in e.v {
        let a = relevant(fit, anchor);
        let b = relevant(check, anchor);
        for &left in &scans {
            for &right in &scans {
                for gate in
                    std::iter::once(None).chain(scans.iter().copied().map(Some).take(if w == 0 {
                        0
                    } else {
                        scans.len()
                    }))
                {
                    c.trials += 1;
                    if c.trials > limit {
                        return Err("trial_limit".into());
                    }
                    let r = Rule {
                        anchor,
                        left,
                        right,
                        gate,
                    };
                    if r.exact(e, &a, c)? {
                        if rules.len() >= 4096 {
                            return Err("match_limit".into());
                        }
                        c.checks += 1;
                        let ok = b.len() >= 2 && r.exact(e, &b, c)?;
                        rules.push((r, ok))
                    }
                }
            }
        }
    }
    Ok(rules)
}
fn hex(p: Pin) -> String {
    p.iter().map(|x| format!("{x:02x}")).collect()
}
#[derive(Default)]
struct Builder {
    eid: Id,
    next: Id,
    edits: Vec<Edit>,
}
impl Builder {
    fn put(&mut self, kind: &str, attrs: &[(&str, Value<'_>)], refs: &[(Id, &str)]) -> Result<Id> {
        self.next += 1;
        let id = self.next;
        self.edits
            .push(Edit::PutNode(id, Body::new(kind, id, attrs)?));
        if !refs.is_empty() {
            let mut edges = vec![];
            for &(target, role) in refs {
                self.eid += 1;
                let k = self.eid;
                edges.push(EdgeDecl {
                    id: k,
                    target,
                    port: 0,
                    weight: 1.,
                    body: Body::new(role, k, &[])?,
                });
            }
            self.edits.push(Edit::SetRow(id, edges));
        }
        Ok(id)
    }
}
fn edges(g: &Graph, i: Id, role: &str) -> Result<Vec<Id>> {
    Ok(g.row(i)?
        .uses()
        .iter()
        .filter(|a| a.record.label == role)
        .map(|e| e.target)
        .collect())
}
fn one(g: &Graph, i: Id, role: &str) -> Result<Id> {
    let a = edges(g, i, role)?;
    if let [v] = a[..] {
        Ok(v)
    } else {
        Err("missing or duplicate edge".into())
    }
}
fn uint(g: &Graph, i: Id, k: &str) -> Result<u64> {
    if let Some(Value::Uint(v)) = g.get(i)?.record.get(k) {
        Ok(v)
    } else {
        Err("uint".into())
    }
}
fn number(g: &Graph, i: Id, k: &str) -> Result<i64> {
    if let Some(Value::Int(v)) = g.get(i)?.record.get(k) {
        Ok(v)
    } else {
        Err("number".into())
    }
}
fn evidence(b: &mut Builder, s: &Story) -> Result<Id> {
    let mut links = vec![];
    for &x in &s.seq {
        links.push((
            b.put("Occurrence", &[("token", Value::Int(x))], &[])?,
            "Next",
        ))
    }
    for (q, y) in &s.obs {
        let mut ports = vec![];
        for &x in q {
            ports.push((
                b.put("Input", &[("value", Value::Int(x))], &[])?,
                "Argument",
            ))
        }
        links.push((
            b.put("Outcome", &[("value", Value::Int(*y))], &ports)?,
            "Observed",
        ));
    }
    b.put("Episode", &[("origin", Value::Uint(s.id))], &links)
}
fn story(g: &Graph, i: Id) -> Result<Story> {
    let seq = edges(g, i, "Next")?
        .into_iter()
        .map(|j| number(g, j, "token"))
        .collect::<Result<Vec<_>>>()?;
    let mut obs = vec![];
    for j in edges(g, i, "Observed")? {
        let q = edges(g, j, "Argument")?
            .into_iter()
            .map(|k| number(g, k, "value"))
            .collect::<Result<Vec<_>>>()?;
        obs.push((q, number(g, j, "value")?))
    }
    Ok(Story {
        id: uint(g, i, "origin")?,
        seq,
        obs,
    })
}
fn publish(
    path: &Path,
    fit: &[Story],
    check: &[Story],
    raw: bool,
    limit: u64,
    lib: &[Term],
) -> Result<Pin> {
    let v = recurring(fit);
    let mut c = Cost::default();
    let rules = learn(&Env { v: &v, lib }, fit, check, raw, limit, &mut c)?;
    let mut b = Builder {
        next: 1,
        ..Default::default()
    };
    let origin = b.put("Library", &[("pin", Value::Text(LIB))], &[])?;
    let mut refs = vec![(origin, "Source")];
    let mut defs = vec![];
    for id in 1..=3 {
        let d = b.put("Definition", &[("id", Value::Uint(id))], &[(origin, "At")])?;
        defs.push(d);
        refs.push((d, "Primitive"));
    }
    let mut evidence_ids = BTreeMap::new();
    for (stories, label) in [(fit, "Teaching"), (check, "Review")] {
        for s in stories {
            let id = evidence(&mut b, s)?;
            evidence_ids.insert(s.id, id);
            refs.push((id, label));
        }
    }
    let mut guards = BTreeMap::new();
    for a in v {
        let source = relevant(fit, a)
            .iter()
            .map(|s| (evidence_ids[&s.id], "Seen"))
            .collect::<Vec<_>>();
        let id = b.put("Unique", &[("token", Value::Int(a))], &source)?;
        guards.insert(a, id);
        refs.push((id, "Recurring"));
    }
    let filter = b.put(
        "IgnoreRecurring",
        &[],
        &guards.values().map(|&n| (n, "Member")).collect::<Vec<_>>(),
    )?;
    refs.push((filter, "Vocabulary"));
    let mut cache = BTreeMap::new();
    for (r, ok) in rules {
        let guard = guards[&r.anchor];
        let mut scan = |a: Scan| -> Result<Id> {
            if let Some(&n) = cache.get(&(guard, a)) {
                return Ok(n);
            }
            let mut links = vec![(guard, "Start")];
            if a.skip {
                links.push((filter, "Exclude"))
            }
            let read = b.put("Select", &[("offset", Value::Int(a.offset))], &links)?;
            let n = if let Some(k) = a.port {
                let port = b.put("Query", &[("index", Value::Uint(k as u64))], &[])?;
                b.put(
                    "Invoke",
                    &[],
                    &[(defs[0], "Program"), (read, "Left"), (port, "Right")],
                )?
            } else {
                read
            };
            cache.insert((guard, a), n);
            Ok(n)
        };
        let left = scan(r.left)?;
        let right = scan(r.right)?;
        let gate = r.gate.map(scan).transpose()?;
        let mut top = b.put(
            "Invoke",
            &[],
            &[(defs[1], "Program"), (left, "Left"), (right, "Right")],
        )?;
        if let Some(i) = gate {
            top = b.put(
                "Invoke",
                &[],
                &[(defs[2], "Program"), (i, "Left"), (top, "Right")],
            )?
        }
        let candidate = b.put("Binding", &[], &[(guard, "Applies"), (top, "Expression")])?;
        let mut witness = vec![(candidate, "Assesses")];
        for s in relevant(check, r.anchor) {
            witness.push((evidence_ids[&s.id], "Checked"))
        }
        let verdict = b.put("Assessment", &[("passed", Value::Bool(ok))], &witness)?;
        let grant = b.put(
            "Permission",
            &[
                ("execute_lab", Value::Bool(ok)),
                ("promote", Value::Bool(false)),
                ("deploy", Value::Bool(false)),
            ],
            &[(verdict, "Requires")],
        )?;
        refs.push((grant, "Alternative"));
    }
    let id = b.put(
        "Enumeration",
        &[
            ("raw", Value::Bool(raw)),
            ("limit", Value::Uint(limit)),
            ("trials", Value::Uint(c.trials)),
            ("calls", Value::Uint(c.calls)),
            ("steps", Value::Uint(c.steps)),
            ("visits", Value::Uint(c.visits)),
            ("rows", Value::Uint(c.rows)),
        ],
        &refs,
    )?;
    b.edits.push(Edit::PutNode(1, Body::new("Study", 1, &[])?));
    b.eid += 1;
    b.edits.push(Edit::SetRow(
        1,
        vec![EdgeDecl {
            id: b.eid,
            target: id,
            port: 0,
            weight: 1.,
            body: Body::new("Version", b.eid, &[])?,
        }],
    ));
    let store = Store::new();
    let c = commit(&store, &[], &b.edits)?;
    let mut r = Repository::create(path, Durability::Device)?;
    Ok(r.publish(BR, &c, &[])?)
}
struct Bound {
    r: Rule,
    grant: Id,
    ok: bool,
    uses: BTreeSet<Id>,
    root: Id,
    reads: Vec<Id>,
}
fn flag(g: &Graph, i: Id, k: &str) -> Result<bool> {
    if let Some(Value::Bool(v)) = g.get(i)?.record.get(k) {
        Ok(v)
    } else {
        Err("flag".into())
    }
}
fn decode(
    g: &Graph,
    grant: Id,
    defs: &[Id],
    guards: &BTreeMap<Id, i64>,
    filter: Id,
) -> Result<Bound> {
    let assessment = one(g, grant, "Requires")?;
    let root = one(g, assessment, "Assesses")?;
    let guard = one(g, root, "Applies")?;
    let top = one(g, root, "Expression")?;
    let ok = flag(g, assessment, "passed")?;
    if ok != flag(g, grant, "execute_lab")?
        || flag(g, grant, "deploy")?
        || flag(g, grant, "promote")?
    {
        return Err("permission".into());
    }
    let mut uses = BTreeSet::from([grant, assessment, root, guard, top]);
    let (sub, gate) = if one(g, top, "Program")? == defs[2] {
        uses.insert(defs[2]);
        (one(g, top, "Right")?, Some(one(g, top, "Left")?))
    } else {
        (top, None)
    };
    if one(g, sub, "Program")? != defs[1] {
        return Err("order".into());
    }
    uses.extend([sub, defs[1]]);
    let mut reads = vec![];
    let mut scan = |n| -> Result<Scan> {
        uses.insert(n);
        let (i, port) = if g.get(n)?.record.label == "Invoke" {
            let q = one(g, n, "Right")?;
            if one(g, n, "Program")? != defs[0] {
                return Err("compare".into());
            }
            uses.extend([defs[0], q]);
            (one(g, n, "Left")?, Some(uint(g, q, "index")? as usize))
        } else {
            (n, None)
        };
        if one(g, i, "Start")? != guard {
            return Err("guard".into());
        }
        uses.insert(i);
        reads.push(i);
        let skip = match edges(g, i, "Exclude")?.as_slice() {
            [] => false,
            [k] if *k == filter => true,
            _ => return Err("filter".into()),
        };
        if skip {
            uses.insert(filter);
        }
        let offset = number(g, i, "offset")?;
        if !matches!(offset,-3..=-1|1..=3) {
            return Err("offset".into());
        }
        Ok(Scan { offset, skip, port })
    };
    let r = Rule {
        anchor: *guards.get(&guard).ok_or("guard")?,
        left: scan(one(g, sub, "Left")?)?,
        right: scan(one(g, sub, "Right")?)?,
        gate: gate.map(scan).transpose()?,
    };
    Ok(Bound {
        r,
        grant,
        ok,
        uses,
        root,
        reads,
    })
}
fn process(source: &Path, path: &Path, req: Request) -> Result<J> {
    let repo = Repository::open(source, Durability::Device)?;
    let start = repo.head("invent")?.ok_or("library")?;
    if hex(start) != LIB {
        return Err("source pin".into());
    }
    let st = repo.load(Verify::Now)?;
    let lib = library(&reopen(&st, LIB)?)?;
    if lib.len() != 3 || lib.iter().any(|r| !r.promoted) {
        return Err("source grants".into());
    }
    let lib = lib.into_iter().map(|a| a.term).collect::<Vec<_>>();
    let (pin, audit) = match req {
        Request::Fit {
            source,
            fit,
            check,
            limit,
            raw,
        } => {
            if path.exists() || source != LIB || !(1..=2_000_000).contains(&limit) {
                return Err("destination, limit or library".into());
            }
            validate(&fit, &check)?;
            (hex(publish(path, &fit, &check, raw, limit, &lib)?), None)
        }
        Request::Read { pin } => (pin, None),
        Request::Audit { pin, rows, cut } => (pin, Some((rows, cut))),
    };
    let model = Repository::open(path, Durability::Device)?;
    let store = model.load(Verify::Now)?;
    let g = &reopen(&store, &pin)?;
    let root = one(g, 1, "Version")?;
    let src = one(g, root, "Source")?;
    if !matches!(g.get(src)?.record.get("pin"),Some(Value::Text(p)) if p==LIB) {
        return Err("source".into());
    }
    let defs = edges(g, root, "Primitive")?;
    if defs.len() != 3 {
        return Err("defs".into());
    }
    for (k, &d) in defs.iter().enumerate() {
        if uint(g, d, "id")? != 1 + k as u64 || one(g, d, "At")? != src {
            return Err("primitive".into());
        }
    }
    let examples = |label| {
        edges(g, root, label)?
            .into_iter()
            .map(|n| story(g, n))
            .collect::<Result<Vec<_>>>()
    };
    let fit = examples("Teaching")?;
    let check = examples("Review")?;
    let w = validate(&fit, &check)?;
    let filter = one(g, root, "Vocabulary")?;
    let mut guards = BTreeMap::new();
    for id in edges(g, filter, "Member")? {
        guards.insert(id, number(g, id, "token")?);
    }
    let v = guards.values().copied().collect::<Vocabulary>();
    if v != recurring(&fit) {
        return Err("changed vocabulary".into());
    }
    let e = Env { v: &v, lib: &lib };
    let mut rules = vec![];
    let mut recheck = Cost::default();
    for id in edges(g, root, "Alternative")? {
        let b = decode(g, id, &defs, &guards, filter)?;
        let rev = relevant(&check, b.r.anchor);
        if !b.r.exact(&e, &relevant(&fit, b.r.anchor), &mut recheck)?
            || b.ok != (rev.len() >= 2 && b.r.exact(&e, &rev, &mut recheck)?)
        {
            return Err("cold recheck".into());
        }
        rules.push(b);
    }
    let mut out = json!({"ok":true,"source":LIB,"pin":pin,"defs":defs,"width":w,"matches":rules.len(),"passed":rules.iter().filter(|b|b.ok).count(),"recheck":recheck,"work":{"trials":uint(g,root,"trials")?,"calls":uint(g,root,"calls")?,"visits":uint(g,root,"visits")?,"rows":uint(g,root,"rows")?,"steps":uint(g,root,"steps")?}});
    if let Some((rows, cut)) = audit {
        if rows.is_empty()
            || rows.len() > 2048
            || rows.len() * rules.len() > 262144
            || rows
                .iter()
                .any(|r| r.query.len() != w || !(1..=128).contains(&r.seq.len()))
        {
            return Err("audit shape".into());
        }
        if let Some(id) = cut {
            if !rules.iter().any(|b| b.uses.contains(&id)) {
                return Err("unknown cut".into());
            }
        }
        let mut trace = vec![];
        let mut cost = Cost::default();
        let mut best = 0;
        let mut probe = None;
        for (k, row) in rows.iter().enumerate() {
            let mut votes = BTreeMap::<i64, u64>::new();
            let mut witnesses = vec![];
            let mut absent = false;
            for b in rules.iter().filter(|b| b.ok) {
                if !row.seq.contains(&b.r.anchor) {
                    continue;
                }
                if cut.is_some_and(|x| b.uses.contains(&x)) {
                    absent = true;
                    continue;
                }
                let Some(pos) = locate(&row.seq, b.r.anchor) else {
                    absent = true;
                    continue;
                };
                let Some((value, positions)) =
                    b.r.evaluate(&e, &row.seq, &row.query, pos, &mut cost)?
                else {
                    absent = true;
                    continue;
                };
                *votes.entry(value).or_default() += 1;
                witnesses.push(json!({"root":b.root,"anchor":pos,"at":positions,"value":value}));
            }
            let n = witnesses.len() as u64;
            let pairs = (n * n - votes.values().map(|a| a * a).sum::<u64>()) / 2;
            if !absent && pairs > best {
                best = pairs;
                probe = Some(k)
            }
            let reason = if absent {
                "incomplete"
            } else if votes.is_empty() {
                "uncovered"
            } else if votes.len() > 1 {
                "split"
            } else {
                "agree"
            };
            let answer = if reason == "agree" {
                votes.keys().next().copied()
            } else {
                None
            };
            trace
                .push(json!({"reason":reason,"answer":answer,"pairs":pairs,"witnesses":witnesses}));
        }
        out["rows"] = json!(trace);
        out["audit"] = json!(cost);
        out["probe"] = json!(probe);
        out["pairs"] = json!(best);
    } else {
        out["alternatives"]=json!(rules.iter().map(|b|json!({"grant":b.grant,"root":b.root,"ok":b.ok,"uses":b.uses,"reads":b.reads,"rule":b.r})).collect::<Vec<_>>());
        out["vocabulary"] = json!(v);
    }
    if repo.head("invent")? != Some(start) || model.head(BR)? != Some(g.commit()) {
        return Err("stale".into());
    }
    Ok(out)
}
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    if args.len() != 3 {
        return Err("bind INVENT_DB MODEL_DB".into());
    }
    for l in io::stdin().lock().lines() {
        let out = serde_json::from_str(&l?)
            .map_err(Into::into)
            .and_then(|q| process(Path::new(&args[1]), Path::new(&args[2]), q));
        println!(
            "{}",
            out.unwrap_or_else(|e| json!({"ok":false,"error":e.to_string()}))
        );
    }
    Ok(())
}
