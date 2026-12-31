use super::*;

pub type Rules = BTreeMap<String, (Id, Option<usize>)>;
pub fn parse(expr: &[Json]) -> Result<(Vec<i64>, Vec<String>)> {
    if !matches!(expr.len(), 3 | 5 | 7 | 9) {
        return Err("expected 1 to 4 binary calls".into());
    }
    let mut values = vec![];
    let mut cues = vec![];
    for (i, v) in expr.iter().enumerate() {
        if i % 2 == 0 {
            values.push(v.as_i64().ok_or("expected signed integer")?);
        } else {
            cues.push(
                v.as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("expected opaque cue")?
                    .to_owned(),
            );
        }
    }
    Ok((values, cues))
}

#[derive(Clone, Copy, serde::Serialize)]
pub struct Law {
    pub id: usize,
    priority: [u8; 4],
    ties: &'static str,
}
pub fn laws() -> Vec<Law> {
    let mut rules = vec![];
    for n in 0..256 {
        let priority: [u8; 4] = std::array::from_fn(|k| ((n >> (k * 2)) & 3) as u8);
        if (0..=*priority.iter().max().unwrap()).all(|p| priority.contains(&p)) {
            for ties in ["left", "right"] {
                rules.push(Law {
                    id: rules.len(),
                    priority,
                    ties,
                });
            }
        }
    }
    rules
}

// Each internal occurrence is named by its original infix position. A tree is
// identified by its operand references, not by the scheduling of independent calls.
#[derive(Clone, Debug, Ord, PartialOrd, PartialEq, Eq)]
pub struct Tree {
    pub root: Id,
    pub children: Vec<[Id; 2]>,
}
pub struct Frame {
    values: Vec<i64>,
    ops: Vec<(String, Id, usize)>,
}
impl Frame {
    pub fn resolve(expr: &[Json], rules: &Rules) -> Result<Option<Self>> {
        let (values, cues) = parse(expr)?;
        let mut ops = vec![];
        for name in cues {
            let Some(&(id, Some(code))) = rules.get(&name) else {
                return Ok(None);
            };
            ops.push((name, id, code));
        }
        Ok(Some(Self { values, ops }))
    }
    fn tree(&self, law: &Law) -> Tree {
        let weights: Vec<_> = self
            .ops
            .iter()
            .map(|&(_, _, code)| {
                law.priority[match code {
                    0 => 0,
                    2 => 1,
                    3 => 2,
                    4 => 3,
                    _ => unreachable!(),
                }]
            })
            .collect();
        fn root(lo: usize, hi: usize, weights: &[u8], left: bool, children: &mut [[Id; 2]]) -> Id {
            if lo == hi {
                return (2 * lo + 1) as Id;
            }
            let k = (lo..hi)
                .min_by_key(|&i| (weights[i], if left { hi - i } else { i }))
                .unwrap();
            children[k] = [
                root(lo, k, weights, left, children),
                root(k + 1, hi, weights, left, children),
            ];
            (2 * k + 2) as Id
        }
        let mut children = vec![[0; 2]; weights.len()];
        let root = root(
            0,
            weights.len(),
            &weights,
            law.ties == "left",
            &mut children,
        );
        Tree { root, children }
    }
    pub fn alternatives(&self, catalog: &[Law], ids: &[usize]) -> BTreeMap<Tree, Vec<usize>> {
        let mut map = BTreeMap::<_, Vec<_>>::new();
        for &id in ids {
            map.entry(self.tree(&catalog[id])).or_default().push(id);
        }
        map
    }

    pub fn execute(
        &self,
        tree: &Tree,
        model: Pin,
        context: &str,
        scope: Id,
        block: Option<Id>,
    ) -> Result<Json> {
        let mut edits = vec![];
        let mut bindings = vec![];
        let mut found = false;
        for (i, &value) in self.values.iter().enumerate() {
            let id = (2 * i + 1) as Id;
            edits.push(Edit::PutNode(
                id,
                Body::new("literal", id, &[("value", Value::Int(value))])?,
            ));
        }
        for (i, (cue, def, code)) in self.ops.iter().enumerate() {
            let id = (2 * i + 2) as Id;
            let mut operands = tree.children[i];
            if code % 2 == 1 {
                operands.swap(0, 1);
            }
            edits.push(Edit::PutNode(
                id,
                Body::new(
                    OPS[code / 2],
                    id,
                    &[
                        ("context", Value::Text(context)),
                        ("cue", Value::Text(cue)),
                        ("decision", Value::Uint(*def)),
                        ("enabled", Value::Bool(true)),
                        ("model", Value::Text(&hex(model))),
                        ("scope", Value::Uint(scope)),
                    ],
                )?,
            ));
            let mut row = vec![];
            for (slot, src) in operands.iter().enumerate() {
                let use_id = 2 * id + slot as Id;
                let mut e = edge(use_id, *src)?;
                if Some(use_id) == block && src % 2 == 0 {
                    e.body = Body::new("blocked", use_id, &[])?;
                    found = true;
                }
                row.push(e);
            }
            edits.push(Edit::SetRow(id, row));
            bindings.push(json!({"call":id,"cue":cue,"decision":def,"binding":train::binding(*code),"sources":operands}));
        }
        if block.is_some() && !found {
            return Err("not an intermediate use".into());
        }
        let mut store = Store::new();
        let p = commit(&store, &[], &edits)?.admit(&mut store)?;
        let execution = execution::receipt(&store, &Graph::open(&store, p)?)?;
        let out = execution["calls"]
            .as_array()
            .and_then(|cs| cs.iter().find(|c| c["id"] == tree.root))
            .ok_or("missing root")?;
        Ok(
            json!({"root":tree.root,"bindings":bindings,"execution":execution,"value":out["value"],
            "status":out["status"],"result":out["result"],"withheld":block}),
        )
    }
}
