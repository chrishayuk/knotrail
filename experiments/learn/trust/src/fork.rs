//! Change visibility only, on a separate native branch.
use super::*;
const ALT: &str = "suppressed";
const Q: Id = 8048;
const SELECTED: Id = 12242;
fn mask(g: &Graph<'_>) -> R<Write> {
    let id = edge(g, Q, 0, "Assessment")?;
    let r = g.get(id)?.record;
    check(prop(r, "observed")? == 1, "not visible")?;
    let mut props = Vec::new();
    for (key, value) in r.properties() {
        props.push((
            key,
            if key == "observed" {
                Value::Int(0)
            } else {
                value
            },
        ));
    }
    Ok(Write(vec![Edit::PutNode(
        id,
        Body::new(r.label, id, &props)?,
    )]))
}
pub fn record(repo: &mut Repository, s: &mut Store<'_>, parent: Pin) -> R<()> {
    repo.branch_at(ALT, parent, s)?;
    let change = commit(s, &[parent], &mask(&Graph::open(s, parent)?)?.0)?;
    repo.publish(ALT, &change, &[])?;
    let changed = change.admit(s)?;
    let (events, _) = run::score(&Graph::open(s, changed)?)?;
    let receipt = commit(s, &[changed], &events.0)?;
    repo.publish(ALT, &receipt, &[])?;
    Ok(())
}
pub fn audit(repo: &Repository, s: &Store<'_>, g: &Graph<'_>, original: &Graph<'_>) -> R<J> {
    let p = repo.head(ALT)?.ok_or("missing counterfactual")?;
    let alternate = Graph::open(s, p)?;
    let changed = parent(&alternate)?;
    check(
        commit(s, &[g.commit()], &mask(g)?.0)?.pin() == changed,
        "unexpected intervention",
    )?;
    let (events, _) = run::score(&Graph::open(s, changed)?)?;
    check(
        commit(s, &[changed], &events.0)?.pin() == p,
        "intervention replay",
    )?;
    let mut unaffected = 0;
    for u in original.row(fixture::OUTPUT)?.uses() {
        if edge(original, u.target, 1, "Episode")? == 7002 {
            continue;
        }
        for tick in &original.row(u.target)?.uses()[2..] {
            check(
                original.get(tick.target)? == alternate.get(tick.target)?
                    && original.row(tick.target)? == alternate.row(tick.target)?,
                "unrelated change",
            )?;
        }
        unaffected += 1;
    }
    let mut pair = vec![];
    for graph in [original, &alternate] {
        let mut suffix = vec![];
        for t in 0..T {
            let tick = edge(graph, SELECTED, t + 2, "Decision")?;
            if t < 12 {
                check(
                    original.get(tick)? == alternate.get(tick)?
                        && original.row(tick)? == alternate.row(tick)?,
                    "prefix drift",
                )?;
                continue;
            }
            let r = graph.get(tick)?.record;
            if t == 12 {
                check(
                    edge(graph, tick, 0, "Request")? == Q
                        && prop(r, "execute")? == 2
                        && prop(r, "promote")? == 2
                        && prop(r, "child_fee")? == 1
                        && prop(r, "direct_fee")? == 1,
                    "unmatched purchase",
                )?;
            }
            suffix.push(json!([
                prop(r, "execute")?,
                prop(r, "promote")?,
                prop(r, "direct_utility")?,
                prop(r, "child_utility")?
            ]));
        }
        pair.push(suffix);
    }
    Ok(
        json!({"request":Q,"history":SELECTED,"unchanged_histories":unaffected,"parent":hex(changed),"head":hex(p),"suffixes":pair}),
    )
}
