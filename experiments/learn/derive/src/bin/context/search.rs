//! Opaque attribute projections. Core executes every distinct candidate tree.
//! The projection policy is an experimental consumer of those outcomes.
use super::*;
use examples::{example, example_edits, rules};
use grammar::{Frame, Law, Rules};
use std::collections::BTreeSet;
type Keys = Vec<String>;

fn keys(a: &Attributes) -> Keys {
    a.keys().cloned().collect()
}
fn project(a: &Attributes, subset: &Keys) -> Attributes {
    subset.iter().map(|k| (k.clone(), a[k].clone())).collect()
}

struct Bucket {
    id: Id,
    mask: Id,
    attrs: Attributes,
    support: Vec<Id>,
    scores: Vec<u64>,
}
impl Bucket {
    fn edits(&self) -> Result<[Edit; 2]> {
        let names = (0..self.scores.len())
            .map(|i| format!("score{i:03}"))
            .collect::<Vec<_>>();
        let mut props = fields(&self.attrs);
        props.push(("mask", Value::Uint(self.mask)));
        for (name, &score) in names.iter().zip(&self.scores) {
            props.push((name.as_str(), Value::Uint(score)));
        }
        let uses = self
            .support
            .iter()
            .map(|&id| edge(LINKS + 64 * (id - EXAMPLES) + self.mask, id))
            .collect::<Result<_>>()?;
        Ok([
            Edit::PutNode(self.id, Body::new("scope", self.id, &props)?),
            Edit::SetRow(self.id, uses),
        ])
    }
}

fn masks(mode: Mode, names: &Keys, fixed: &Keys) -> Result<Vec<(Id, Keys)>> {
    if names.len() > 6 {
        return Err("at most six compound attributes".into());
    }
    if !fixed.iter().all(|k| names.contains(k)) {
        return Err("fixed key outside schema".into());
    }
    let mut result = vec![];
    for mask in 0..(1u64 << names.len()) {
        let subset = names
            .iter()
            .enumerate()
            .filter(|(i, _)| mask & (1 << i) != 0)
            .map(|(_, k)| k.clone())
            .collect::<Keys>();
        if match mode {
            Mode::Pooled => mask == 0,
            Mode::Fixed => &subset == fixed,
            _ => true,
        } {
            result.push((mask, subset));
        }
    }
    Ok(result)
}

pub fn fit(g: &Graph<'_>, mut extra: Vec<Lesson>) -> Result<Vec<Edit>> {
    let rules = rules(g)?;
    let laws = grammar::laws();
    let ids = (0..laws.len()).collect::<Vec<_>>();
    let mut edits = vec![];
    let mut examples = g
        .nodes()?
        .into_iter()
        .filter(|n| n.record.label == "example")
        .map(|n| example(n.record))
        .collect::<Result<Vec<_>>>()?;
    let old = examples.len();
    examples.append(&mut extra);
    let Some((first, _, _)) = examples.first() else {
        return Ok(edits);
    };
    let schema = keys(first);
    let fixed = keys(&stored(g.get(CONFIG)?.record)?);
    let subsets = masks(Mode::read(g)?, &schema, &fixed)?;
    let mut buckets = BTreeMap::new();
    for (i, lesson) in examples.iter().enumerate() {
        let id = EXAMPLES + i as Id;
        let (attrs, expr, target) = lesson;
        if keys(attrs) != schema {
            return Err("compound attribute schema changed".into());
        }
        let frame = Frame::resolve(expr, &rules)?
            .ok_or("compound needs resolved single-operation bindings")?;
        if i >= old {
            edits.extend(example_edits(id, lesson, &rules)?);
        }
        let mut matching = vec![];
        // A single assessment per tree, reused in all candidate partitions.
        for (tree, group) in frame.alternatives(&laws, &ids) {
            let row = frame.execute(
                &tree,
                g.commit(),
                &serde_json::to_string(attrs)?,
                POOL,
                None,
            )?;
            if row["value"].as_i64() == Some(*target) {
                matching.extend(group);
            }
        }
        for (mask, subset) in &subsets {
            let projected = project(attrs, subset);
            let b = buckets.entry(projected.clone()).or_insert_with(|| Bucket {
                id: POOL + 64 * i as Id + mask,
                mask: *mask,
                attrs: projected,
                support: vec![],
                scores: vec![0; laws.len()],
            });
            b.support.push(id);
            for &k in &matching {
                b.scores[k] += 1;
            }
        }
    }
    for b in buckets.values() {
        edits.extend(b.edits()?);
    }
    Ok(edits)
}

