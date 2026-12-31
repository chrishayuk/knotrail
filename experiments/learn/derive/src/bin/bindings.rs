//! UNIFY-016 (also reads UNIFY-015 models), research-only exhaustive bindings to actual INVENT-001 definitions.
use knotrail::{ordered2::*, Id, Pin};
use knotrail_learn::replay::reopen;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as J};
use std::{
    collections::BTreeMap,
    io::{self, BufRead},
    path::Path,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[allow(dead_code)]
#[path = "invent/language.rs"]
mod language;
use language::{execute, interrupt, library, Term};
const BR: &str = "bindings/lab";
const VISITS: u64 = 200_000_000;
const MATCHES: usize = 8192;
fn hex(p: Pin) -> String {
    p.iter().map(|x| format!("{x:02x}")).collect()
}
type Lesson = (Vec<i64>, i64);
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Fit {
        source: String,
        ids: Vec<Id>,
        depth: usize,
        calls: usize,
        lessons: Vec<Lesson>,
        limit: u64,
    },
    Read {
        pin: String,
    },
    Audit {
        pin: String,
        rows: Vec<Vec<i64>>,
        cut: Option<Id>,
    },
    Predict {
        pin: String,
        rows: Vec<Vec<i64>>,
        cut: Option<Id>,
    },
}
#[derive(Default, Serialize)]
struct Cost {
    trials: u64,
    rows: u64,
    calls: u64,
    visits: u64,
    refusals: u64,
}
#[derive(Clone, Serialize, Debug, PartialEq)]
#[serde(untagged)]
enum Tree {
    Input(usize),
    Call(Id, Box<Tree>, Box<Tree>),
}
#[derive(Default)]
struct Memo {
    values: BTreeMap<(Id, i64, i64), Option<i64>>,
    work: Cost,
    hits: u64,
}
impl Tree {
    // Scoped to this library pin, intervention and request. Leaves are never cached.
    fn replay(&self, x: &[i64], lib: &[Term], memo: &mut Memo) -> Result<Option<i64>> {
        let Tree::Call(id, l, r) = self else {
            return self.eval(x, lib, &mut memo.work);
        };
        let Some(a) = l.replay(x, lib, memo)? else {
            return Ok(None);
        };
        let Some(b) = r.replay(x, lib, memo)? else {
            return Ok(None);
        };
        let key = (*id, a, b);
        if let Some(y) = memo.values.get(&key) {
            memo.hits += 1;
            return Ok(*y);
        }
        let f = lib
            .get(id.checked_sub(1).ok_or("reference")? as usize)
            .ok_or("reference")?;
        let (y, v) = execute(f, a, b);
        memo.work.calls += 1;
        memo.work.visits += u64::from(v);
        memo.work.refusals += u64::from(y.is_none());
        memo.values.insert(key, y);
        Ok(y)
    }
    fn eval(&self, x: &[i64], lib: &[Term], work: &mut Cost) -> Result<Option<i64>> {
        match self {
            Tree::Input(i) => Ok(Some(*x.get(*i).ok_or("input reference")?)),
            Tree::Call(id, l, r) => {
                let Some(a) = l.eval(x, lib, work)? else {
                    return Ok(None);
                };
                let Some(b) = r.eval(x, lib, work)? else {
                    return Ok(None);
                };
                let f = lib
                    .get(id.checked_sub(1).ok_or("definition reference")? as usize)
                    .ok_or("definition reference")?;
                let (y, v) = execute(f, a, b);
                work.calls += 1;
                work.visits += u64::from(v);
                work.refusals += u64::from(y.is_none());
                Ok(y)
            }
        }
    }
    fn advance(&mut self, width: usize, ids: &[Id]) -> bool {
        match self {
            Tree::Input(i) => {
                *i = (*i + 1) % width;
                *i != 0
            }
            Tree::Call(id, l, r) => {
                if r.advance(width, ids) || l.advance(width, ids) {
                    return true;
                }
                let i = (ids.binary_search(id).unwrap() + 1) % ids.len();
                *id = ids[i];
                i != 0
            }
        }
    }
}
fn shapes(calls: usize, depth: usize, id: Id) -> Vec<Tree> {
    if calls == 0 {
        return vec![Tree::Input(0)];
    }
    if depth == 0 {
        return vec![];
    }
    let mut out = vec![];
    for i in 0..calls {
        for a in shapes(i, depth - 1, id) {
            for b in shapes(calls - 1 - i, depth - 1, id) {
                out.push(Tree::Call(id, Box::new(a.clone()), Box::new(b)));
            }
        }
    }
    out
}
struct Search<'a> {
    width: usize,
    depth: usize,
    calls: usize,
    limit: u64,
    ids: &'a [Id],
    lessons: &'a [Lesson],
}
fn search(q: &Search, lib: &[Term]) -> Result<(Cost, Vec<Tree>, Option<&'static str>)> {
    let mut cost = Cost::default();
    let mut fits = vec![];
    for k in 1..=q.calls {
        for mut t in shapes(k, q.depth, q.ids[0]) {
            loop {
                if cost.trials == q.limit {
                    return Ok((cost, fits, Some("trial_limit")));
                }
                cost.trials += 1;
                let mut hit = true;
                for (x, y) in q.lessons {
                    cost.rows += 1;
                    let v = t.eval(x, lib, &mut cost)?;
                    if cost.visits > VISITS {
                        return Ok((cost, fits, Some("visit_limit")));
                    }
                    if v != Some(*y) {
                        hit = false;
                        break;
                    }
                }
                if hit {
                    if fits.len() == MATCHES {
                        return Ok((cost, fits, Some("match_limit")));
                    }
                    fits.push(t.clone())
                }
                if !t.advance(q.width, q.ids) {
                    break;
                }
            }
        }
    }
    Ok((cost, fits, None))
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
    fn emit(&mut self, t: &Tree, vars: &[Id], defs: &BTreeMap<Id, Id>) -> Result<Id> {
        match t {
            Tree::Input(i) => Ok(vars[*i]),
            Tree::Call(id, l, r) => {
                let a = self.emit(l, vars, defs)?;
                let b = self.emit(r, vars, defs)?;
                self.put(
                    "Invoke",
                    &[],
                    &[(defs[id], "Program"), (a, "Left"), (b, "Right")],
                )
            }
        }
    }
}
fn publish(path: &Path, src: &str, q: &Search, work: &Cost, trees: &[Tree]) -> Result<Pin> {
    let mut b = Builder {
        next: 1,
        ..Default::default()
    };
    let origin = b.put("Library", &[("pin", Value::Text(src))], &[])?;
    let mut refs = vec![(origin, "Source")];
    let mut defs = BTreeMap::new();
    for &id in q.ids {
        let d = b.put("Definition", &[("id", Value::Uint(id))], &[(origin, "At")])?;
        defs.insert(id, d);
        refs.push((d, "Eligible"));
    }
    let mut vars = vec![];
    for i in 0..q.width {
        let v = b.put("Input", &[("index", Value::Uint(i as Id))], &[])?;
        vars.push(v);
        refs.push((v, "Port"))
    }
    for (x, y) in q.lessons {
        let mut items = vec![];
        for (v, &a) in vars.iter().zip(x) {
            let field = b.put("Observation", &[("value", Value::Int(a))], &[(*v, "At")])?;
            items.push((field, "Field"));
        }
        refs.push((
            b.put("Lesson", &[("target", Value::Int(*y))], &items)?,
            "Evidence",
        ))
    }
    for t in trees {
        refs.push((b.emit(t, &vars, &defs)?, "Alternative"))
    }
    let p = vec![
        ("depth", Value::Uint(q.depth as Id)),
        ("calls", Value::Uint(q.calls as Id)),
        ("limit", Value::Uint(q.limit)),
        ("trials", Value::Uint(work.trials)),
        ("rows", Value::Uint(work.rows)),
        ("invocations", Value::Uint(work.calls)),
        ("visits", Value::Uint(work.visits)),
        ("refusals", Value::Uint(work.refusals)),
        ("deploy", Value::Bool(false)),
        ("promote", Value::Bool(false)),
    ];
    let id = b.put("Exhaustive", &p, &refs)?;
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
fn decode(g: &Graph, node: Id, vars: &[Id], defs: &BTreeMap<Id, Id>, depth: usize) -> Result<Tree> {
    if let Some(i) = vars.iter().position(|&x| x == node) {
        return Ok(Tree::Input(i));
    }
    if depth == 0 || g.get(node)?.record.label != "Invoke" {
        return Err("call depth".into());
    }
    let id = *defs
        .get(&one(g, node, "Program")?)
        .ok_or("unregistered program")?;
    let child = |k| decode(g, one(g, node, k)?, vars, defs, depth - 1).map(Box::new);
    Ok(Tree::Call(id, child("Left")?, child("Right")?))
}
fn valid(ids: &[Id], lib: &[language::Entry]) -> Result<()> {
    if ids.is_empty()
        || ids.len() > 32
        || ids.windows(2).any(|w| w[0] >= w[1])
        || ids
            .iter()
            .any(|&i| i == 0 || i > lib.len() as Id || !lib[i as usize - 1].promoted)
    {
        return Err("unknown, duplicate or unpromoted definition".into());
    }
    Ok(())
}
fn process(source: &Path, path: &Path, req: Request) -> Result<J> {
    let r = Repository::open(source, Durability::Device)?;
    let pin = r.head("invent")?.ok_or("missing library")?;
    let src = hex(pin);
    let st = r.load(Verify::Now)?;
    let sg = reopen(&st, &src)?;
    let lib = library(&sg)?;
    let terms = lib.iter().map(|e| e.term.clone()).collect::<Vec<_>>();
    let checked = lib.iter().map(|e| e.evidence.len()).sum::<usize>();
    let mut expected = None;
    let audit = matches!(&req, Request::Audit { .. });
    let (model, queries, cut) = match req {
        Request::Fit {
            source,
            mut ids,
            depth,
            calls,
            lessons,
            limit,
        } => {
            if path.exists() || src != source {
                return Err("existing destination or stale library".into());
            }
            ids.sort_unstable();
            valid(&ids, &lib)?;
            let width = lessons.first().ok_or("empty lessons")?.0.len();
            if !(1..=16).contains(&width)
                || lessons.len() > 512
                || lessons.iter().any(|l| l.0.len() != width)
                || !(1..=3).contains(&depth)
                || !(1..=7).contains(&calls)
                || !(1..=10_000_000).contains(&limit)
            {
                return Err("shape or bounds".into());
            }
            let q = Search {
                width,
                depth,
                calls,
                limit,
                ids: &ids,
                lessons: &lessons,
            };
            let (work, trees, end) = search(&q, &terms)?;
            if let Some(reason) = end {
                return Ok(
                    json!({"ok":false,"error":reason,"complete":false,"partial_matches":trees.len(),"work":work,"source":src,"pin":null}),
                );
            }
            if r.head("invent")? != Some(pin) {
                return Err("source changed".into());
            }
            let m = publish(path, &src, &q, &work, &trees)?;
            expected = Some((lessons, trees));
            (hex(m), None, None)
        }
        Request::Read { pin } => (pin, None, None),
        Request::Audit { pin, rows, cut } | Request::Predict { pin, rows, cut } => {
            (pin, Some(rows), cut)
        }
    };
    let repo = Repository::open(path, Durability::Device)?;
    let store = repo.load(Verify::Now)?;
    let g = reopen(&store, &model)?;
    if repo.head(BR)? != Some(g.commit()) {
        return Err("stale model".into());
    }
    let root = one(&g, 1, "Version")?;
    let origin = one(&g, root, "Source")?;
    if !matches!(g.get(origin)?.record.get("pin"),Some(Value::Text(p)) if p==src) {
        return Err("stale library".into());
    }
    let mut defs = BTreeMap::new();
    for n in edges(&g, root, "Eligible")? {
        if one(&g, n, "At")? != origin {
            return Err("wrong source".into());
        }
        defs.insert(n, uint(&g, n, "id")?);
    }
    let ids = defs.values().copied().collect::<Vec<_>>();
    valid(&ids, &lib)?;
    let vars = edges(&g, root, "Port")?;
    for (i, &v) in vars.iter().enumerate() {
        if uint(&g, v, "index")? != i as Id {
            return Err("port".into());
        }
    }
    let mut lessons = vec![];
    for j in edges(&g, root, "Evidence")? {
        let mut x = vec![];
        for n in edges(&g, j, "Field")? {
            if vars.get(x.len()) != Some(&one(&g, n, "At")?) {
                return Err("field".into());
            }
            x.push(number(&g, n, "value")?)
        }
        if x.len() != vars.len() {
            return Err("width".into());
        }
        lessons.push((x, number(&g, j, "target")?))
    }
    let roots = edges(&g, root, "Alternative")?;
    let val = |k| uint(&g, root, k);
    let trees = roots
        .iter()
        .map(|&k| decode(&g, k, &vars, &defs, val("depth")? as usize))
        .collect::<Result<Vec<_>>>()?;
    if let Some((xs, ts)) = expected {
        if ts != trees || xs != lessons {
            return Err("round trip".into());
        }
    }
    let mut check = Cost::default();
    for t in &trees {
        for (x, y) in &lessons {
            check.rows += 1;
            if t.eval(x, &terms, &mut check)? != Some(*y) {
                return Err("failed lesson".into());
            }
        }
    }
    let mut result = json!({"ok":true,"complete":true,"pin":model,"source":src,"ids":ids,"width":vars.len(),"lessons":lessons.len(),"matches":trees.len(),"producer_lessons":checked,"recheck":check});
    if let Some(rows) = queries {
        if rows.is_empty() || rows.len() > 512 || rows.iter().any(|r| r.len() != vars.len()) {
            return Err("prediction shape".into());
        }
        let live = if let Some(id) = cut {
            interrupt(&sg, id, lib.len())?
        } else {
            terms
        };
        let mut work = Cost::default();
        let mut answer = vec![];
        let mut reasons = vec![];
        let mut witness = vec![];
        if audit && rows.len() * roots.len() > 262144 {
            return Err("audit_limit".into());
        }
        let mut memo = Memo::default();
        let mut matrix = vec![vec![]; roots.len()];
        for x in rows {
            let mut votes = BTreeMap::new();
            let mut missing = None;
            for (i, (t, &key)) in trees.iter().zip(&roots).enumerate() {
                work.rows += 1;
                let y = t.eval(&x, &live, &mut work)?;
                if audit {
                    memo.work.rows += 1;
                    if t.replay(&x, &live, &mut memo)? != y {
                        return Err("memo disagreement".into());
                    }
                    matrix[i].push(y);
                }
                match y {
                    Some(v) => {
                        votes.entry(v).or_insert(key);
                    }
                    None => {
                        missing.get_or_insert(key);
                    }
                }
                if work.visits > VISITS {
                    return Ok(
                        json!({"ok":false,"error":"prediction_limit","work":work,"recheck":check}),
                    );
                }
            }
            let reason = if trees.is_empty() {
                "no_fit"
            } else if votes.len() > 1 {
                "disagree"
            } else if missing.is_some() {
                "refusal"
            } else {
                "agree"
            };
            reasons.push(reason);
            answer.push(if reason == "agree" {
                votes.keys().next().copied()
            } else {
                None
            });
            witness.push(json!({"distinct":votes.len(),"examples":votes.into_iter().take(2).collect::<Vec<_>>(),"refused":missing}));
        }
        if audit {
            let mut groups = BTreeMap::new();
            for (key, signature) in roots.iter().zip(&matrix) {
                groups.entry(signature).or_insert_with(Vec::new).push(*key);
            }
            result["groups"] = json!(groups
                .into_iter()
                .map(|(signature, members)| json!({"signature":signature,"members":members}))
                .collect::<Vec<_>>());
            result["roots"] = json!(roots);
            result["matrix"] = json!(matrix);
            result["cached"] = json!(memo.work);
            result["cached"]["hits"] = json!(memo.hits);
        }
        result["answers"] = json!(answer);
        result["reason"] = json!(reasons);
        result["witness"] = json!(witness);
        result["work"] = json!(work);
        result["cut"] = json!(cut);
    } else {
        result["work"] = json!({"trials":val("trials")?,"rows":val("rows")?,"visits":val("visits")?,"calls":val("invocations")?,"refusals":val("refusals")?});
        result["expressions"] = json!(trees);
        result["roots"] = json!(roots);
        result["depth"] = json!(val("depth")?);
        result["calls"] = json!(val("calls")?);
        result["limit"] = json!(val("limit")?);
    }
    if r.head("invent")? != Some(pin) || repo.head(BR)? != Some(g.commit()) {
        return Err("changed during request".into());
    }
    Ok(result)
}
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    if args.len() != 3 {
        return Err("bindings INVENT_DB MODEL_DB".into());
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
