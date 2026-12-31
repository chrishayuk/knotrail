//! Isolated native revision study. Only historical experiment replay is permitted.
use knotrail::{ordered2::*, Id};
use learn_invent_control::*;
use serde_json::{json, Value as J};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
};
const BR: &str = "justify/lab";
type Atom = [i64; 3];
#[derive(Default)]
struct Build {
    next: Id,
    e: Vec<Edit>,
    atoms: BTreeMap<Atom, Id>,
    pairs: BTreeMap<(Id, Id), Id>,
}
impl Build {
    fn put(&mut self, label: &str, p: &[(&str, i64)]) -> R<Id> {
        self.next += 1;
        self.e.push(attrs(self.next, label, p)?);
        Ok(self.next)
    }
    fn text(&mut self, label: &str, v: &str) -> R<Id> {
        self.next += 1;
        self.e.push(Edit::PutNode(
            self.next,
            Body::new(label, self.next, &[("pin", Value::Text(v))])?,
        ));
        Ok(self.next)
    }
    fn example(&mut self, j: &J) -> R<Id> {
        let root = self.put(
            "Replay",
            &[
                ("column", j[1].as_i64().ok_or("column")?),
                ("credit", j[2].as_i64().unwrap_or(1)),
            ],
        )?;
        let mut refs = vec![];
        for m in j[0].as_str().ok_or("trace")?.bytes() {
            assert!((b'0'..=b'6').contains(&m));
            refs.push((self.put("Place", &[("column", (m - b'0') as i64)])?, "Next"));
        }
        self.e.push(row(root, &refs)?);
        Ok(root)
    }
    fn clause(&mut self, atoms: &[Atom], freq: &BTreeMap<(Atom, Atom), usize>) -> R<Id> {
        for &a in atoms {
            if !self.atoms.contains_key(&a) {
                let id = self.put("Occupancy", &[("dx", a[0]), ("dy", a[1]), ("owner", a[2])])?;
                self.atoms.insert(a, id);
            }
        }
        // Share the pair with most repeated uses, regardless of feature meaning.
        let (a, b) = pairs(atoms)
            .into_iter()
            .max_by_key(|p| freq[p])
            .ok_or("empty")?;
        let key = (self.atoms[&a], self.atoms[&b]);
        let head = if let Some(i) = self.pairs.get(&key) {
            *i
        } else {
            let i = self.put("Both", &[])?;
            self.e.push(row(i, &[(key.0, "Left"), (key.1, "Right")])?);
            self.pairs.insert(key, i);
            i
        };
        let id = self.put("All", &[])?;
        let mut terms = vec![(head, "Requires")];
        for t in atoms {
            if *t != a && *t != b {
                terms.push((self.atoms[t], "Requires"))
            }
        }
        self.e.push(row(id, &terms)?);
        Ok(id)
    }
}
fn pairs(t: &[Atom]) -> Vec<(Atom, Atom)> {
    let mut a = vec![];
    for (i, &l) in t.iter().enumerate() {
        for &r in &t[..i] {
            a.push((l.min(r), l.max(r)))
        }
    }
    a
}
fn create(db: &Path, input: J) -> R<()> {
    let mut b = Build {
        next: 100,
        ..Default::default()
    };
    let mut repo = Repository::create(db, Durability::Device)?;
    let src = b.text("Training", input["source"].as_str().ok_or("training")?)?;
    let checker = b.text("Checker", input["verifier"].as_str().ok_or("checker")?)?;
    let original = b.text("FrozenPolicy", input["incumbent"].as_str().ok_or("policy")?)?;
    let review = b.text("Challenge", input["historical"].as_str().ok_or("review")?)?;
    let rules = input["rules"].as_array().ok_or("rules")?;
    let mut freq = BTreeMap::new();
    let all = rules
        .iter()
        .map(|r| serde_json::from_value::<Vec<Atom>>(r["tests"].clone()))
        .collect::<Result<Vec<_>, _>>()?;
    for t in &all {
        for pair in pairs(t) {
            *freq.entry(pair).or_default() += 1
        }
    }
    let mut library = vec![];
    let mut grants = vec![];
    for (i, r) in rules.iter().enumerate() {
        let id = b.clause(&all[i], &freq)?;
        let label = if r["certified"] == true {
            "Certified"
        } else if r["counterexample"].is_array() {
            "Refuted"
        } else {
            "Unresolved"
        };
        let f = b.put(
            label,
            &[
                ("ordinal", i as i64),
                ("probe", r["probe"].as_i64().ok_or("probe")?),
                ("support", r["support"].as_i64().ok_or("n")?),
            ],
        )?;
        let mut refs = vec![
            (id, "Condition"),
            (checker, "VerifiedBy"),
            (src, "AcquiredFrom"),
            (review, "CheckedOn"),
            (b.example(&r["witness"])?, "Witness"),
        ];
        if label == "Refuted" {
            refs.push((b.example(&r["counterexample"])?, "DefeatedBy"))
        }
        for d in r["deletions"].as_array().ok_or("deletions")? {
            let k = d["index"].as_u64().ok_or("index")? as usize;
            let del = b.put("Removal", &[])?;
            let witness = b.example(&d["witness"])?;
            b.e.push(row(
                del,
                &[(b.atoms[&all[i][k]], "Omit"), (witness, "DefeatedBy")],
            )?);
            refs.push((del, "Ablation"));
        }
        b.e.push(row(f, &refs)?);
        library.push((f, "Finding"));
        if label == "Certified" {
            grants.push((i, f))
        }
    }
    let inventory = b.put("Alternatives", &[])?;
    b.e.push(row(inventory, &library)?);
    let scope = b.put(
        "ConnectFour",
        &[
            ("width", 7),
            ("height", 6),
            ("length", 4),
            ("gravity", 1),
            ("live", 0),
        ],
    )?;
    let suffix = b.put("Priority", &[])?;
    let mut prefs = vec![];
    for c in [3, 2, 4, 1, 5, 0, 6] {
        prefs.push((b.put("Column", &[("value", c)])?, "Next"))
    }
    b.e.push(row(suffix, &prefs)?);
    let fallback = b.put(
        "Fallback",
        &[
            ("losses", 0),
            (
                "rejected_losses",
                input["review"]["scores"]["centre"]["losses"]
                    .as_i64()
                    .ok_or("fallback assessment")?,
            ),
        ],
    )?;
    b.e.push(row(
        fallback,
        &[
            (original, "Keep"),
            (suffix, "Rejected"),
            (review, "Evidence"),
        ],
    )?);
    let mut parent = vec![];
    let mut pins = vec![];
    let mut before = BTreeSet::new();
    let mut required = BTreeSet::new();
    let mut history = Vec::new();
    for version in 1..=7 {
        let use_ids: Vec<_> = grants
            .iter()
            .copied()
            .filter(|&(i, _)| match version {
                1 => false,
                2 => i == grants[0].0,
                3 => i == grants[0].0 || i == grants[1].0,
                5 => i != grants[0].0 && i != grants[1].0,
                6 => i != grants[0].0,
                _ => true,
            })
            .collect();
        let selected = use_ids.iter().map(|&(_, f)| f).collect::<BTreeSet<_>>();
        let accepted = required.is_subset(&selected);
        let mut refs = vec![
            (inventory, "Library"),
            (scope, "Under"),
            (fallback, "Otherwise"),
            (suffix, "Continuation"),
        ];
        if version > 1 {
            refs.push((version - 1, "Predecessor"))
        }
        for (_, f) in use_ids {
            refs.push((f, "Try"))
        }
        let protection = b.put(
            "KeepForcedWins",
            &[
                ("original", 1),
                ("relaxed", 0),
                ("search", 0),
                ("teacher", 0),
                ("max_conditions", grants.len() as i64),
            ],
        )?;
        let mut targets = vec![
            (checker, "VerifiedBy"),
            (scope, "Scope"),
            (original, "Baseline"),
            (review, "Evidence"),
            (suffix, "Continuation"),
        ];
        for &f in &required {
            targets.push((f, "Required"));
        }
        for &prior in &history {
            targets.push((prior, "EstablishedAt"));
        }
        b.e.push(row(protection, &targets)?);
        refs.push((protection, "Obligation"));
        b.e.push(attrs(
            version,
            "Trial",
            &[
                ("deploy", 0),
                ("promote", 0),
                ("predecessor_ok", before.is_subset(&selected) as i64),
                ("historical_ok", accepted as i64),
            ],
        )?);
        b.e.push(row(version, &refs)?);
        if accepted {
            history.push(version);
            required.extend(&selected)
        }
        before = selected;
        let s = repo.load(Verify::Now)?;
        let c = commit(&s, &parent, &b.e)?;
        let pin = repo.publish(BR, &c, &[])?;
        pins.push(hex(pin));
        parent = vec![pin];
        b.e.clear();
    }
    println!(
        "{}",
        json!({"pins":pins,"atoms":b.atoms.len(),"pairs":b.pairs.len(),"last_node":b.next})
    );
    Ok(())
}
fn children(g: &Graph, id: Id, k: &str) -> R<Vec<Id>> {
    Ok(g.row(id)?
        .uses()
        .iter()
        .filter(|e| e.record.label == k)
        .map(|e| e.target)
        .collect())
}
fn literals(g: &Graph, id: Id, n: u8) -> R<Vec<Atom>> {
    if n > 3 {
        return Err("cycle".into());
    }
    let p = g.get(id)?.record;
    if p.label == "Occupancy" {
        return Ok(vec![[int(p, "dx")?, int(p, "dy")?, int(p, "owner")?]]);
    }
    if p.label != "Both" && p.label != "All" {
        return Err("condition".into());
    }
    let mut out = vec![];
    for e in g.row(id)?.uses() {
        out.extend(literals(g, e.target, n + 1)?)
    }
    Ok(out)
}
fn inspect(db: &Path) -> R<()> {
    let repo = Repository::open(db, Durability::Device)?;
    let s = repo.load(Verify::Now)?;
    let mut h = repo.head(BR)?.ok_or("empty")?;
    let mut output = vec![];
    for version in (1..=7).rev() {
        let g = Graph::open(&s, h)?;
        let rec = g.get(version)?.record;
        assert_eq!((int(rec, "deploy")?, int(rec, "promote")?), (0, 0));
        let scope = g.get(link(&g, version, "Under")?)?.record;
        let j = link(&g, version, "Obligation")?;
        assert_eq!(scope.label, "ConnectFour");
        for (key, v) in [
            ("length", 4),
            ("width", 7),
            ("height", 6),
            ("gravity", 1),
            ("live", 0),
        ] {
            assert_eq!(int(scope, key)?, v);
        }
        let checker = g.get(link(&g, j, "VerifiedBy")?)?.record;
        let Some(Value::Text(hash)) = checker.get("pin") else {
            return Err("verification pin".into());
        };
        let o = g.get(j)?.record;
        for k in ["relaxed", "search", "teacher"] {
            assert_eq!(int(o, k)?, 0);
        }
        assert_eq!(int(o, "original")?, 1);
        assert_eq!(link(&g, version, "Under")?, link(&g, j, "Scope")?);
        assert_eq!(
            link(&g, version, "Continuation")?,
            link(&g, j, "Continuation")?
        );
        let orig = link(&g, link(&g, version, "Otherwise")?, "Keep")?;
        let Some(Value::Text(pin)) = g.get(orig)?.record.get("pin") else {
            return Err("policy pin".into());
        };
        let mut conditions = vec![];
        let offered = children(&g, version, "Try")?;
        assert_eq!(link(&g, j, "Baseline")?, orig);
        assert!(offered.len() as i64 <= int(o, "max_conditions")?);
        for &id in &offered {
            assert_eq!(link(&g, id, "VerifiedBy")?, link(&g, j, "VerifiedBy")?);
            let f = g.get(id)?.record;
            assert_eq!(f.label, "Certified");
            let root = link(&g, id, "Condition")?;
            conditions.push(json!({"id":id,"ordinal":int(f,"ordinal")?,"tests":literals(&g,root,0)?,"pair":children(&g,root,"Requires")?[0]}));
        }
        let mut expected = BTreeSet::new();
        for prior in children(&g, j, "EstablishedAt")? {
            assert!(prior < version);
            expected.extend(children(&g, prior, "Try")?);
        }
        assert_eq!(expected, children(&g, j, "Required")?.into_iter().collect());
        let missing = children(&g, j, "Required")?
            .into_iter()
            .filter(|x| !offered.contains(x))
            .collect::<Vec<_>>();
        assert_eq!(int(rec, "historical_ok")? == 1, missing.is_empty());
        let cols = children(&g, link(&g, version, "Continuation")?, "Next")?
            .into_iter()
            .map(|id| int(g.get(id)?.record, "value"))
            .collect::<R<Vec<_>>>()?;
        output.push(json!({"checker":hash,"revision":hex(h),"prior_ok":int(rec,"predecessor_ok")?,"missing":missing,"fallback":pin,"priority":cols,"conditions":conditions}));
        if version > 1 {
            h = g.parents()?[0];
        }
    }
    output.reverse();
    println!("{}", json!(output));
    Ok(())
}
fn main() -> R<()> {
    let args: Vec<_> = std::env::args().collect();
    let db = Path::new(&args[2]);
    if args[1] == "catalog" {
        catalog(db, serde_json::from_reader(io::stdin())?)
    } else if args[1] == "recover" {
        recover(db)
    } else if args[1] == "build" {
        create(db, serde_json::from_reader(io::stdin())?)
    } else {
        inspect(db)
    }
}
// The consumer owns categorical attribute semantics. Rebuild only disposable indexes.
fn catalog(db: &Path, input: J) -> R<()> {
    let mut b = Build::default();
    let mut repo = Repository::create(db, Durability::Device)?;
    let root = b.put("Shadow", &[("deploy", 0), ("promote", 0)])?;
    let mut refs = vec![];
    for (key, kind) in [
        ("source", "Training"),
        ("scope", "Contract"),
        ("checker", "Assessment"),
    ] {
        refs.push((b.text(kind, input[key].as_str().ok_or("metadata")?)?, kind));
    }
    let mut tests = vec![];
    for t in input["vocabulary"].as_array().ok_or("columns")? {
        tests.push(b.put(
            "Equal",
            &[
                ("column", t[0].as_i64().ok_or("key")?),
                ("value", t[1].as_i64().ok_or("val")?),
            ],
        )?);
    }
    for r in input["rules"].as_array().ok_or("library")? {
        let key = b.put(
            "Conjunction",
            &[
                ("support", r["support"].as_i64().ok_or("support")?),
                ("gains", r["gains"].as_i64().ok_or("gains")?),
                ("witness", r["witness"].as_i64().ok_or("witness")?),
                (
                    "counterexample",
                    r["counterexample"].as_i64().ok_or("case")?,
                ),
                ("certified", r["certified"].as_i64().ok_or("check")?),
            ],
        )?;
        let mut uses = vec![];
        for x in r["atoms"].as_array().ok_or("atoms")? {
            uses.push((tests[x.as_u64().ok_or("atom")? as usize], "Requires"));
        }
        b.e.push(row(key, &uses)?);
        refs.push((key, "Condition"));
    }
    b.e.push(row(root, &refs)?);
    let s = repo.load(Verify::Now)?;
    let c = commit(&s, &[], &b.e)?;
    let pin = repo.publish(BR, &c, &[])?;
    println!("{}", json!(hex(pin)));
    Ok(())
}
fn recover(db: &Path) -> R<()> {
    let repo = Repository::open(db, Durability::Device)?;
    let s = repo.load(Verify::Now)?;
    let pin = repo.head(BR)?.ok_or("missing")?;
    let g = Graph::open(&s, pin)?;
    let scope = g.get(1)?.record;
    assert_eq!((int(scope, "deploy")?, int(scope, "promote")?), (0, 0));
    let mut facts = vec![];
    for id in children(&g, 1, "Condition")? {
        let f = g.get(id)?.record;
        let mut tests = vec![];
        for q in children(&g, id, "Requires")? {
            let a = g.get(q)?.record;
            tests.push([int(a, "column")?, int(a, "value")?]);
        }
        facts.push(json!({"tests":tests,"support":int(f,"support")?,"gains":int(f,"gains")?,"certified":int(f,"certified")?,"witness":int(f,"witness")?,"counterexample":int(f,"counterexample")?}));
    }
    println!("{}", json!({"pin":hex(pin),"rules":facts}));
    Ok(())
}
