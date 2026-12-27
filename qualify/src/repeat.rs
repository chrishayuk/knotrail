//! The same steps with one contender alone and nothing compared, for figures
//! that the others do not disturb.
use crate::{
    engine::{apply, measured, Cost},
    plain, Change, Expect, Meter, Outcome, Step, Subject, Way,
};
use knotrail::{
    compute::{Operations, Session},
    ordered2::{commit, Graph, Store},
    snapshot::Pin,
};
use std::fmt::Debug;

/// Who repeats the steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    /// A session that stops where values stay the same.
    Early,
    /// A session that follows everything.
    Full,
    /// A plain run of everything after each step.
    Plain,
}
/// What it took.
#[derive(Clone, Debug, Default)]
pub struct Repeated {
    /// Computing everything at first, with creating the session.
    pub first: Cost,
    /// Bytes held between steps, without the graph. All memory is zero without
    /// the [`Meter`].
    pub held: usize,
    /// The most bytes in use at any time, on top of the graph.
    pub peak: usize,
    /// One for each step that was not left out.
    pub steps: Vec<Cost>,
}
impl Repeated {
    fn note(&mut self, cost: Cost, held: usize) {
        self.peak = self.peak.max(held + cost.peak);
        self.steps.push(cost);
    }
}
/// Repeat steps that a [`crate::Qualification`] went through. Those to be
/// refused are left out. Commits are prepared beforehand and are in no figure.
pub fn repeat<O, C>(
    subject: &Subject<'_, O, C>,
    steps: &[Step<O::Value>],
    who: Who,
) -> Outcome<Repeated>
where
    O: Operations,
    O::Value: Clone,
    O::Error: Debug,
{
    let steps = steps.iter().filter(|step| step.expect != Expect::Refused);
    let steps: Vec<&Step<O::Value>> = steps.collect();
    let mut store = Store::new();
    let first = commit(&store, &[], &subject.graph)?.admit(&mut store)?;
    let mut tip = first;
    let mut commits = vec![];
    for step in &steps {
        let next = match &step.change {
            Change::Edit(edits) => commit(&store, &[tip], edits)?.admit(&mut store)?,
            _ => tip,
        };
        commits.push(next);
        if step.way != Way::Try {
            tip = next;
        }
    }
    let steps = steps.into_iter().zip(commits);
    match who {
        Who::Plain => plainly(subject, &store, first, steps),
        _ => in_session(subject, &store, first, steps, who == Who::Early),
    }
}
fn in_session<'a, O, C>(
    subject: &Subject<'_, O, C>,
    store: &Store<'_>,
    first: Pin,
    steps: impl Iterator<Item = (&'a Step<O::Value>, Pin)>,
    stops: bool,
) -> Outcome<Repeated>
where
    O: Operations,
    O::Value: Clone + 'a,
    O::Error: Debug,
{
    let graph = Graph::open(store, first)?;
    let before = Meter::live();
    let begin = || -> Outcome<Session<O>> {
        let mut session = Session::new((subject.operations)(), &graph, subject.options.clone())
            .map_err(|e| format!("{e:?}"))?;
        let trace = session.observe(&graph, subject.observed.iter().cloned());
        trace.map_err(|e| format!("{e:?}"))?;
        if stops {
            let skips = session.skip_provenance(&graph);
            skips.map_err(|e| format!("{e:?}"))?;
        }
        Ok(session)
    };
    let (session, first) = measured(begin);
    let mut session = session?;
    let mut out = Repeated {
        first,
        held: Meter::live().saturating_sub(before),
        peak: first.peak,
        steps: vec![],
    };
    for (step, tip) in steps {
        let graph = Graph::open(store, tip)?;
        let held = Meter::live().saturating_sub(before);
        let change = step.change.clone();
        let tried = match step.way {
            Way::Try => session.probe(|probe| apply(probe, &graph, change)),
            _ => apply(&mut session, &graph, change),
        };
        let (_, cost) = tried.map_err(|e| format!("{}: {e:?}", step.name))?;
        out.note(cost, held);
    }
    Ok(out)
}
fn plainly<'a, O, C>(
    subject: &Subject<'_, O, C>,
    store: &Store<'_>,
    first: Pin,
    steps: impl Iterator<Item = (&'a Step<O::Value>, Pin)>,
) -> Outcome<Repeated>
where
    O: Operations,
    O::Value: Clone + 'a,
    O::Error: Debug,
{
    let ops = (subject.operations)();
    let observed = subject.observed.iter().cloned().collect();
    let mut replaced = Default::default();
    let run = |tip, replaced: &_| -> Outcome<Cost> {
        let graph = Graph::open(store, tip)?;
        let (values, cost) = measured(|| plain::run(&ops, &graph, &observed, replaced, |_| None));
        let count = values.map_err(|e| e.to_string())?.len() as u64;
        Ok(Cost {
            examined: count,
            ran: count,
            ..cost
        })
    };
    let first = run(first, &replaced)?;
    let mut out = Repeated {
        first,
        peak: first.peak,
        ..Repeated::default()
    };
    for (step, tip) in steps {
        let mut next = replaced.clone();
        match &step.change {
            Change::Edit(_) => {}
            Change::Replace(id, value) => _ = next.insert(*id, value.clone()),
            Change::Restore(id) => _ = next.remove(id),
        }
        let cost = run(tip, &next)?;
        out.note(cost, 0);
        if step.way != Way::Try {
            replaced = next;
        }
    }
    Ok(out)
}
