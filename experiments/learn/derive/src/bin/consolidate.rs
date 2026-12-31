//! Research-only consolidation policy over a private copy of an INVENT-001 graph.
use knotrail::{ordered2::*, Id, Pin};
use knotrail_learn::replay::reopen;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as J};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, BufRead},
    path::Path,
    sync::Arc,
    time::Instant,
};
#[path = "invent/language.rs"]
mod language;
#[path = "invent/search.rs"]
mod search;
use language::*;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const BRANCH: &str = "invent";
fn hex(p: Pin) -> String {
    p.iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct History {
    id: Id,
    inputs: Vec<[i64; 2]>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    pin: String,
    history: Vec<History>,
    horizon: u32,
    commit: bool,
}

#[derive(Default, Serialize)]
struct Cost {
    original_reopen: u64,
    original_evidence_audit: u64,
    original_usage: u64,
    search: u64,
    trial_evidence: u64,
    trial_usage: u64,
    native_requalification: u64,
    native_usage: u64,
}
impl Cost {
    fn sum(&self) -> u64 {
        self.original_reopen
            + self.original_evidence_audit
            + self.original_usage
            + self.search
            + self.trial_evidence
            + self.trial_usage
            + self.native_requalification
            + self.native_usage
    }
}
fn usage(terms: &[Term], history: &[History]) -> (Vec<Option<i64>>, Vec<u64>) {
    let mut answers = vec![];
    let mut totals = vec![0; terms.len()];
    for h in history {
        let i = h.id as usize - 1;
        for &[x, y] in &h.inputs {
            let (value, work) = execute(&terms[i], x, y);
            totals[i] += work as u64;
            answers.push(value)
        }
    }
    (answers, totals)
}
fn evidence(terms: &[Term], lib: &[Entry]) -> (Vec<usize>, u64) {
    let mut failed = vec![];
    let mut total = 0u64;
    for (i, (t, e)) in terms.iter().zip(lib).enumerate() {
        for &[x, y, z] in &e.evidence {
            let (value, work) = execute(t, x, y);
            total += work as u64;
            if value != Some(z) {
                failed.push(i + 1)
            }
        }
    }
    (failed, total)
}

// Inspect the actual call positions in the compiled INVENT term. Only preflight
// uses this view. A change must also pass the original graph compiler and evaluator.
fn replace(t: &Term, old: &Term, new: &Term) -> Term {
    if Arc::ptr_eq(old, t) {
        return new.clone();
    }
    if t.1.is_empty() {
        return t.clone();
    }
    node(&t.0, t.1.iter().map(|a| replace(a, old, new)).collect())
}
fn depth(t: &Term) -> usize {
    let call = usize::from(t.0 == "apply");
    t.1.iter()
        .enumerate()
        .map(|(i, x)| depth(x) + usize::from(call == 1 && i == 2))
        .max()
        .unwrap_or(0)
}

// Use the original emitter on the earlier prefix. Remap just the fresh body
// occurrences to avoid modifying any prior use, node, grant or observation.
fn redirect(g: &Graph<'_>, lib: &[Entry], index: usize, new: &Term) -> Result<Vec<Edit>> {
    let target = index as Id + 1;
    let source = acquire(new, &lib[..index], &[])?;
    let offset = g
        .nodes()?
        .iter()
        .map(|n| n.id)
        .max()
        .ok_or("empty graph")?
        .max(2_000_000)
        .checked_add(1)
        .ok_or("node overflow")?;
    let mut map = BTreeMap::new();
    let mut edits = vec![];
    for edit in &source {
        if let Edit::PutNode(id, body) = edit {
            if *id != target {
                let assigned = offset.checked_add(map.len() as Id).ok_or("node overflow")?;
                map.insert(*id, assigned);
                edits.push(Edit::PutNode(
                    assigned,
                    Body::new(body.record().label, assigned, &[])?,
                ))
            }
        }
    }
    for edit in source {
        if let Edit::SetRow(id, mut row) = edit {
            if id == target {
                let mut edge = g
                    .row(target)?
                    .uses()
                    .first()
                    .ok_or("missing root")?
                    .declaration();
                edge.target = map[&row[0].target];
                edits.push(Edit::ReplaceEdge(edge));
            } else {
                let owner = map[&id];
                for (i, edge) in row.iter_mut().enumerate() {
                    edge.id = owner
                        .checked_mul(4)
                        .and_then(|base| base.checked_add(i as Id))
                        .ok_or("edge overflow")?;
                    edge.body = Body::new("operand", edge.id, &[])?;
                    if let Some(&to) = map.get(&edge.target) {
                        edge.target = to
                    }
                }
                edits.push(Edit::SetRow(owner, row))
            }
        }
    }
    Ok(edits)
}

fn offers(lib: &[Entry], index: usize) -> (Vec<usize>, Vec<Vec<usize>>) {
    let eligible = lib[..index]
        .iter()
        .enumerate()
        .filter_map(|(i, e)| e.promoted.then_some(i + 1))
        .collect::<Vec<_>>();
    let mut choices = vec![vec![]];
    choices.extend(eligible.iter().map(|&i| vec![i]));
    // A joint bid from the first three eligible definitions is a separate
    // alternative to single-ingredient bids. Use original order for stable ties.
    if eligible.len() > 1 {
        choices.push(eligible.iter().take(3).copied().collect())
    }
    (eligible, choices)
}
fn count(depth: usize, loops: bool, parents: usize) -> u64 {
    let k = 3 + parents as u64;
    let mut n = 6 + 6u64.pow(4);
    for (i, catalan) in [1, 2, 5].into_iter().enumerate().take(depth) {
        n += catalan * 6u64.pow(i as u32 + 2) * k.pow(i as u32 + 1);
    }
    if loops {
        n += 36 * 64 * k * 7;
    }
    n
}

fn plan(path: &Path, r: Request) -> Result<J> {
    if !(1..=1_000_000).contains(&r.horizon)
        || r.history.is_empty()
        || r.history.len() > 4096
        || r.history.iter().map(|h| h.inputs.len()).sum::<usize>() > 65536
    {
        return Err("horizon or history bounds".into());
    }
    let mut cost = Cost::default();
    let opened = Instant::now();
    let mut repo = Repository::open(path, Durability::Device)?;
    let mut store = repo.load(Verify::Now)?;
    let g = reopen(&store, &r.pin)?;
    let parent = g.commit();
    if repo.head(BRANCH)? != Some(parent) {
        return Err("stale pin".into());
    }
    let original = hex(g.state());
    let lib = library(&g)?;
    let open_us = opened.elapsed().as_micros();
    if lib.is_empty()
        || lib.len() > 32
        || r.history
            .iter()
            .any(|h| h.inputs.is_empty() || h.id == 0 || h.id > lib.len() as Id)
    {
        return Err("invalid history".into());
    }
    let terms = lib.iter().map(|e| e.term.clone()).collect::<Vec<_>>();
    // library() already replays every stored lesson. Independently measure
    // that pass by one more exact replay, charging both.
    let (errors, checked) = evidence(&terms, &lib);
    if !errors.is_empty() {
        return Err("stored lesson mismatch".into());
    }
    cost.original_reopen = checked;
    cost.original_evidence_audit = checked;
    let (answers, old) = usage(&terms, &r.history);
    cost.original_usage = old.iter().sum();
    let index = (0..lib.len())
        .max_by_key(|&i| (old[i], std::cmp::Reverse(i)))
        .ok_or("missing target")?;
    let target = &lib[index];
    if target.evidence.is_empty() {
        return Err("target has no stored lessons".into());
    }
    let (eligible, choices) = offers(&lib, index);
    let pool = r
        .history
        .iter()
        .filter(|h| h.id as usize == index + 1)
        .flat_map(|h| h.inputs.iter().copied())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    if pool.len() > 512 {
        return Err("maximum 512 unique target inputs".into());
    }
    let mut report = json!({"ok":true,"protocol":"LEARN-CONSOLIDATE-001/1","pin":r.pin,"parent":r.pin,
        "content":original,"adopted":false,"would_adopt":false,"horizon":r.horizon,"target":index+1,
        "eligible":eligible,"original_body":target.term.display(),"original_call_depth":depth(&target.term),
        "original_visits":old,"history_count":answers.len(),"original_refused":answers.iter().filter(|x|x.is_none()).count(),
        "lessons":lib.iter().map(|e|e.evidence.len()).sum::<usize>(),"open_us":open_us});
    let mut rounds = vec![];
    let mut searches = 0u64;
    let mut seen = BTreeSet::new();

    let mut reason = "no_repaying_change";
    let mut graph_us = 0;
    let mut best = cost.original_usage;
    let mut total_tried = 0u64;
    let forecast = cost.original_usage * r.horizon as u64;
    // One sweep, shallow before deep. A pass may exceed its lower bound,
    // and the full cost of that pass remains charged even if it fails.
    'plans: for (d, loops) in [(1, false), (2, false), (3, false), (0, true)] {
        for choice in &choices {
            let minimum = count(d, loops, choice.len());
            if minimum + cost.sum() >= forecast {
                reason = "insufficient_forecast";
                break 'plans;
            }
            let prior = lib[..index]
                .iter()
                .enumerate()
                .map(|(i, e)| Entry {
                    term: e.term.clone(),
                    promoted: choice.contains(&(i + 1)),
                    evidence: vec![],
                })
                .collect::<Vec<_>>();
            let started = Instant::now();
            let (found, stats) =
                search::discover(&prior, &target.evidence, &pool, loops, loops, d, false)?;
            searches += started.elapsed().as_micros() as u64;
            let tried = stats["tried"].as_u64().ok_or("search count")?;
            if tried != minimum {
                return Err("enumeration accounting".into());
            }
            total_tried += tried;
            cost.search += stats["visits"].as_u64().ok_or("search work")?;
            rounds.push(json!({"offer":choice,"depth":d,"loops":loops,"tried":tried,"visits":stats["visits"],"checks":stats["checks"],"matched":stats["matches"],"partial":stats["partial"],"signatures":stats["signatures"],"dependencies":stats["dependencies"],"decision":"no_unique_fit"}));
            let record = rounds.last_mut().unwrap();
            let Some(t) = found else { continue };
            let body = t.display();
            record["body"] = json!(body);
            if !seen.insert((body.clone(), stats["dependencies"].to_string())) {
                record["decision"] = json!("same_expression");
                continue;
            }
            let rewritten = terms
                .iter()
                .map(|x| replace(x, &target.term, &t))
                .collect::<Vec<_>>();
            let (failures, verify) = evidence(&rewritten, &lib);
            let (values, work) = usage(&rewritten, &r.history);
            let used: u64 = work.iter().sum();
            cost.trial_evidence += verify;
            cost.trial_usage += used;
            let changed = answers.iter().zip(&values).filter(|(a, b)| a != b).count();
            record["failed_lesson_definitions"] = json!(failures);
            record["changed"] = json!(changed);
            record["trial_evidence"] = json!(verify);
            record["trial_visits"] = json!(work);
            record["call_depth"] = json!(depth(&t));
            if !failures.is_empty() || changed != 0 {
                record["decision"] = json!("failed_preservation");
                continue;
            }
            if used >= cost.original_usage {
                record["decision"] = json!("no_saving");
                continue;
            }
            let savings = (cost.original_usage - used) * r.horizon as u64;
            if savings <= cost.sum() + verify + used {
                record["decision"] = json!("cannot_repay");
                continue;
            }
            let started = Instant::now();
            let g = reopen(&store, &r.pin)?;
            let edits = redirect(&g, &lib, index, &t)?;
            let next = commit(&store, &[parent], &edits)?;
            let pin = next.clone().admit(&mut store)?;
            let trial = reopen(&store, &hex(pin))?;
            let actual = library(&trial)?;
            cost.native_requalification += verify;
            if actual.len() != lib.len()
                || actual.iter().zip(&lib).enumerate().any(|(i, (a, b))| {
                    a.promoted != b.promoted
                        || a.evidence != b.evidence
                        || a.term.display() != rewritten[i].display()
                })
            {
                return Err("native trial disagrees".into());
            }
            let applied = actual.iter().map(|e| e.term.clone()).collect::<Vec<_>>();
            let (native_values, native_work) = usage(&applied, &r.history);
            cost.native_usage += native_work.iter().sum::<u64>();
            if native_values != answers || native_work != work {
                return Err("native history mismatch".into());
            }
            graph_us = started.elapsed().as_micros();
            record["decision"] = json!("repays");
            best = used;
            report["candidate_pin"] = json!(hex(pin));
            report["candidate_content"] = json!(hex(trial.state()));
            report["trial_segment_bytes"] = json!(next.segment().bytes().len());
            report["would_adopt"] = json!(true);
            report["break_even_replays"] = json!(cost.sum() / (cost.original_usage - used) + 1);
            reason = "preview";
            if r.commit {
                let published = Instant::now();
                repo.publish(BRANCH, &next, &[])?;
                report["publish_us"] = json!(published.elapsed().as_micros());
                report["pin"] = json!(hex(pin));
                report["content"] = json!(hex(trial.state()));
                report["adopted"] = json!(true);
                reason = "adopted";
            }
            break 'plans;
        }
    }
    report["decision"] = json!(reason);
    report["rounds"] = json!(rounds);
    report["candidates"] = json!(total_tried);
    report["search_us"] = json!(searches);
    report["native_trial_us"] = json!(graph_us);
    report["cost"] = json!(cost);
    report["planning_visits"] = json!(cost.sum());
    report["old_visits"] = json!(cost.original_usage);
    report["chosen_visits"] = json!(best);
    report["forecast_baseline"] = json!(forecast);
    report["forecast_plan"] = json!(cost.sum() + best * r.horizon as u64);
    report["forecast_net"] = json!(forecast as i64 - (cost.sum() + best * r.horizon as u64) as i64);
    Ok(report)
}
fn process(path: &Path, r: Request) -> Result<J> {
    let start = Instant::now();
    let before = path.metadata()?.len();
    let mut response = plan(path, r)?;
    response["file_bytes_before"] = json!(before);
    response["file_bytes_after"] = json!(path.metadata()?.len());
    response["elapsed_us"] = json!(start.elapsed().as_micros());
    Ok(response)
}
fn main() -> Result<()> {
    let path = std::env::args_os().nth(1).ok_or("consolidate PATH")?;
    for line in io::stdin().lock().lines() {
        let ans = serde_json::from_str(&line?)
            .map_err(Into::into)
            .and_then(|r| process(Path::new(&path), r));
        println!(
            "{}",
            ans.unwrap_or_else(|e| json!({"ok":false,"error":e.to_string()}))
        );
    }
    Ok(())
}
