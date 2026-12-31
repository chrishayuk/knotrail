//! Variable DAG fixture. Shared input paths and reference identity live in Core.
use super::*;
pub(super) fn uint(g: &Graph<'_>, id: Id, k: &str) -> Result<u64> {
    match g.get(id)?.record.get(k) {
        Some(Value::Uint(v)) => Ok(v),
        _ => Err("missing number".into()),
    }
}
pub(super) fn links(id: Id, targets: &[Id], label: &str) -> Result<Edit> {
    let edges = targets
        .iter()
        .enumerate()
        .map(|(k, &target)| {
            if k >= 256 {
                return Err("arity cap".into());
            }
            let e = id * 256 + k as Id;
            Ok(EdgeDecl {
                id: e,
                target,
                weight: 1.0,
                port: 0,
                body: Body::new(label, e, &[])?,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Edit::SetRow(id, edges))
}
pub(super) fn refs(g: &Graph<'_>, id: Id, label: &str) -> Result<Vec<Id>> {
    g.row(id)?
        .uses()
        .iter()
        .map(|u| {
            if u.record.label == label {
                Ok(u.target)
            } else {
                Err("edge kind".into())
            }
        })
        .collect()
}
fn allocated(salt: Id, sequence: Id) -> Id {
    salt * 1_000_000 + (sequence * 104729 + salt * 7919) % 1_000_000
}
pub(super) fn supply(case: &Case, index: usize, edits: &mut Vec<Edit>) -> Result<[Id; 2]> {
    let salt = case.salt;
    let n = case.groups.iter().map(Vec::len).sum::<usize>();
    if !(1..=100_000).contains(&salt)
        || !(1..=64).contains(&case.groups.len())
        || !(1..=128).contains(&n)
        || !(2..=32).contains(&case.points.len())
        || case.points.len() != case.answers.len()
    {
        return Err("case bounds".into());
    }
    let mut seq = 0;
    let mut next = || {
        seq += 1;
        allocated(salt, seq)
    };
    let mut groups = vec![];
    let mut known = BTreeMap::new();
    for group in &case.groups {
        if group.is_empty() {
            return Err("empty group".into());
        }
        let mut sites = vec![];
        for pair in group {
            let mut args = vec![];
            for &[slot, depth] in pair {
                if slot > 512 || depth > 9 {
                    return Err("input bounds".into());
                }
                for k in 0..=depth {
                    if known.contains_key(&(slot, k)) {
                        continue;
                    }
                    let id = next();
                    if k == 0 {
                        edits.push(Edit::PutNode(
                            id,
                            Body::new("input", id, &[("slot", Value::Uint(slot as Id))])?,
                        ));
                    } else {
                        edits.push(Edit::PutNode(id, Body::new("step", id, &[])?));
                        edits.push(links(id, &[known[&(slot, k - 1)]], "value")?);
                    }
                    known.insert((slot, k), id);
                }
                args.push(known[&(slot, depth)]);
            }
            if args[0] == args[1] {
                return Err("ambiguous operands".into());
            }
            let s = next();
            edits.push(Edit::PutNode(s, Body::new(&case.domain, s, &[])?));
            edits.push(links(s, &args, "operand")?);
            sites.push(s);
        }
        let group_id = next();
        edits.push(Edit::PutNode(group_id, Body::new("group", group_id, &[])?));
        edits.push(links(group_id, &sites, "item")?);
        groups.push(group_id);
    }
    let active = next();
    let sibling = next();
    edits.push(Edit::PutNode(
        active,
        Body::new(
            "active",
            active,
            &[
                ("episode", Value::Uint(index as Id)),
                ("sibling", Value::Uint(sibling)),
            ],
        )?,
    ));
    edits.push(Edit::PutNode(
        sibling,
        Body::new("protected", sibling, &[])?,
    ));
    edits.push(links(active, &groups, "group")?);
    edits.push(links(sibling, &groups, "group")?);
    for (row, &goal) in case.points.iter().zip(&case.answers) {
        let id = next();
        let bytes: Vec<u8> = row.iter().flat_map(|v| v.to_le_bytes()).collect();
        edits.push(Edit::PutNode(
            id,
            Body::new(
                "lesson",
                id,
                &[
                    ("root", Value::Uint(active)),
                    ("values", Value::Bytes(&bytes)),
                    ("answer", Value::Int(goal)),
                ],
            )?,
        ))
    }
    Ok([active, sibling])
}
#[derive(Clone, Copy)]
enum Kind {
    Difference,
    Relation,
    Duel,
}
impl Kind {
    fn parse(kind: &str) -> Result<Self> {
        match kind {
            "arithmetic" => Ok(Self::Difference),
            "relation" => Ok(Self::Relation),
            "duel" => Ok(Self::Duel),
            _ => Err("operator".into()),
        }
    }
    fn unary(self, x: i64) -> i64 {
        match self {
            Self::Difference => 2 * x + 1,
            Self::Relation => ((x << 1) | (x >> 8)) & 511,
            Self::Duel => (x + 2) % 13,
        }
    }
    pub(super) fn binary(self, a: i64, b: i64) -> i64 {
        match self {
            Self::Difference => 2 * a - b,
            Self::Duel => match a.cmp(&b) {
                std::cmp::Ordering::Greater => 2 * a + 1,
                std::cmp::Ordering::Equal => a,
                std::cmp::Ordering::Less => -b - 1,
            },
            Self::Relation => {
                let mut out = 0;
                for i in 0..3 {
                    for j in 0..3 {
                        if a & (1 << (i * 3 + j)) != 0 {
                            out |= ((b >> (3 * j)) & 7) << (3 * i);
                        }
                    }
                }
                out
            }
        }
    }
}
pub(super) struct Site {
    pub(super) id: Id,
    pub(super) inputs: [Id; 2],
    pub(super) ix: [usize; 2],
    pub(super) features: [bool; 6],
}
pub(super) struct View {
    pub(super) root: Id,
    pub(super) groups: Vec<(Id, Vec<usize>)>,
    pub(super) sites: Vec<Site>,
    pub(super) ops: Vec<(bool, usize)>,
    kind: Kind,
}
impl View {
    pub(super) fn site_ids(&self) -> Vec<Id> {
        self.sites.iter().map(|s| s.id).collect()
    }
    pub(super) fn inputs(&self, point: &[i64]) -> Result<Vec<i64>> {
        if point.len() > 513 || point.iter().any(|v| !(0..=100000).contains(v)) {
            return Err("input value".into());
        }
        let mut v = Vec::with_capacity(self.ops.len());
        for &(input, n) in &self.ops {
            v.push(if input {
                *point.get(n).ok_or("input width")?
            } else {
                self.kind.unary(v[n])
            });
        }
        Ok(v)
    }
    pub(super) fn single(&self, site: usize, xy: [usize; 2], values: &[i64]) -> i64 {
        let [a, b] = xy.map(|p| values[self.sites[site].ix[p]]);
        self.kind.binary(a, b)
    }
    pub(super) fn predict(&self, points: &[Point], cost: &mut Cost) -> Result<Vec<i64>> {
        if points.len() > 256 {
            return Err("test cap".into());
        }
        points
            .iter()
            .map(|p| {
                let v = self.inputs(p)?;
                cost.cold_input_ops += v.len();
                cost.cold_site_calls += self.sites.len();
                Ok((0..self.sites.len())
                    .map(|i| self.single(i, [0, 1], &v))
                    .sum())
            })
            .collect()
    }
}
fn operand(
    g: &Graph<'_>,
    id: Id,
    seen: &mut BTreeMap<Id, (usize, usize)>,
    ops: &mut Vec<(bool, usize)>,
    depth: usize,
) -> Result<(usize, usize)> {
    if depth > 9 {
        return Err("chain bound".into());
    }
    if let Some(&pair) = seen.get(&id) {
        return Ok(pair);
    }
    let d = match g.get(id)?.record.label {
        "input" => {
            ops.push((true, uint(g, id, "slot")? as usize));
            0
        }
        "step" => {
            let [value]: [Id; 1] = refs(g, id, "value")?.try_into().map_err(|_| "step arity")?;
            let (prev, k) = operand(g, value, seen, ops, depth + 1)?;
            ops.push((false, prev));
            k + 1
        }
        _ => return Err("input chain".into()),
    };
    let pair = (ops.len() - 1, d);
    seen.insert(id, pair);
    Ok(pair)
}
pub(super) fn compile(g: &Graph<'_>, root: Id) -> Result<View> {
    let mut seen = BTreeMap::new();
    let mut ops = vec![];
    let mut groups = vec![];
    let mut sites = vec![];
    let mut fanout = BTreeMap::new();
    for group in refs(g, root, "group")? {
        let owners = refs(g, group, "item")?;
        let mut indices = vec![];
        for (k, &id) in owners.iter().enumerate() {
            let [a, b]: [Id; 2] = refs(g, id, "operand")?
                .try_into()
                .map_err(|_| "binary operands")?;
            let (l, x) = operand(g, a, &mut seen, &mut ops, 0)?;
            let (r, y) = operand(g, b, &mut seen, &mut ops, 0)?;
            for j in [a, b] {
                *fanout.entry(j).or_insert(0usize) += 1;
            }
            indices.push(sites.len());
            sites.push(Site {
                id,
                inputs: [a, b],
                ix: [l, r],
                features: [x > y, y > x, false, false, k == 0, owners.len() > 2],
            });
        }
        groups.push((group, indices));
    }
    let kind = Kind::parse(g.get(sites.first().ok_or("empty scope")?.id)?.record.label)?;
    for s in &mut sites {
        s.features[2] = fanout[&s.inputs[0]] > 1;
        s.features[3] = fanout[&s.inputs[1]] > 1;
    }
    Ok(View {
        root,
        groups,
        sites,
        ops,
        kind,
    })
}
pub(super) fn isolate(
    g: &Graph<'_>,
    v: &View,
    moves: &[Move],
    salt: Id,
    out: &mut Vec<Edit>,
) -> Result<J> {
    let mut alloc = 500_000;
    let mut next = || {
        alloc += 1;
        allocated(salt, alloc)
    };
    let mut replaced = vec![];
    let mut refs = vec![];
    for (original, indices) in &v.groups {
        let mut children = vec![];
        let mut changed = false;
        for &i in indices {
            let s = &v.sites[i];
            if let Some(&(_, w)) = moves.iter().find(|m| m.0 == i) {
                let id = next();
                let args = w.map(|j| s.inputs[j]);
                out.push(Edit::PutNode(
                    id,
                    Body::new(g.get(s.id)?.record.label, id, &[])?,
                ));
                out.push(links(id, &args, "operand")?);
                children.push(id);
                changed = true;
                replaced.push(json!({"old":s.id,"new":id,"from":s.inputs,"to":args}));
            } else {
                children.push(s.id)
            }
        }
        if changed {
            let id = next();
            out.push(Edit::PutNode(id, Body::new("group", id, &[])?));
            out.push(links(id, &children, "item")?);
            refs.push(id);
        } else {
            refs.push(*original)
        }
    }
    out.push(links(v.root, &refs, "group")?);
    Ok(json!({"uses":replaced,"groups":refs}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direction_matters() {
        assert_eq!(Kind::Relation.binary(2, 32), 4);
        assert_eq!(Kind::Relation.binary(32, 2), 0);
        assert_eq!(Kind::Duel.binary(9, 7), 19);
        assert_eq!(Kind::Duel.binary(7, 9), -10);
    }

    #[test]
    fn equal_first_sample_does_not_license_a_wrong_edit() -> Result<()> {
        let case = Case {
            salt: 79,
            domain: "arithmetic".into(),
            groups: vec![vec![[[0, 0], [1, 0]], [[2, 0], [3, 0]]]],
            points: vec![vec![3, 5, 3, 5], vec![1, 1, 2, 4]],
            answers: vec![8, 7],
        };
        let mut edits = vec![];
        let [root, _] = supply(&case, 0, &mut edits)?;
        let mut store = Store::new();
        let rev = commit(&store, &[], &edits)?.admit(&mut store)?;
        let g = Graph::open(&store, rev)?;
        let view = compile(&g, root)?;
        let mut cost = Cost::default();
        let (changes, _) = search::plan(&view, &case, Policy::Compact, &[], 0, &mut cost)?;
        assert_eq!(changes, Some(vec![(1, [1, 0])]));
        assert!(cost.tested > 1);
        Ok(())
    }
}
