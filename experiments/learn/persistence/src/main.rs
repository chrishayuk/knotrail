use knotrail::{ordered2::*, Pin};
use learn_persistence::*;
use serde::Deserialize;
use serde_json::{json, Value as J};
use std::{
    io::{self, BufRead},
    path::Path,
};
const BRANCH: &str = "persistence";
fn hex(p: Pin) -> String {
    p.iter().map(|x| format!("{x:02x}")).collect()
}
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Fit {
        training: Vec<Group>,
        check: Vec<Group>,
    },
    Read {
        pin: String,
    },
    Quote {
        pin: String,
        history: Vec<i64>,
        price: i64,
    },
    Answer {
        pin: String,
        history: Vec<i64>,
        price: i64,
        second: Option<i64>,
    },
}
fn write(path: &Path, t: &[Group], v: &[Group]) -> R<String> {
    if path.try_exists()? {
        return Err("fresh path required".into());
    }
    let mut s = Store::new();
    let first = commit(&s, &[], &evidence(t, v)?)?;
    let p = first.clone().admit(&mut s)?;
    let g = Graph::open(&s, p)?;
    let chosen = fit(&groups(&g, 2)?, &groups(&g, 3)?)?;
    let trained = commit(&s, &[p], &model_edits(&chosen)?)?;
    let mut repo = Repository::create(path, Durability::Device)?;
    repo.publish(BRANCH, &first, &[])?;
    repo.publish(BRANCH, &trained, &[])?;
    Ok(hex(trained.pin()))
}
fn load(path: &Path, pin: &str) -> R<(Model, J)> {
    let repo = Repository::open(path, Durability::Device)?;
    let head = repo.head(BRANCH)?.ok_or("missing head")?;
    if hex(head) != pin {
        return Err("wrong pin".into());
    }
    let s = repo.load(Verify::Now)?;
    let g = Graph::open(&s, head)?;
    let [parent] = g.parents()?[..] else {
        return Err("invalid lineage".into());
    };
    let source = Graph::open(&s, parent)?;
    let t = groups(&source, 2)?;
    let v = groups(&source, 3)?;
    let choice = fit(&t, &v)?;
    if commit(&s, &[], &evidence(&t, &v)?)?.pin() != parent
        || commit(&s, &[parent], &model_edits(&choice)?)?.pin() != head
    {
        return Err("reconstruction failed".into());
    }
    let rows = |g: &[Group]| g.iter().map(|x| x.rows.len()).sum::<usize>();
    let spend: i64 = t
        .iter()
        .chain(&v)
        .flat_map(|g| &g.rows)
        .map(|x| x.price)
        .sum();
    let model = open(&g)?;
    let report = json!({"pin":pin,"parent":hex(parent),"selected":model.op,"scores":choice.scores,"train":rows(&t),"check":rows(&v),"investigations":(rows(&t)+rows(&v))*choice.scores.len(),"full_feedback_price":spend});
    Ok((model, report))
}
fn run(path: &Path, cache: &mut Option<(String, Model, J)>, req: Request) -> R<J> {
    let p = match &req {
        Request::Fit { training, check } => write(path, training, check)?,
        Request::Read { pin } | Request::Quote { pin, .. } | Request::Answer { pin, .. } => {
            pin.clone()
        }
    };
    if cache.is_none() {
        let (m, j) = load(path, &p)?;
        *cache = Some((p.clone(), m, j))
    }
    let (pin, m, report) = cache.as_ref().unwrap();
    if pin != &p {
        return Err("wrong pin".into());
    }
    match req {
        Request::Fit { .. } | Request::Read { .. } => Ok(report.clone()),
        Request::Quote { history, price, .. } => {
            Ok(json!({"pin":pin,"quote":m.quote(&history,price)?}))
        }
        Request::Answer {
            history,
            price,
            second,
            ..
        } => {
            let q = m.quote(&history, price)?;
            let (status, action) = match (q.buy, second) {
                (true, None) => ("failed", 0),
                (true, Some(0)) => ("tie", 0),
                (true, _) => ("observed", q.answer(second)?),
                (false, _) => ("declined", q.answer(second)?),
            };
            Ok(
                json!({"pin":pin,"quote":q,"status":status,"charged":if q.buy{price}else{0},"action":action}),
            )
        }
    }
}
fn main() -> R<()> {
    let path = std::env::args().nth(1).ok_or("path required")?;
    let mut cache = None;
    for line in io::stdin().lock().lines() {
        let line = line?;
        let r = serde_json::from_str(&line)
            .map_err(Into::into)
            .and_then(|r| run(Path::new(&path), &mut cache, r));
        println!("{}", r.unwrap_or_else(|e| json!({"error":e.to_string()})));
    }
    Ok(())
}
