use super::*;
fn restore(head: &Graph<'_>, old: &Graph<'_>) -> Result<Vec<Edit>> {
    let mut edits = vec![];
    for n in head.nodes()? {
        if old.occurrence(n.id)?.is_none() {
            edits.push(Edit::SetRow(n.id, vec![]));
            edits.push(Edit::RemoveNode(n.id));
        }
    }
    for n in old.nodes()? {
        let r = n.record;
        edits.push(Edit::PutNode(
            n.id,
            Body::new(r.label, r.origin, &r.properties().collect::<Vec<_>>())?,
        ));
        edits.push(Edit::SetRow(
            n.id,
            old.row(n.id)?
                .uses()
                .iter()
                .map(|e| e.declaration())
                .collect(),
        ));
    }
    Ok(edits)
}
fn process(path: &Path, request: Request) -> Result<Json> {
    let config = request.configuration()?;
    let mut repo = if matches!(request, Request::Fit { .. }) {
        if path.exists() {
            return Err("repository exists".into());
        }
        None
    } else {
        Some(Repository::open(path, Durability::Device)?)
    };
    let load = || -> Result<Store<'static>> {
        Ok(match &repo {
            Some(r) => r.load(Verify::Now)?,
            None => Store::new(),
        })
    };
    let mut store = load()?;
    let current = |p: &str| -> Result<Pin> {
        let g = reopen(&store, p)?;
        if repo.as_ref().ok_or("missing repository")?.head(BRANCH)? != Some(g.commit()) {
            return Err("stale parent".into());
        }
        Mode::read(&g)?;
        Ok(g.commit())
    };
    let mut restore_state = None;
    let (parent, edits) = match request {
        Request::Read { pin } => return scopes::inspect(&reopen(&store, &pin)?),
        Request::Predict { pin, queries } => {
            return scopes::predict(&reopen(&store, &pin)?, queries, None)
        }
        Request::Withhold {
            pin,
            query,
            r#use: id,
        } => return scopes::predict(&reopen(&store, &pin)?, vec![query], Some(id)),
        Request::Restore { pin, from } => {
            let p = current(&pin)?;
            let old = reopen(&store, &from)?;
            Mode::read(&old)?;
            restore_state = Some(old.state());
            (Some(p), restore(&Graph::open(&store, p)?, &old)?)
        }
        other => {
            let (parent, lessons) = match other {
                Request::Fit { observations, .. } => (None, observations),
                Request::Append { pin, observations } => (Some(current(&pin)?), observations),
                _ => unreachable!(),
            };
            if lessons.is_empty() {
                return Err("empty training set".into());
            }
            let mut singles = vec![];
            let mut compounds = vec![];
            for (context, expr, target) in lessons {
                let (values, cues) = grammar::parse(&expr)?;
                if cues.len() == 1 {
                    singles.push((values[0], cues[0].clone(), values[1], target));
                } else {
                    compounds.push((context, expr, target));
                }
            }
            let prior = parent.map(|p| Graph::open(&store, p)).transpose()?;
            let mut edits = train::extend(prior.as_ref(), &singles, false)?;
            if let Some(body) = config {
                edits.push(Edit::PutNode(CONFIG, body));
            }
            let mut staging = load()?;
            let p = commit(&staging, parent.as_slice(), &edits)?.admit(&mut staging)?;
            train::freeze(&Graph::open(&staging, p)?, &mut edits)?;
            let mut bound = load()?;
            let p = commit(&bound, parent.as_slice(), &edits)?.admit(&mut bound)?;
            edits.extend(scopes::fit(&Graph::open(&bound, p)?, compounds)?);
            (parent, edits)
        }
    };
    let complete = commit(&store, parent.as_slice(), &edits)?;
    let pin = complete.clone().admit(&mut store)?;
    let graph = reopen(&store, &hex(pin))?;
    if restore_state.is_some_and(|s| graph.state() != s) {
        return Err("restore mismatch".into());
    }
    let report = scopes::inspect(&graph)?;
    let mut file = match repo.take() {
        Some(file) => file,
        None => Repository::create(path, Durability::Device)?,
    };
    file.publish(BRANCH, &complete, &[])?;
    Ok(report)
}
pub fn run() -> Result<()> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("expected repository path")?;
    for line in io::stdin().lock().lines() {
        let response = serde_json::from_str(&line?)
            .map_err(Into::into)
            .and_then(|r| process(Path::new(&path), r));
        println!(
            "{}",
            response.unwrap_or_else(|e| json!({"ok":false,"error":e.to_string()}))
        );
    }
    Ok(())
}
