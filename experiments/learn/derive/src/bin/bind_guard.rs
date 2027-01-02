//! INVENT-BIND-017–032. A rule answers only inside the frame it was taught in, and a rule
//! without a frame does not answer. Research only.
//!
//! The binder itself is not changed: this program reads a fork of one of its models, finds
//! the frames from the teaching that the model holds, keeps them on a branch of their own,
//! and refuses the binder's answers where a frame does not hold.
#[allow(dead_code)]
mod lab {
    include!("bind.rs");

    /// The branch that holds the frames. The binder's own branch stays where it was.
    const GUARD: &str = "bind/guard";
    /// Identities of the guard's nodes begin here, far above the binder's.
    const HEAD: Id = 20_000_000;
    /// Why the guard refused an answer that the binder gave.
    const UNFRAMED: &str = "unframed";
    const UNCHECKED: &str = "unchecked";

    #[derive(Deserialize)]
    #[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
    enum Job {
        Frame { parent: String },
        Read { pin: String },
        Audit { pin: String, rows: Vec<Row> },
    }
    /// The anchor and its companions in their taught order, and the number of values
    /// between each neighbouring pair.
    #[derive(Clone, PartialEq, Debug, Serialize)]
    struct Frame {
        grant: Id,
        anchor: i64,
        members: Vec<i64>,
        gaps: Vec<u64>,
    }
    impl Frame {
        /// A rule with no companion has nothing to check its reading against.
        fn is_checked(&self) -> bool {
            self.members.len() > 1
        }
        fn holds(&self, seq: &[i64], v: &Vocabulary) -> bool {
            self.is_checked() && layout(seq, &self.members, v).is_some_and(|gaps| gaps == self.gaps)
        }
    }
    /// The values between neighbouring members, if each member is there exactly once and
    /// they stand in the given order.
    fn layout(seq: &[i64], members: &[i64], v: &Vocabulary) -> Option<Vec<u64>> {
        let at = members
            .iter()
            .map(|&m| locate(seq, m))
            .collect::<Option<Vec<_>>>()?;
        at.windows(2)
            .map(|w| {
                (w[0] < w[1]).then(|| {
                    seq[w[0] + 1..w[1]]
                        .iter()
                        .filter(|x| !v.contains(x))
                        .count() as u64
                })
            })
            .collect()
    }
    /// The frame of a rule, from the teaching episodes that hold its anchor. A companion is
    /// a recurring token that is exactly once in every one of them. If the episodes do not
    /// agree on order and gaps, the rule has no frame.
    fn frame(grant: Id, anchor: i64, fit: &[Story], v: &Vocabulary) -> Frame {
        let taught = relevant(fit, anchor);
        let alone = Frame {
            grant,
            anchor,
            members: vec![anchor],
            gaps: vec![],
        };
        let Some(first) = taught.first() else {
            return alone;
        };
        let members: Vec<i64> = first
            .seq
            .iter()
            .copied()
            .filter(|x| v.contains(x) && taught.iter().all(|s| locate(&s.seq, *x).is_some()))
            .collect();
        let Some(gaps) = layout(&first.seq, &members, v) else {
            return alone;
        };
        if taught
            .iter()
            .any(|s| layout(&s.seq, &members, v).as_ref() != Some(&gaps))
        {
            return alone;
        }
        Frame {
            grant,
            anchor,
            members,
            gaps,
        }
    }
    /// What the binder's model holds: its teaching, its vocabulary and its passed rules.
    struct Parent {
        root: Id,
        fit: Vec<Story>,
        v: Vocabulary,
        rules: Vec<(Id, i64)>,
    }
    fn parent(g: &Graph) -> Result<Parent> {
        let root = one(g, 1, "Version")?;
        let defs = edges(g, root, "Primitive")?;
        let filter = one(g, root, "Vocabulary")?;
        let mut guards = BTreeMap::new();
        for id in edges(g, filter, "Member")? {
            guards.insert(id, number(g, id, "token")?);
        }
        let mut rules = vec![];
        for id in edges(g, root, "Alternative")? {
            let b = decode(g, id, &defs, &guards, filter)?;
            if b.ok {
                rules.push((b.grant, b.r.anchor));
            }
        }
        let fit = edges(g, root, "Teaching")?
            .into_iter()
            .map(|n| story(g, n))
            .collect::<Result<Vec<_>>>()?;
        Ok(Parent {
            root,
            fit,
            v: guards.values().copied().collect(),
            rules,
        })
    }
    fn frames(p: &Parent) -> Vec<Frame> {
        p.rules
            .iter()
            .map(|&(grant, anchor)| frame(grant, anchor, &p.fit, &p.v))
            .collect()
    }
    /// Write the frames as nodes: each frame names the rule it guards and its members in
    /// order, each with the number of values before the next one.
    fn write(b: &mut Builder, p: &Parent, parent: &str, found: &[Frame]) -> Result<Id> {
        let mut refs = vec![(p.root, "Parent")];
        for f in found {
            let mut links = vec![(f.grant, "Guards")];
            for (k, &token) in f.members.iter().enumerate() {
                let gap = f.gaps.get(k).copied().unwrap_or(0);
                links.push((
                    b.put(
                        "Member",
                        &[("token", Value::Int(token)), ("gap", Value::Uint(gap))],
                        &[],
                    )?,
                    "Then",
                ));
            }
            refs.push((
                b.put("Frame", &[("anchor", Value::Int(f.anchor))], &links)?,
                "Frame",
            ));
        }
        b.put("Framing", &[("pin", Value::Text(parent))], &refs)
    }
    fn stored(g: &Graph, node: Id) -> Result<Vec<Frame>> {
        edges(g, node, "Frame")?
            .into_iter()
            .map(|id| {
                let members = edges(g, id, "Then")?;
                let tokens = members
                    .iter()
                    .map(|&m| number(g, m, "token"))
                    .collect::<Result<Vec<_>>>()?;
                let mut gaps = members
                    .iter()
                    .map(|&m| uint(g, m, "gap"))
                    .collect::<Result<Vec<_>>>()?;
                gaps.pop();
                Ok(Frame {
                    grant: one(g, id, "Guards")?,
                    anchor: number(g, id, "anchor")?,
                    members: tokens,
                    gaps,
                })
            })
            .collect()
    }
    fn solve(source: &Path, path: &Path, req: Job) -> Result<J> {
        let mut model = Repository::open(path, Durability::Device)?;
        let store = model.load(Verify::Now)?;
        let par = model.head(BR)?.ok_or("missing parent")?;
        let parent_pin = hex(par);
        let upstream = process(
            source,
            path,
            Request::Read {
                pin: parent_pin.clone(),
            },
        )?;
        let p = parent(&reopen(&store, &parent_pin)?)?;
        let (pin, rows) = match req {
            Job::Frame { parent: prior } => {
                if prior != parent_pin || model.head(GUARD)?.is_some() {
                    return Err("pin, or frames are here already".into());
                }
                let mut b = Builder {
                    eid: HEAD,
                    next: HEAD,
                    edits: vec![],
                };
                let node = write(&mut b, &p, &parent_pin, &frames(&p))?;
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
                // A branch only moves on from its own tip, so it starts at the parent first.
                model.branch(GUARD, BR)?;
                (hex(model.publish(GUARD, &c, &[])?), None)
            }
            Job::Read { pin } => (pin, None),
            Job::Audit { pin, rows } => (pin, Some(rows)),
        };
        let store = model.load(Verify::Now)?;
        let g = &reopen(&store, &pin)?;
        let node = one(g, HEAD, "Version")?;
        let found = stored(g, node)?;
        if !matches!(g.get(node)?.record.get("pin"), Some(Value::Text(s)) if s == parent_pin)
            || one(g, node, "Parent")? != p.root
            || model.head(GUARD)? != Some(g.commit())
        {
            return Err("stale".into());
        }
        // The frames are found again from the teaching and have to be the stored ones.
        if found != frames(&p) {
            return Err("cold recheck".into());
        }
        let mut out = json!({"ok":true,"pin":pin,"parent":parent_pin,"frames":found,
            "checked":found.iter().filter(|f|f.is_checked()).count(),"upstream":upstream["recheck"]});
        if let Some(rows) = rows {
            let seqs: Vec<Vec<i64>> = rows.iter().map(|r| r.seq.clone()).collect();
            let plain = process(
                source,
                path,
                Request::Audit {
                    pin: parent_pin,
                    rows,
                    cut: None,
                },
            )?;
            let answers = plain["rows"].as_array().ok_or("rows")?;
            let mut guarded = vec![];
            for (seq, row) in seqs.iter().zip(answers) {
                let applicable: Vec<&Frame> =
                    found.iter().filter(|f| seq.contains(&f.anchor)).collect();
                let refusal = if applicable.iter().any(|f| !f.is_checked()) {
                    Some(UNCHECKED)
                } else if applicable.iter().any(|f| !f.holds(seq, &p.v)) {
                    Some(UNFRAMED)
                } else {
                    None
                };
                guarded.push(match (refusal, row["answer"].is_null()) {
                    (Some(why), false) => json!({"answer":null,"reason":why,"plain":row["answer"]}),
                    _ => {
                        json!({"answer":row["answer"],"reason":row["reason"],"plain":row["answer"]})
                    }
                });
            }
            out["rows"] = json!(guarded);
            out["audit"] = plain["audit"].clone();
        }
        if model.head(BR)? != Some(par) || model.head(GUARD)? != Some(g.commit()) {
            return Err("changed".into());
        }
        Ok(out)
    }
    pub fn run() -> Result<()> {
        let args: Vec<_> = std::env::args().collect();
        if args.len() != 3 {
            return Err("bind_guard LIBRARY FORK".into());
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
