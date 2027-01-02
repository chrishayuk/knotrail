//! Isolated transfer probe. Preserve the original parent branch and its denials.
//! A new, explicit laboratory-only use on a disposable fork authorises this experiment.
#[allow(dead_code)]
mod lab {
    include!("bind.rs");

    const CHILD: &str = "bind/reuse";
    const HEAD: Id = 10_000_000;
    #[derive(Deserialize)]
    #[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
    enum Job {
        Fit {
            parent: String,
            permit_research_reuse: bool,
            fit: Vec<Story>,
            check: Vec<Story>,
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
    type Pair = (usize, usize);
    fn project(
        rules: &[Bound],
        e: &Env,
        x: &[i64],
        q: &[i64],
        c: &mut Cost,
        cut: Option<Id>,
    ) -> Result<Option<Vec<i64>>> {
        let mut mapped = None;
        for b in rules.iter().filter(|b| b.ok && x.contains(&b.r.anchor)) {
            if cut.is_some_and(|k| b.uses.contains(&k)) {
                return Ok(None);
            }
            let Some(pos) = locate(x, b.r.anchor) else {
                return Ok(None);
            };
            let Some((_, at)) = b.r.evaluate(e, x, q, pos, c)? else {
                return Ok(None);
            };
            if at.len() != 3 || mapped.as_ref().is_some_and(|a| a != &at) {
                return Ok(None);
            }
            mapped = Some(at)
        }
        Ok(mapped.map(|at| at.iter().map(|&i| x[i]).collect()))
    }
    fn apply(p: Pair, v: &[i64], q: &[i64], e: &Env, c: &mut Cost) -> Result<i64> {
        let mut probe = |i: usize| c.call(&e.lib[0], v[i / 2], q[i % 2]);
        let a = probe(p.0)?;
        let b = probe(p.1)?;
        c.call(&e.lib[2], a, b)
    }
    fn solve(source: &Path, path: &Path, req: Job) -> Result<J> {
        let mut model = Repository::open(path, Durability::Device)?;
        let store = model.load(Verify::Now)?;
        let par = model.head(BR)?.ok_or("missing parent")?;
        let parent = hex(par);
        let upstream = process(
            source,
            path,
            Request::Read {
                pin: parent.clone(),
            },
        )?;
        let g = &reopen(&store, &parent)?;
        let root = one(g, 1, "Version")?;
        let repo = Repository::open(source, Durability::Device)?;
        let st = repo.load(Verify::Now)?;
        let lib = library(&reopen(&st, LIB)?)?
            .into_iter()
            .map(|l| l.term)
            .collect::<Vec<_>>();
        let defs = edges(g, root, "Primitive")?;
        let filter = one(g, root, "Vocabulary")?;
        let mut guards = BTreeMap::new();
        for id in edges(g, filter, "Member")? {
            guards.insert(id, number(g, id, "token")?);
        }
        let v = guards.values().copied().collect::<Vocabulary>();
        let e = Env { v: &v, lib: &lib };
        let rules = edges(g, root, "Alternative")?
            .into_iter()
            .map(|id| decode(g, id, &defs, &guards, filter))
            .collect::<Result<Vec<_>>>()?;
        let mut origins = BTreeSet::new();
        for tag in ["Teaching", "Review"] {
            for i in edges(g, root, tag)? {
                origins.insert(uint(g, i, "origin")?);
            }
        }
        let mut cost = Cost::default();
        let (pin, query) = match req {
            Job::Fit {
                parent: prior,
                permit_research_reuse,
                fit,
                check,
            } => {
                if !permit_research_reuse
                    || prior != parent
                    || model.head(CHILD)?.is_some()
                    || validate(&fit, &check)? != 2
                {
                    return Err("grant, pin or shape".into());
                }
                let mut b = Builder {
                    eid: HEAD,
                    next: HEAD,
                    edits: vec![],
                };
                let mut refs = vec![(root, "Parent")];
                let mut scope = vec![(root, "BasedOn")];
                for rule in rules.iter().filter(|b| b.ok) {
                    scope.push((rule.grant, "Requires"));
                    for &i in &rule.reads {
                        scope.push((i, "Operand"))
                    }
                }
                refs.push((
                    b.put(
                        "ResearchReuse",
                        &[
                            ("pin", Value::Text(&parent)),
                            ("allowed", Value::Bool(true)),
                        ],
                        &scope,
                    )?,
                    "Scope",
                ));
                let mut examples = vec![];
                for (data, kind) in [(&fit, "Teaching"), (&check, "Review")] {
                    for s in data {
                        if origins.contains(&s.id) {
                            return Err("parent overlap".into());
                        }
                        refs.push((evidence(&mut b, s)?, kind));
                        let vals = project(&rules, &e, &s.seq, &s.obs[0].0, &mut cost, None)?
                            .ok_or("unresolved binding")?;
                        examples.push((vals, &s.obs, kind));
                    }
                }
                for i in 0..6 {
                    for j in 0..6 {
                        cost.trials += 1;
                        let mut exact = true;
                        let mut passed = true;
                        'test: for (v, obs, kind) in &examples {
                            for (q, y) in *obs {
                                if apply((i, j), v, q, &e, &mut cost)? != *y {
                                    if *kind == "Teaching" {
                                        exact = false
                                    }
                                    passed = false;
                                    break 'test;
                                }
                            }
                        }
                        if !exact {
                            continue;
                        }
                        let mut probe = |k: usize| -> Result<Id> {
                            let mut refs = vec![];
                            for r in rules.iter().filter(|b| b.ok) {
                                refs.push((r.reads[k / 2], "From"))
                            }
                            let a =
                                b.put("Aligned", &[("slot", Value::Uint((k / 2) as u64))], &refs)?;
                            let q =
                                b.put("Query", &[("index", Value::Uint((k % 2) as u64))], &[])?;
                            b.put(
                                "Invoke",
                                &[],
                                &[(defs[0], "Program"), (a, "Left"), (q, "Right")],
                            )
                        };
                        let l = probe(i)?;
                        let r = probe(j)?;
                        let top = b.put(
                            "Invoke",
                            &[],
                            &[(defs[2], "Program"), (l, "Left"), (r, "Right")],
                        )?;
                        refs.push((
                            b.put(
                                "Conditional",
                                &[
                                    ("execute_lab", Value::Bool(passed)),
                                    ("deploy", Value::Bool(false)),
                                    ("promote", Value::Bool(false)),
                                ],
                                &[(top, "Expression")],
                            )?,
                            "Alternative",
                        ));
                    }
                }
                let node = b.put(
                    "Extension",
                    &[
                        ("visits", Value::Uint(cost.visits)),
                        ("trials", Value::Uint(cost.trials)),
                    ],
                    &refs,
                )?;
                b.edits
                    .push(Edit::PutNode(HEAD, Body::new("Study", HEAD, &[])?));
                b.edits.push(Edit::SetRow(
                    HEAD,
                    vec![EdgeDecl {
                        id: HEAD,
                        target: node,
                        port: 0,
                        weight: 1.,
                        body: Body::new("Version", HEAD, &[])?,
                    }],
                ));
                let c = commit(&store, &[par], &b.edits)?;
                // A branch only moves on from its own tip, so the fork's branch starts
                // at the parent first. These are two writes: if the second fails, the
                // fork is left with the branch at the parent and is thrown away.
                model.branch(CHILD, BR)?;
                (hex(model.publish(CHILD, &c, &[])?), None)
            }
            Job::Read { pin } => (pin, None),
            Job::Audit { pin, rows, cut } => (pin, Some((rows, cut))),
        };
        let store = model.load(Verify::Now)?;
        let g = &reopen(&store, &pin)?;
        let node = one(g, HEAD, "Version")?;
        let scope = one(g, node, "Scope")?;
        if !flag(g, scope, "allowed")?
            || !matches!(g.get(scope)?.record.get("pin"),Some(Value::Text(s)) if s==parent)
            || one(g, node, "Parent")? != root
            || model.head(CHILD)? != Some(g.commit())
        {
            return Err("stale".into());
        }
        let mut programs = vec![];
        let mut check = Cost::default();
        let mut examples = vec![];
        for tag in ["Teaching", "Review"] {
            for id in edges(g, node, tag)? {
                let s = story(g, id)?;
                if !origins.insert(s.id) {
                    return Err("overlap".into());
                }
                let v =
                    project(&rules, &e, &s.seq, &s.obs[0].0, &mut check, None)?.ok_or("binding")?;
                examples.push((v, s.obs, tag));
            }
        }
        for grant in edges(g, node, "Alternative")? {
            let top = one(g, grant, "Expression")?;
            let decode_port = |role| -> Result<usize> {
                let cmp = one(g, top, role)?;
                if one(g, top, "Program")? != defs[2] || one(g, cmp, "Program")? != defs[0] {
                    return Err("program".into());
                }
                let col = one(g, cmp, "Left")?;
                let slot = uint(g, col, "slot")? as usize;
                let k = uint(g, one(g, cmp, "Right")?, "index")? as usize;
                if k > 1
                    || slot > 2
                    || edges(g, col, "From")?
                        != rules
                            .iter()
                            .filter(|b| b.ok)
                            .map(|b| b.reads[slot])
                            .collect::<Vec<_>>()
                {
                    return Err("invalid operands".into());
                }
                Ok(slot * 2 + k)
            };
            let p = (decode_port("Left")?, decode_port("Right")?);
            let mut passed = true;
            for (v, obs, tag) in &examples {
                for (q, y) in obs {
                    if apply(p, v, q, &e, &mut check)? != *y {
                        if *tag == "Teaching" {
                            return Err("acquisition".into());
                        }
                        passed = false;
                    }
                }
            }
            if passed != flag(g, grant, "execute_lab")? {
                return Err("assessment".into());
            }
            if passed {
                programs.push(p)
            }
        }
        let mut out = json!({"ok":true,"pin":pin,"parent":parent,"programs":programs,"scope":scope,"trials":uint(g,node,"trials")?,"visits":uint(g,node,"visits")?,"recheck":check,"upstream":upstream["recheck"]});
        if let Some((rows, cut)) = query {
            if rows.len() > 2048
                || cut.is_some_and(|k| k != scope && !rules.iter().any(|b| b.uses.contains(&k)))
            {
                return Err("bounds".into());
            }
            let mut c = Cost::default();
            let mut answers = vec![];
            for r in rows {
                if r.query.len() != 2 || r.seq.is_empty() || r.seq.len() > 128 {
                    return Err("shape".into());
                }
                let mut votes = BTreeSet::new();
                if cut != Some(scope) {
                    if let Some(v) = project(&rules, &e, &r.seq, &r.query, &mut c, cut)? {
                        for &p in &programs {
                            votes.insert(apply(p, &v, &r.query, &e, &mut c)?);
                        }
                    }
                }
                answers.push(if votes.len() == 1 {
                    votes.into_iter().next()
                } else {
                    None
                });
            }
            out["answers"] = json!(answers);
            out["audit"] = json!(c)
        }
        if model.head(BR)? != Some(par)
            || model.head(CHILD)? != Some(g.commit())
            || repo.head("invent")?.map(hex).as_deref() != Some(LIB)
        {
            return Err("changed".into());
        }
        Ok(out)
    }
    pub fn run() -> Result<()> {
        let args: Vec<_> = std::env::args().collect();
        if args.len() != 3 {
            return Err("bind_child LIBRARY FORK".into());
        }
        for line in io::stdin().lock().lines() {
            let z = serde_json::from_str(&line?)
                .map_err(Into::into)
                .and_then(|x| solve(Path::new(&args[1]), Path::new(&args[2]), x));
            println!(
                "{}",
                z.unwrap_or_else(|e| json!({"ok":false,"error":e.to_string()}))
            );
        }
        Ok(())
    }
}
fn main() {
    lab::run().unwrap()
}
