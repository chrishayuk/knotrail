use super::*;
use serde::Serialize;
const BRANCH: &str = "feedback-v1";
const META: Id = 20_000_000;
const LIMIT: Id = 4096;
const MAX: Id = 1_000_000_000_000;
fn step(i: Id) -> Id {
    META + 8 * i
}
#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
struct Cost {
    child: String,
    spent: Id,
    complete: bool,
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Op {
    Fit {
        pin: String,
        mode: String,
        calls: Vec<Call>,
        rows: Vec<Row>,
        budget: Id,
        protocol: String,
    },
    Predict {
        pin: String,
        calls: Vec<Call>,
        rows: Vec<Row>,
        root: String,
        assign: Option<bool>,
    },
    Feedback {
        pin: String,
        child: String,
        spent: Id,
        complete: bool,
        alternate: Option<Cost>,
    },
    Revise {
        pin: String,
        step: Id,
        active: bool,
    },
    Read {
        pin: String,
    },
}
#[derive(Default, Serialize)]
struct Totals {
    n: Id,
    complete: Id,
    credit: i64,
}
impl Totals {
    fn add(&mut self, c: &Cost, budget: Id) {
        self.n += 1;
        if c.complete {
            self.complete += 1;
            self.credit += budget as i64 - c.spent as i64;
        }
    }
}
fn compare([a, b]: &[Totals; 2]) -> Option<bool> {
    if a.n == 0 || b.n == 0 {
        return None;
    }
    let rate = (b.complete * a.n).cmp(&(a.complete * b.n));
    Some(
        rate.then_with(|| {
            (b.credit as i128 * a.complete as i128).cmp(&(a.credit as i128 * b.complete as i128))
        })
        .is_gt(),
    )
}
fn flag(r: Record<'_>, k: &str) -> Result<bool> {
    match r.get(k) {
        Some(Value::Bool(v)) => Ok(v),
        _ => Err("missing flag".into()),
    }
}
fn meta(cursor: Id, count: Id, pending: bool, budget: Id, protocol: &str) -> Result<Edit> {
    if cursor >= META
        || count > LIMIT
        || !(1..=MAX).contains(&budget)
        || !matches!(protocol, "chosen" | "paired")
    {
        return Err("bounds or protocol".into());
    }
    Ok(Edit::PutNode(
        META,
        Body::new(
            "online_v1",
            META,
            &[
                ("cursor", Value::Uint(cursor)),
                ("count", Value::Uint(count)),
                ("pending", Value::Bool(pending)),
                ("budget", Value::Uint(budget)),
                ("protocol", Value::Text(protocol)),
            ],
        )?,
    ))
}
fn cost(id: Id, v: &Cost, role: &str) -> Result<Edit> {
    if v.child.trim().is_empty() || v.spent > MAX {
        return Err("child or cost".into());
    }
    Ok(Edit::PutNode(
        id,
        Body::new(
            role,
            id,
            &[
                ("child", Value::Text(&v.child)),
                ("spent", Value::Uint(v.spent)),
                ("complete", Value::Bool(v.complete)),
            ],
        )?,
    ))
}
fn price(g: &Graph, id: Id) -> Result<Cost> {
    let r = g.get(id)?.record;
    Ok(Cost {
        child: text(r, "child")?.into(),
        spent: field(r, "spent")?,
        complete: flag(r, "complete")?,
    })
}
fn activation(id: Id, active: bool) -> Result<Edit> {
    Ok(Edit::PutNode(
        id,
        Body::new(
            "include_observation",
            id,
            &[("active", Value::Bool(active))],
        )?,
    ))
}
type Obs = (authority::Row, bool, Cost, Option<Cost>);
fn equal(a: &authority::Row, b: &authority::Row) -> bool {
    a.attrs == b.attrs && a.arm == b.arm && a.pin == b.pin && a.permission == b.permission
}
fn inspect(store: &Store, p: Pin, preparing: bool) -> Result<J> {
    let g = Graph::open(store, p)?;
    let m = g.get(META)?.record;
    if m.label != "online_v1" {
        return Err("protocol revision".into());
    }
    let count = field(m, "count")?;
    let pending = flag(m, "pending")?;
    let budget = field(m, "budget")?;
    let protocol = text(m, "protocol")?;
    let fc = g.get(FIT)?.record;
    let source = text(fc, "source")?;
    let model = reopen(store, source)?;
    let lib = language::library(&model)?;
    let fit = read_rows(&g, FIT, &lib, None)?;
    if !fit.missing.is_empty() {
        return Err("unavailable teaching result".into());
    }
    let (sel, summary) = authority::fit(&fit.rows, text(fc, "mode")?)?;
    let mut training = BTreeSet::new();
    let mut events = BTreeSet::new();
    let mut offers = BTreeSet::new();
    for r in &fit.rows {
        training.insert(&r.group);
        events.insert(r.event.clone());
        offers.insert(r.offer.clone());
    }
    let mut obs: Vec<Obs> = vec![];
    let mut ledger = vec![];
    let mut last = J::Null;
    let mut actual = 0;
    let mut diagnostic = 0;
    let mut visits = fit.trace["visits"].as_u64().ok_or("cost")?;
    for i in 1..=count {
        let id = step(i);
        let mut b = read_rows(&g, id, &lib, None)?;
        if !b.missing.is_empty() || b.rows.len() != 1 {
            return Err("missing result or ambiguous event".into());
        }
        let r = b.rows.pop().unwrap();
        if training.contains(&r.group)
            || !events.insert(r.event.clone())
            || !offers.insert(r.offer.clone())
        {
            return Err("training overlap or repeated identity".into());
        }
        visits += b.trace["visits"].as_u64().ok_or("visits")?;
        let open = pending && i == count;
        let d = g.get(id + 1)?.record;
        let root = text(d, "root")?;
        let chosen = if open {
            let vote = authority::events(
                &fit.rows,
                &sel,
                fit.rows[0].attrs.len(),
                std::slice::from_ref(&r),
            )?;
            let mut totals = [Totals::default(), Totals::default()];
            let mut excluded = 0;
            for (old, which, c, alt) in &obs {
                if !equal(old, &r) {
                    continue;
                }
                if old.group == r.group {
                    excluded += 1;
                    continue;
                }
                totals[*which as usize].add(c, budget);
                if let Some(other) = alt {
                    totals[(!*which) as usize].add(other, budget);
                }
            }
            let review = compare(&totals);
            let suggestion = review.unwrap_or(!vote[0]["choice"].is_null());
            let assigned = flag(d, "assigned")?;
            let action = if assigned {
                flag(d, "review")?
            } else {
                suggestion
            };
            if !preparing && (flag(d, "review")? != action || flag(d, "suggested")? != suggestion) {
                return Err("decision replay mismatch".into());
            }
            last = json!({"step":i,"offer":r.offer,"root":root,"review":action,"suggested":suggestion,"assigned":assigned,
      "chosen":action.then_some(&r.offer),"from_feedback":review.is_some(),"cell":totals,"excluded_siblings":excluded,
      "prior":vote[0],"query":b.trace});
            action
        } else {
            flag(d, "review")?
        };
        let mut receipt = json!({"step":i,"event":r.event,"group":r.group,"offer":r.offer,"root":root,
       "review":chosen,"assigned":flag(d,"assigned")?,"decision":id+1});
        if !open {
            let active = flag(g.get(id + 4)?.record, "active")?;
            let c = price(&g, id + 2)?;
            let alt = (protocol == "paired")
                .then(|| price(&g, id + 3))
                .transpose()?;
            actual += c.spent;
            diagnostic += alt.as_ref().map_or(0, |x| x.spent);
            receipt["active"] = json!(active);
            receipt["credit"] = json!(c.complete.then_some(budget as i64 - c.spent as i64));
            receipt["observed"] = json!(c);
            receipt["alternate"] = json!(alt);
            receipt["decision_pin"] = json!(text(g.get(id + 5)?.record, "decision_pin")?);
            if active {
                obs.push((r, chosen, c, alt));
            }
        }
        ledger.push(receipt);
    }
    Ok(
        json!({"ok":true,"pin":hex(p),"content":hex(g.state()),"producer_pin":source,"protocol":protocol,"budget":budget,
  "steps":count,"pending":pending,"actual_spent":actual,"alternate_spent":diagnostic,"visits":visits,"prospective_visits":if pending{visits}else{0},
  "ledger":ledger,"decision":last,"selected":summary["selected"],"teaching_visits":fit.trace["visits"]}),
    )
}
fn decision(n: Id, root: &str, assigned: bool, suggested: bool, review: bool) -> Result<Edit> {
    Ok(Edit::PutNode(
        n,
        Body::new(
            "investment",
            n,
            &[
                ("root", Value::Text(root)),
                ("assigned", Value::Bool(assigned)),
                ("suggested", Value::Bool(suggested)),
                ("review", Value::Bool(review)),
            ],
        )?,
    ))
}
fn respond(path: &Path, op: Op) -> Result<J> {
    let mut repo = Repository::open(path, Durability::Device)?;
    let mut store = repo.load(Verify::Now)?;
    let pin = match &op {
        Op::Fit { pin, .. }
        | Op::Predict { pin, .. }
        | Op::Feedback { pin, .. }
        | Op::Read { pin }
        | Op::Revise { pin, .. } => pin,
    };
    let g = reopen(&store, pin)?;
    let parent = g.commit();
    if matches!(op, Op::Read { .. }) {
        return inspect(&store, parent, false);
    }
    let head = repo.head(BRANCH)?;
    let first = matches!(op, Op::Fit { .. });
    if (first && head.is_some_and(|p| p != parent)) || (!first && head != Some(parent)) {
        return Err("stale branch".into());
    }
    let edits = if let Op::Fit {
        pin,
        mode,
        calls,
        rows,
        budget,
        protocol,
    } = op
    {
        if g.nodes()?.iter().any(|n| n.id >= FIT) || g.get(1)?.record.label != "definition" {
            return Err("original producer required".into());
        }
        let end = FIT + 2 + (calls.len() * 3 + rows.len()) as Id;
        let mut edits = declare(&g, FIT, &pin, &mode, calls, rows)?;
        edits.push(meta(end, 0, false, budget, &protocol)?);
        edits.push(Edit::SetRow(META, vec![link(META, 0, FIT, "training")?]));
        edits
    } else {
        let m = g.get(META)?.record;
        let count = field(m, "count")?;
        let pending = flag(m, "pending")?;
        let cursor = field(m, "cursor")?;
        let budget = field(m, "budget")?;
        let protocol = text(m, "protocol")?;
        match op {
            Op::Predict {
                rows,
                calls,
                root,
                assign,
                ..
            } if !pending => {
                if root.trim().is_empty() || calls.is_empty() || calls.len() > 12 || rows.len() != 1
                {
                    return Err("need deployment, one offer, 1..12 calls".into());
                }
                let i = count + 1;
                let id = step(i);
                let base = cursor + calls.len() as Id * 3;
                let mut edits = declare_at(
                    &g,
                    id,
                    text(g.get(FIT)?.record, "source")?,
                    "episode",
                    calls,
                    rows,
                    cursor,
                )?;
                edits.push(meta(base + 1, i, true, budget, protocol)?);
                let mut edges = vec![
                    link(id + 1, 0, base, "offer")?,
                    link(id + 1, 1, FIT, "policy")?,
                ];
                if i > 1 {
                    edges.push(link(id + 1, 2, step(i - 1) + 5, "previous")?)
                }
                let pos = edits.len();
                edits.push(decision(
                    id + 1,
                    &root,
                    assign.is_some(),
                    false,
                    assign.unwrap_or(false),
                )?);
                edits.push(Edit::SetRow(id + 1, edges));
                edits.push(Edit::SetRow(
                    META,
                    vec![
                        link(META, 0, FIT, "training")?,
                        link(META, 1, id + 1, "pending")?,
                    ],
                ));
                let tmp = commit(&store, &[parent], &edits)?.admit(&mut store)?;
                let trial = inspect(&store, tmp, true)?;
                let choice = &trial["decision"];
                edits[pos] = decision(
                    id + 1,
                    &root,
                    assign.is_some(),
                    choice["suggested"] == true,
                    choice["review"] == true,
                )?;
                edits
            }
            Op::Feedback {
                pin,
                child,
                spent,
                complete,
                alternate,
            } if pending => {
                if alternate.is_some() != (protocol == "paired") {
                    return Err("wrong comparator protocol".into());
                }
                let id = step(count);
                let mut e = vec![
                    cost(
                        id + 2,
                        &Cost {
                            child,
                            spent,
                            complete,
                        },
                        "observed",
                    )?,
                    activation(id + 4, true)?,
                    Edit::PutNode(
                        id + 5,
                        Body::new(
                            "consequence",
                            id + 5,
                            &[("decision_pin", Value::Text(&pin))],
                        )?,
                    ),
                    meta(cursor, count, false, budget, protocol)?,
                ];
                let mut links = vec![
                    link(id + 5, 0, id + 1, "decision")?,
                    link(id + 5, 1, id + 2, "actual")?,
                    link(id + 5, 2, id + 4, "standing")?,
                ];
                if let Some(c) = alternate {
                    e.push(cost(id + 3, &c, "alternate")?);
                    links.push(link(id + 5, 3, id + 3, "alternate")?);
                }
                e.push(Edit::SetRow(id + 5, links));
                e.push(Edit::SetRow(
                    META,
                    vec![
                        link(META, 0, FIT, "training")?,
                        link(META, 1, id + 5, "history")?,
                    ],
                ));
                e
            }
            Op::Revise {
                step: i, active, ..
            } if !pending && i > 0 && i <= count => {
                let n = step(i) + 4;
                if flag(g.get(n)?.record, "active")? == active {
                    return Err("unchanged".into());
                }
                vec![activation(n, active)?]
            }
            _ => return Err("unexpected phase or step".into()),
        }
    };
    let c = commit(&store, &[parent], &edits)?;
    let next = c.clone().admit(&mut store)?;
    let out = inspect(&store, next, false)?;
    if first && head.is_none() {
        repo.branch_at(BRANCH, parent, &store)?;
    }
    repo.publish(BRANCH, &c, &[])?;
    Ok(out)
}
pub fn serve() -> Result<()> {
    let path = std::env::args().nth(1).ok_or("feedback PATH")?;
    for line in io::stdin().lock().lines() {
        let result = serde_json::from_str(&line?)
            .map_err(Into::into)
            .and_then(|op| respond(Path::new(&path), op));
        println!(
            "{}",
            result.unwrap_or_else(|e| json!({"ok":false,"error":e.to_string()}))
        );
    }
    Ok(())
}