struct Cell {
    id: Id,
    support: Vec<Id>,
    winners: Vec<usize>,
}
type Partition = BTreeMap<Attributes, Cell>;
struct Model {
    rules: Rules,
    laws: Vec<Law>,
    mode: Mode,
    schema: Keys,
    partitions: BTreeMap<Keys, Partition>,
    selected: Vec<Keys>,
    count: usize,
}
fn consistent(b: &Partition) -> bool {
    b.values().all(|cell| !cell.winners.is_empty())
}
fn shortest(sets: impl Iterator<Item = Keys>) -> Vec<Keys> {
    let mut selected = sets.collect::<Vec<_>>();
    let min = selected.iter().map(Vec::len).min();
    selected.retain(|s| Some(s.len()) == min);
    selected
}
impl Model {
    fn load(g: &Graph<'_>) -> Result<Self> {
        let laws = grammar::laws();
        let mode = Mode::read(g)?;
        let mut schema = vec![];
        let mut count = 0;
        let mut partitions = BTreeMap::<Keys, Partition>::new();
        for n in g.nodes()? {
            if n.record.label == "example" {
                if count == 0 {
                    schema = keys(&stored(n.record)?);
                }
                count += 1;
            }
            if n.record.label != "scope" {
                continue;
            }
            let attrs = stored(n.record)?;
            let support = g
                .row(n.id)?
                .uses()
                .iter()
                .map(|e| e.target)
                .collect::<Vec<_>>();
            let mut winners = vec![];
            for i in 0..laws.len() {
                let Some(Value::Uint(score)) = n.record.get(&format!("score{i:03}")) else {
                    return Err("missing score".into());
                };
                if score == support.len() as u64 {
                    winners.push(i);
                }
            }
            partitions.entry(keys(&attrs)).or_default().insert(
                attrs,
                Cell {
                    id: n.id,
                    support,
                    winners,
                },
            );
        }
        let selected = match mode {
            Mode::Exhaustive => shortest(
                partitions
                    .iter()
                    .filter(|(_, p)| consistent(p))
                    .map(|(k, _)| k.clone()),
            ),
            Mode::Local => vec![],
            _ => partitions.keys().cloned().collect(),
        };
        Ok(Self {
            rules: rules(g)?,
            laws,
            mode,
            schema,
            partitions,
            selected,
            count,
        })
    }

    fn query(&self, model: Pin, (attrs, expr): Query, block: Option<Id>) -> Result<Json> {
        let Some(frame) = Frame::resolve(&expr, &self.rules)? else {
            return Ok(json!({"status":"unresolved_binding","value":null}));
        };
        let single = expr.len() == 3;
        if !single && self.count > 0 && keys(&attrs) != self.schema {
            return Err("compound query schema mismatch".into());
        }
        let selected = if single || self.count == 0 {
            vec![]
        } else if self.mode == Mode::Local {
            shortest(
                self.partitions
                    .iter()
                    .filter(|(k, p)| {
                        p.get(&project(&attrs, k))
                            .is_some_and(|c| !c.winners.is_empty())
                    })
                    .map(|(k, _)| k.clone()),
            )
        } else {
            self.selected.clone()
        };
        let mut ids = BTreeSet::new();
        let mut scopes = vec![];
        let mut reason = None;
        if single {
            ids.insert(0);
        } else if self.count == 0 {
            reason = Some("no_grouping_evidence");
        } else if selected.is_empty() {
            reason = Some("inconsistent");
        }
        for k in &selected {
            let Some(cell) = self.partitions[k].get(&project(&attrs, k)) else {
                reason = Some("unknown_projection");
                continue;
            };
            scopes.push(cell.id);
            if cell.winners.is_empty() {
                reason = Some("inconsistent");
            }
            ids.extend(cell.winners.iter().copied());
        }
        let winners = ids.into_iter().collect::<Vec<_>>();
        let trees = frame.alternatives(&self.laws, &winners);
        if reason.is_none() && trees.len() != 1 {
            reason = Some("ambiguous");
        }
        let mut row = if let Some(status) = reason {
            json!({"status":status,"value":null,"result":null})
        } else {
            // Bind every qualifying scope to the query, including ties.
            let evidence = serde_json::to_string(&(&attrs, &scopes))?;
            frame.execute(
                trees.first_key_value().unwrap().0,
                model,
                &evidence,
                scopes.first().copied().unwrap_or(0),
                block,
            )?
        };
        row["selected"] = json!(selected);
        row["scopes"] = json!(scopes);
        row["trees"] = json!(trees.len());
        row["context"] = json!(attrs);
        Ok(row)
    }
}
pub fn inspect(g: &Graph<'_>) -> Result<Json> {
    let m = Model::load(g)?;
    let mut report = train::inspect(g)?;
    for edit in fit(g, vec![])? {
        match edit {
            Edit::PutNode(id, body) if g.get(id)?.record == body.record() => {}
            Edit::SetRow(id, edges)
                if g.row(id)?
                    .uses()
                    .iter()
                    .map(|e| e.declaration())
                    .eq(edges.iter().cloned()) => {}
            _ => return Err("projection replay mismatch".into()),
        }
    }
    report["invocation_implementation"] = report["implementation"].clone();
    report["implementation"] = json!(hex(knotrail::pin(
        b"LEARN-CONTEXT-001/1 all smallest exact projections, tree agreement"
    )));
    report["single_observations"] = report["observations"].clone();
    report["observations"] =
        json!(report["single_observations"].as_u64().unwrap() + m.count as u64);
    report["search"] = json!(m.mode.name());
    report["schema"] = json!(m.schema);
    report["priority_classes"] = json!(["add", "sub", "sub_swapped", "mul"]);
    report["catalog"] = json!(m.laws);
    report["selected"] = json!(m.selected);
    report["hypotheses"]=Json::Array(m.partitions.iter().map(|(k,p)|{
        let buckets:Vec<_>=p.iter().map(|(a,c)|json!({"id":c.id,"context":a,"support":c.support,"survivors":c.winners})).collect();
        json!({"keys":k,"consistent":consistent(p),"selected":m.selected.contains(k),"buckets":buckets})
    }).collect());
    report["projection_replayed"] = json!(true);
    Ok(report)
}
pub fn predict(graph: &Graph<'_>, queries: Vec<Query>, block: Option<Id>) -> Result<Json> {
    let m = Model::load(graph)?;
    let rows = queries
        .into_iter()
        .map(|q| m.query(graph.commit(), q, block))
        .collect::<Result<Vec<_>>>()?;
    if block.is_some() && rows[0]["status"] != "missing" {
        return Err("no justified use to withhold".into());
    }
    Ok(
        json!({"ok":true,"protocol":PROTOCOL,"pin":hex(graph.commit()),"state":hex(graph.state()),"search":m.mode.name(),"rows":rows}),
    )
}
