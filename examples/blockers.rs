//! A release goes out while nothing blocks it. Then somebody reports a blocker
//! that has no connection to the release, and the conclusion no longer holds.
//!
//! cargo run --example blockers --features compute
#[allow(dead_code)]
mod support;

use knotrail::{
    compute::{Call, Operations, Options, Session, Status, Topic, Wait},
    ordered2::{commit, Body, EdgeDecl, Edit, Graph, Occurrence, Outgoing, Store, Value},
    snapshot::{pin, Id, Pin},
};
use std::convert::Infallible;
use support::{finish, Outcome};

const APP: Id = 1;
const APP_NEWS: Id = 2;
const SITE: Id = 3;
const CRASH: Id = 10;
const TYPO: Id = 11;
const NAMES: [(Id, &str); 3] = [(APP, "app"), (APP_NEWS, "app news"), (SITE, "site")];

const RELEASE: &str = "Release";
const NEWS: &str = "News";
const ISSUE: &str = "Issue";
/// The release that an issue is about.
const ABOUT: &str = "about";
const OPEN: &str = "open";
const READS: &str = "READS";
const LIMITS: Options = Options {
    operations: 1000,
    workers: 1,
    remembered: 1 << 16,
    ..Options::DEFAULT
};

fn blocks(release: Id) -> Topic {
    Topic::new("blocks release", &release.to_le_bytes())
}
struct Plan;
impl Operations for Plan {
    type Value = String;
    type Error = Infallible;
    fn version(&self) -> Pin {
        pin(b"release plan 1")
    }
    fn identity(&self, value: &String) -> Pin {
        pin(value.as_bytes())
    }
    /// An open issue is found under the release that it is about.
    fn topics(&self, node: &Occurrence<'_>, _: &[Outgoing<'_>]) -> Vec<Topic> {
        match (node.record.get(ABOUT), node.record.get(OPEN)) {
            (Some(Value::Uint(release)), Some(Value::Bool(true))) => vec![blocks(release)],
            _ => vec![],
        }
    }
    /// A release depends on what is found there, and on finding nothing.
    fn watches(&self, node: &Occurrence<'_>) -> Vec<Topic> {
        let is_release = node.record.label == RELEASE;
        is_release.then(|| blocks(node.id)).into_iter().collect()
    }
    fn waits(&self, call: &Call<'_, String>) -> Result<Vec<Wait>, Self::Error> {
        let topic = blocks(call.node.id);
        let is_blocked = call.found(&topic).is_some_and(|issues| !issues.is_empty());
        Ok(is_blocked
            .then_some(Wait::Topic(topic))
            .into_iter()
            .collect())
    }
    fn run(&self, call: Call<'_, String>) -> Result<String, Infallible> {
        Ok(match call.node.record.label {
            RELEASE => "goes out, nothing blocks it".into(),
            NEWS => "announced".into(),
            _ => "recorded".into(),
        })
    }
}
fn issue(id: Id, release: Id, is_open: bool) -> Outcome<Edit> {
    let properties = [(ABOUT, Value::Uint(release)), (OPEN, Value::Bool(is_open))];
    Ok(Edit::PutNode(id, Body::new(ISSUE, 1, &properties)?))
}
fn show(session: &Session<Plan>) {
    for (id, name) in NAMES {
        let now = match session.status(0, id) {
            Some(Status::Value(value)) => value.as_str(),
            Some(Status::Pending([Wait::Topic(_)])) => "waits, something blocks it",
            _ => "waits",
        };
        println!("  {name:9} {now}");
    }
}
/// The app, news that repeats what becomes of it, and an unrelated site.
fn plan() -> Outcome<Vec<Edit>> {
    let read = EdgeDecl {
        id: 1,
        target: APP,
        port: 0,
        weight: 1.0,
        body: Body::new(READS, 1, &[])?,
    };
    Ok(vec![
        Edit::PutNode(APP, Body::new(RELEASE, 1, &[])?),
        Edit::PutNode(APP_NEWS, Body::new(NEWS, 1, &[])?),
        Edit::PutNode(SITE, Body::new(RELEASE, 1, &[])?),
        Edit::SetRow(APP_NEWS, vec![read]),
    ])
}
fn run() -> Outcome<()> {
    let mut store = Store::new();
    let mut tip = commit(&store, &[], &plan()?)?.admit(&mut store)?;
    let mut session = Session::new(Plan, &Graph::open(&store, tip)?, LIMITS)?;
    session.observe(&Graph::open(&store, tip)?, [])?;
    println!("no issues");
    show(&session);
    assert!(session.value(0, APP_NEWS).is_some());

    // The issue names the release. The release has no use that names the issue.
    let steps = [
        (
            "a crash in the app is reported",
            issue(CRASH, APP, true)?,
            false,
        ),
        (
            "a typo on the site is recorded as closed",
            issue(TYPO, SITE, false)?,
            false,
        ),
        ("the crash is fixed", issue(CRASH, APP, false)?, true),
    ];
    for (news, edit, goes_out) in steps {
        tip = commit(&store, &[tip], &[edit])?.admit(&mut store)?;
        let trace = session.revise(&Graph::open(&store, tip)?)?;
        println!("{news}, {} ran", trace.ran());
        show(&session);
        assert_eq!(session.value(0, APP_NEWS).is_some(), goes_out);
        // Nobody asked the site again, because nothing appeared under its topic.
        assert!(trace.events().all(|(_, id, _)| id != SITE));
    }
    Ok(())
}
fn main() {
    finish(run());
}
