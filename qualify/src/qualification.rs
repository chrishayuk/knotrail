//! Following one change after another with every contender.
use crate::{
    compare::{changed, compare, Compared, Contender, Finding, What},
    engine::{apply, measured, Cost, Tried},
    report::{Line, Report},
    truth::{State, Truth},
    Change, Expect, Outcome, Step, Subject, Way,
};
use knotrail::{
    compute::{Budget, Codec, Operations, Refusal, Session},
    ordered2::{commit, diff, Commit, Graph, Store},
    Error, Id, Pin,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Debug,
    sync::{
        atomic::{AtomicU64, Ordering::Relaxed},
        Arc,
    },
};

/// Results after each step whose skipped provenance is worked out.
const FOUND: usize = 4;
/// Steps between two calls of the engine's own check.
const CHECK_EVERY: usize = 25;

/// A consumer's graph with the sessions that follow it.
///
/// Whatever turns out to be wrong is noted in the [`Report`], and the steps go
/// on. An error means that the suite cannot judge.
pub struct Qualification<'s, O: Operations, C> {
    pub(crate) subject: Subject<'s, O, C>,
    pub(crate) store: Store<'static>,
    pub(crate) kept: Vec<Commit>,
    pub(crate) state: State<O::Value>,
    pub(crate) truth: Truth<O>,
    pub(crate) early: Session<O>,
    full: Session<O>,
    report: Report,
    /// Set once a session refused what it should have done. It then no longer
    /// follows the others, so later steps would say nothing.
    is_lost: bool,
    steps: Vec<Step<O::Value>>,
}
impl<'s, O, C> Qualification<'s, O, C>
where
    O: Operations,
    O::Value: Clone,
    O::Error: Debug,
    C: Codec<Value = O::Value>,
{
    /// Declare the graph, compute it with every contender and compare.
    pub fn new(subject: Subject<'s, O, C>) -> Outcome<Self> {
        let mut store = Store::new();
        let first = commit(&store, &[], &subject.graph)?;
        first.clone().admit(&mut store)?;
        let state = State {
            tip: first.pin(),
            replaced: BTreeMap::new(),
        };
        let begin = || -> Outcome<Session<O>> {
            let graph = Graph::open(&store, state.tip)?;
            let mut session = Session::new((subject.operations)(), &graph, subject.options.clone())
                .map_err(|e| format!("{e:?}"))?;
            let observed = subject.observed.iter().cloned();
            let first = session.observe(&graph, observed);
            first.map_err(|e| format!("the first tick was refused: {e:?}"))?;
            Ok(session)
        };
        let (early, full) = (begin()?, begin()?);
        Self::follow(subject, store, vec![first], state, early, full)
    }
    /// Go on from two sessions that hold every result.
    pub(crate) fn follow(
        subject: Subject<'s, O, C>,
        store: Store<'static>,
        kept: Vec<Commit>,
        state: State<O::Value>,
        early: Session<O>,
        full: Session<O>,
    ) -> Outcome<Self> {
        let truth = Truth::find(&subject, &store, &state)?;
        let report = Report::new(truth.bytes.len(), full.retained());
        let mut new = Self {
            subject,
            store,
            kept,
            state,
            truth,
            early,
            full,
            report,
            is_lost: false,
            steps: vec![],
        };
        new.skip_again()?;
        new.compare_all("the start");
        Ok(new)
    }
    /// The graph as it stands, to prepare the next change from.
    pub fn graph(&self) -> Outcome<Graph<'_>> {
        Ok(Graph::open(&self.store, self.state.tip)?)
    }
    /// The result of a plain run as it stands.
    pub fn value(&self, id: Id) -> Option<&O::Value> {
        self.truth.values.get(&id)
    }
    /// Every step so far, for [`crate::repeat`].
    pub fn steps(&self) -> &[Step<O::Value>] {
        &self.steps
    }
    /// What was found so far.
    pub fn report(&self) -> &Report {
        &self.report
    }
    /// Ask again to stop early. The engine goes on as if the last use that
    /// depends on history were still there, until it is asked.
    pub fn skip_again(&mut self) -> Outcome<()> {
        let graph = Graph::open(&self.store, self.state.tip)?;
        let skips = self.early.skip_provenance(&graph);
        if !skips.map_err(|e| format!("{e:?}"))? {
            self.note("the start", Contender::Early, None, What::NoLongerStops);
        }
        Ok(())
    }
    fn note(&mut self, name: &str, contender: Contender, node: Option<Id>, what: What) {
        self.report.findings.push(Finding {
            step: self.report.lines.len(),
            name: name.into(),
            contender,
            node,
            what,
        });
    }
    fn count(&mut self, name: &str, contender: Contender, compared: Compared) {
        self.report.values += compared.values;
        self.report.causes += compared.causes;
        self.report.provenances += compared.provenances;
        for (node, what) in compared.wrong {
            self.note(name, contender, Some(node), what);
        }
    }
    /// Compare the sessions with the truth as it stands.
    fn compare_all(&mut self, name: &str) {
        let encode = |v: &O::Value| self.subject.encode(v);
        let gone = || self.report.seen.iter().copied();
        let early = compare(&self.early, &self.truth, gone(), true, encode);
        let full = compare(&self.full, &self.truth, gone(), false, encode);
        let cold = compare(&self.truth.cold, &self.truth, gone(), false, encode);
        self.count(name, Contender::Early, early);
        self.count(name, Contender::Full, full);
        self.count(name, Contender::Cold, cold);
        self.report.seen.extend(self.truth.bytes.keys());
    }
    /// Work out some provenance that is not kept, others after each step.
    fn find_some(&mut self, name: &str) -> Outcome<()> {
        let ids: Vec<Id> = self.truth.bytes.keys().copied().collect();
        let from = self.report.lines.len() * FOUND;
        for at in from..from + FOUND.min(ids.len()) {
            let id = ids[at % ids.len()];
            let graph = Graph::open(&self.store, self.state.tip)?;
            let found = self.early.find_provenance(&graph, 0, id);
            let found = found.map_err(|e| format!("{e:?}"))?;
            self.report.found += 1;
            if found != self.truth.cold.provenance(0, id) {
                self.note(name, Contender::Early, Some(id), What::Provenance);
            }
        }
        Ok(())
    }
    fn check(&mut self, name: &str) -> Outcome<()> {
        let graph = Graph::open(&self.store, self.state.tip)?;
        let checked = self.early.check(&graph, 0..1);
        let checked = checked.map_err(|e| format!("{e:?}"))?;
        for mismatch in checked.mismatches {
            self.note(name, Contender::Early, Some(mismatch.node), What::Check);
        }
        if checked.not_compared > 0 {
            self.note(name, Contender::Early, None, What::Check);
        }
        Ok(())
    }
    /// The state that a change leads to, and its commit if it needs one.
    fn after(&mut self, change: &Change<O::Value>) -> Outcome<(State<O::Value>, Option<Commit>)> {
        let mut next = self.state.clone();
        let mut made = None;
        match change {
            Change::Edit(edits) => {
                let commit = commit(&self.store, &[next.tip], edits)?;
                match commit.clone().admit(&mut self.store) {
                    // Going back and forth in probes makes equal commits.
                    Ok(_) | Err(Error::Stale) => {}
                    Err(e) => return Err(e.into()),
                }
                next.tip = commit.pin();
                made = Some(commit);
            }
            Change::Replace(id, value) => {
                next.replaced.insert(*id, value.clone());
            }
            Change::Restore(id) => {
                next.replaced.remove(id);
            }
        }
        Ok((next, made))
    }
    /// Make a change with every contender and compare all results.
    pub fn step(&mut self, step: Step<O::Value>) -> Outcome<()> {
        if self.is_lost {
            return Ok(());
        }
        self.steps.push(step.clone());
        let (made, commit) = measured(|| self.after(&step.change));
        let (next, made) = made?;
        if step.expect == Expect::Refused {
            return self.refuse(&step, &next);
        }
        let truth = Truth::find(&self.subject, &self.store, &next)?;
        let changes = changed(&self.truth, &truth);
        self.compare_identities(&step.name, &truth);
        let behind = self.behind(&step.change, next.tip)?;
        let costs = match step.way {
            Way::Try => self.try_out(&step, next.tip, &truth, &changes)?,
            way => {
                if way == Way::Interrupted {
                    self.interrupt(&step, next.tip)?;
                }
                let graph = Graph::open(&self.store, next.tip)?;
                let early = apply(&mut self.early, &graph, step.change.clone());
                let full = apply(&mut self.full, &graph, step.change.clone());
                [early.map(|t| t.1), full.map(|t| t.1)]
            }
        };
        let [early, full] = match costs {
            [Ok(early), Ok(full)] => [early, full],
            [early, full] => {
                let why = format!("early: {:?}, full: {:?}", early.err(), full.err());
                self.note(&step.name, Contender::Early, None, What::Refusal(why));
                self.is_lost = true;
                return Ok(());
            }
        };
        let line = Line {
            group: step.group,
            early,
            full,
            cold: truth.cold_cost,
            plain: truth.plain_cost,
            commit: commit.time,
            changed: changes.len(),
            behind,
        };
        if step.way != Way::Try {
            (self.state, self.truth) = (next, truth);
            self.kept.extend(made);
        }
        self.compare_all(&step.name);
        self.find_some(&step.name)?;
        if self.early.traces_provenance() {
            self.note(&step.name, Contender::Early, None, What::NoLongerStops);
        }
        self.expect(&step, &line, &changes);
        if self.report.lines.len().is_multiple_of(CHECK_EVERY) {
            self.check(&step.name)?;
        }
        self.report.lines.push(line);
        Ok(())
    }
    /// Values with other bytes need another identity, or readers that depend on
    /// the value alone are kept when they must not be.
    fn compare_identities(&mut self, name: &str, after: &Truth<O>) {
        let ops = self.early.operations();
        let mut same = vec![];
        for (id, bytes) in &after.bytes {
            let before = self.truth.values.get(id);
            let differs = self.truth.bytes.get(id) != Some(bytes);
            if let Some(before) = before.filter(|_| differs) {
                if ops.identity(before) == ops.identity(&after.values[id]) {
                    same.push(*id);
                }
            }
        }
        for id in same {
            self.note(name, Contender::Early, Some(id), What::Identity);
        }
    }
    fn expect(&mut self, step: &Step<O::Value>, line: &Line, changes: &BTreeSet<Id>) {
        let ran = line.early.ran;
        let wrong = match &step.expect {
            Expect::Same { ran: most } => (!changes.is_empty() || ran > *most as u64)
                .then(|| format!("{} results changed and {ran} ran", changes.len())),
            Expect::Changes(ids) => {
                let mut kept = ids.iter().filter(|id| !changes.contains(id));
                kept.next().map(|id| format!("{id} did not change"))
            }
            Expect::Refused | Expect::Unknown => None,
        };
        if let Some(why) = wrong {
            self.note(&step.name, Contender::Early, None, What::Expectation(why));
        }
    }
    /// Both sessions must refuse what the operations refuse in a plain run, and
    /// stay as they were.
    fn refuse(&mut self, step: &Step<O::Value>, next: &State<O::Value>) -> Outcome<()> {
        let is_refused = Truth::is_refused(&self.subject, &self.store, next)?;
        let graph = Graph::open(&self.store, next.tip)?;
        let mut other = vec![];
        for (contender, session) in [
            (Contender::Early, &mut self.early),
            (Contender::Full, &mut self.full),
        ] {
            let tried = apply(session, &graph, step.change.clone());
            let by_operation = matches!(tried, Err(Refusal::Operation { .. }));
            if !is_refused || !by_operation {
                let why = format!("plain: {is_refused}, session: {by_operation}");
                other.push((contender, What::Refusal(why)));
            }
            self.is_lost |= tried.is_ok();
        }
        for (contender, what) in other {
            self.note(&step.name, contender, None, what);
        }
        self.report.refusals += 1;
        self.compare_all(&step.name);
        Ok(())
    }
    /// Stop the change after one question to the caller, then after two, four
    /// and so on, until it would go through.
    fn interrupt(&mut self, step: &Step<O::Value>, tip: Pin) -> Outcome<()> {
        let mut most = 0;
        loop {
            let asked = Arc::new(AtomicU64::new(0));
            let count = asked.clone();
            self.early.change_options(|o| {
                o.budget = Budget {
                    stop: Some(Arc::new(move || count.fetch_add(1, Relaxed) >= most)),
                    ..Budget::UNLIMITED
                }
            });
            // A probe takes back the call that is not stopped any more.
            let graph = Graph::open(&self.store, tip)?;
            let tried = self
                .early
                .probe(|probe| apply(probe, &graph, step.change.clone()));
            self.early.change_options(|o| o.budget = Budget::UNLIMITED);
            match tried {
                Err(Refusal::Stopped) => {}
                Ok(_) => return Ok(()),
                Err(e) => {
                    let what = What::Refusal(format!("{e:?}"));
                    self.note(&step.name, Contender::Early, None, what);
                    return Ok(());
                }
            }
            self.report.refusals += 1;
            let encode = |v: &O::Value| self.subject.encode(v);
            let gone = self.report.seen.iter().copied();
            let compared = compare(&self.early, &self.truth, gone, true, encode);
            self.count(&step.name, Contender::Early, compared);
            most = (most * 2).max(1);
        }
    }
    /// Make the change in a probe of each session and compare inside. That the
    /// sessions are as before is compared by the caller.
    fn try_out(
        &mut self,
        step: &Step<O::Value>,
        tip: Pin,
        truth: &Truth<O>,
        changes: &BTreeSet<Id>,
    ) -> Outcome<[Result<Cost, Refusal<O::Error>>; 2]> {
        let graph = Graph::open(&self.store, tip)?;
        let encode = |v: &O::Value| self.subject.encode(v);
        let try_in = |session: &mut Session<O>, may_skip| {
            session.probe(|probe| {
                let tried: Tried<O::Error> = apply(probe, &graph, step.change.clone());
                let gone = self.report.seen.iter().copied();
                let compared = compare(probe, truth, gone, may_skip, encode);
                let effects = probe.effects();
                let effects: BTreeSet<Id> = effects.iter().map(|effect| effect.node).collect();
                (tried.map(|(_, cost)| cost), compared, effects)
            })
        };
        let early = try_in(&mut self.early, true);
        let full = try_in(&mut self.full, false);
        self.report.probes += 1;
        let mut costs = vec![];
        for (contender, tried) in [(Contender::Early, early), (Contender::Full, full)] {
            let (cost, compared, effects) = tried;
            if cost.is_ok() {
                self.count(&step.name, contender, compared);
                if effects != *changes {
                    self.note(&step.name, contender, None, What::Effects);
                }
            }
            costs.push(cost);
        }
        Ok(costs.try_into().map_err(|_| "two sessions were tried")?)
    }
    /// How many operations a change can reach through the graph.
    fn behind(&self, change: &Change<O::Value>, tip: Pin) -> Outcome<usize> {
        let graph = Graph::open(&self.store, tip)?;
        let mut todo: Vec<Id> = vec![];
        match change {
            Change::Replace(id, _) | Change::Restore(id) => todo.push(*id),
            Change::Edit(_) => {
                let old = Graph::open(&self.store, self.state.tip)?;
                let diff = diff(&old, &graph)?;
                todo.extend(diff.nodes.iter().filter_map(|n| Some(n.after?.id)));
                let uses = diff.edges.iter().flat_map(|e| [e.before, e.after]);
                todo.extend(uses.flatten().map(|edge| edge.owner));
            }
        }
        let mut readers: BTreeMap<Id, Vec<Id>> = BTreeMap::new();
        let rows = graph.rows()?;
        for node in graph.nodes()? {
            for edge in rows.row(node.id)?.uses() {
                readers.entry(edge.target).or_default().push(node.id);
            }
        }
        let mut reached = BTreeSet::new();
        while let Some(id) = todo.pop() {
            if self_is_present(&graph, id)? && reached.insert(id) {
                todo.extend(readers.get(&id).into_iter().flatten());
            }
        }
        Ok(reached.len())
    }
    /// Work out all provenance, compare it, check once more and return the
    /// report.
    pub fn finish(mut self) -> Outcome<Report> {
        if self.is_lost {
            return Ok(self.report);
        }
        const NAME: &str = "the end";
        self.check(NAME)?;
        let graph = Graph::open(&self.store, self.state.tip)?;
        let (traced, cost) = measured(|| self.early.trace_provenance(&graph));
        let ran = traced.map_err(|e| format!("{e:?}"))?.ran();
        self.report.trace = cost;
        if ran > 0 {
            let what = What::Expectation(format!("finding provenance ran {ran}"));
            self.note(NAME, Contender::Early, None, what);
        }
        let encode = |v: &O::Value| self.subject.encode(v);
        let compared = compare(&self.early, &self.truth, [], false, encode);
        self.count(NAME, Contender::Early, compared);
        Ok(self.report)
    }
}
fn self_is_present(graph: &Graph<'_>, id: Id) -> Outcome<bool> {
    match graph.get(id) {
        Ok(_) => Ok(true),
        Err(Error::Missing) => Ok(false),
        Err(e) => Err(e.into()),
    }
}
