//! The steps of the demonstration: a session that follows what is published,
//! and after each step a comparison with runs from nothing.
use crate::{
    check::{cold, compare, counted, held, Count, Outcome, Tick},
    ops::Wider,
    program::{options, straight, Part, Plan},
};
use knotrail::{
    compute::Session,
    ordered2::{revert, Edit, Graph, Merged, Repository, Store, Verify},
    substitution::{
        substitute, trial, Behaviour, Contract, Panel, Point, Proposal, Refusal, Scope, Trial,
    },
    Id, Pin,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

pub const MAIN: &str = "main";
/// How many commits to search when something is taken back.
pub const HISTORY: usize = 100;
/// How many bytes of a digest to print.
const SHORT: usize = 6;

pub fn short(pin: Pin) -> String {
    pin[..SHORT].iter().map(|b| format!("{b:02x}")).collect()
}
/// Whether results outside the region should equal the original's.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Expect {
    Same,
    Differs,
}
pub struct Demo {
    pub repository: Repository,
    pub store: Store<'static>,
    /// Follows the head of the branch through every step.
    pub session: Session<Wider>,
    pub ops: Wider,
    pub plan: Plan,
    pub names: BTreeMap<Id, String>,
    /// The commit of the original graph.
    pub root: Pin,
    pub region: BTreeSet<Id>,
    /// The layer it is in.
    pub layer: usize,
    /// Everything observed so far.
    pub ticks: Vec<Tick>,
    pub is_right: bool,
}
impl Demo {
    fn name(&self, id: Id) -> &str {
        self.names.get(&id).map_or("?", String::as_str)
    }
    pub fn must(&mut self, is_so: bool, what: &str) {
        if !is_so {
            println!("  UNEXPECTED: not so: {what}");
            self.is_right = false;
        }
    }
    pub fn said(&self, (compared, differs): (usize, Option<(usize, Id)>)) -> String {
        match differs {
            None => format!("{compared} rows, all bit-exact"),
            Some((tick, id)) => format!(
                "first difference after {compared} equal rows: tick {tick}, occurrence {id} [{}]",
                self.name(id)
            ),
        }
    }
    /// Compare every result of the session with a new run of the same graph,
    /// and every one outside the region with a new run of the original graph.
    fn check(&mut self, step: &str, took: Count, expected: Expect) -> Outcome<()> {
        let graph = Graph::open(&self.store, self.session.revision())?;
        let original = Graph::open(&self.store, self.root)?;
        let live = held(&self.session, &graph)?;
        let (again, full) = cold(&self.ops, &graph, &self.ticks)?;
        let (first, _) = cold(&self.ops, &original, &self.ticks)?;
        let nothing = BTreeSet::new();
        let outside = match graph.state() == original.state() {
            true => &nothing,
            false => &self.region,
        };
        let same = compare(&live, &again, &nothing);
        let other = compare(&live, &first, outside);
        println!("{step}");
        println!("  this step: {took}");
        let (ticks, operations) = (self.ticks.len() as u64, graph.counts()?.0);
        let every = ticks * operations;
        println!("  this graph from nothing, {ticks} ticks of {operations} operations: {full}");
        println!("  every operation at every tick would be {every}");
        println!("  against that run: {}", self.said(same));
        println!(
            "  against the original graph from nothing: {}",
            self.said(other)
        );
        let is_expected = other.1.is_none() == (expected == Expect::Same);
        self.must(same.1.is_none(), "the session equals a run from nothing");
        self.must(is_expected, "the original's results, or not, as expected");
        Ok(())
    }
    /// The next tick: a row for each token. If the graph should still be the
    /// model, it is also compared with a loop that uses no graph.
    pub fn observe(&mut self, step: &str, tokens: &[usize], expected: Expect) -> Outcome<()> {
        let model = &self.ops.program.model;
        let rows = tokens.iter().enumerate();
        let rows = rows.map(|(at, token)| Ok((self.plan.token(at), model.token(*token)?)));
        let tick = rows.collect::<Result<Tick, String>>()?;
        let graph = Graph::open(&self.store, self.session.revision())?;
        let values = tick.iter().cloned();
        let took = counted(&mut self.session, |s| s.observe(&graph, values))?;
        self.ticks.push(tick);
        self.check(step, took, expected)?;
        if expected == Expect::Same {
            self.against_loop(tokens)?;
        }
        Ok(())
    }
    fn against_loop(&mut self, tokens: &[usize]) -> Outcome<()> {
        let tick = self.session.ticks() - 1;
        let alone = straight(&self.ops.program.model, tokens)?;
        let plan = self.plan;
        let places = (0..plan.positions).flat_map(|p| (0..plan.layers).map(move |l| (l, p)));
        let of = |part| places.clone().map(move |(l, p)| plan.part(l, p, part));
        let sums = of(Part::AttentionSum).zip(&alone.attention_sums);
        let fed = of(Part::FeedSum).zip(&alone.feed_sums);
        let rows = sums.chain(fed).chain([(plan.scores(), &alone.scores)]);
        let bits = |row: &[f32]| row.iter().map(|n| n.to_bits()).collect::<Vec<_>>();
        let (mut same, mut all) = (0, 0);
        for (id, row) in rows {
            let own = self.session.value(tick, id);
            same += usize::from(own.map(|own| bits(own)) == Some(bits(row)));
            all += 1;
        }
        println!(
            "  against a loop over the model without any graph: {same} of {all} rows bit-exact"
        );
        self.must(same == all, "the graph is the model");
        Ok(())
    }
    /// Move the session to a commit that was published, and compare it only with
    /// a run of the same graph from nothing.
    pub fn revise(&mut self, commit: Pin) -> Outcome<()> {
        self.store = self.repository.load(Verify::Now)?;
        let graph = Graph::open(&self.store, commit)?;
        let took = counted(&mut self.session, |s| s.revise(&graph))?;
        let live = held(&self.session, &graph)?;
        let (again, _) = cold(&self.ops, &graph, &self.ticks)?;
        let same = compare(&live, &again, &BTreeSet::new());
        println!("  the session follows: {took}");
        println!("  against a run from nothing: {}", self.said(same));
        self.must(same.1.is_none(), "the session equals a run from nothing");
        Ok(())
    }
    /// Move the session to a commit that was published.
    pub fn follow(&mut self, step: &str, commit: Pin, expected: Expect) -> Outcome<()> {
        self.store = self.repository.load(Verify::Now)?;
        let graph = Graph::open(&self.store, commit)?;
        let took = counted(&mut self.session, |s| s.revise(&graph))?;
        self.check(step, took, expected)
    }
    /// Runs both versions wholly and compares everything outside the region.
    pub fn panel(&self, ticks: &[Tick], needed: u64) -> Panel<Wider, impl Fn() -> Wider> {
        let ops = self.ops.clone();
        Panel {
            operations: move || ops.clone(),
            options: options(),
            observations: ticks.to_vec(),
            from: 0,
            scope: Scope::Graph,
            watched: BTreeSet::new(),
            needed,
        }
    }
    /// Try a replacement of what the session follows, in memory.
    pub fn tried<C: Contract>(
        &mut self,
        edits: &[Edit],
        contract: &C,
    ) -> Result<Trial<C::Evidence>, Refusal<C::Error>> {
        let proposal = Proposal {
            original: self.session.revision(),
            region: &self.region,
            edits,
        };
        trial(&mut self.store, proposal, contract)
    }
    pub fn point(&self, point: Point) -> Outcome<String> {
        Ok(match point {
            Point::Occurrence(id) => format!("occurrence {id} [{}]", self.name(id)),
            Point::Use(id) => {
                let owner = Graph::open(&self.store, self.root)?.edge(id)?.owner;
                format!("use {id} of [{}]", self.name(owner))
            }
        })
    }
    /// Print a verdict and the evidence behind it.
    pub fn judged(&self, what: &str, trial: &Trial<Behaviour>, took: Duration) -> Outcome<()> {
        let (before, after) = (&trial.original, &trial.candidate);
        let first = before.evidence.0.first();
        let points = first.map_or(0, BTreeMap::len);
        let is_use = |point: &&Point| matches!(point, Point::Use(_));
        let uses = first.map_or(0, |tick| tick.keys().filter(is_use).count());
        println!("{what}: {}", trial.verdict());
        println!(
            "  evidence: {} ticks, {points} points compared at each, {uses} of them uses of the \
             region, which are what counts; {} bytes kept",
            before.evidence.0.len(),
            trial.receipt.before.len() + trial.receipt.after.len()
        );
        println!(
            "  shape: {} occurrences for {}, {} of them unused; {} uses enter and {} leave",
            after.part.region.len(),
            before.part.region.len(),
            trial.unused.len(),
            after.part.boundary.inputs.len(),
            after.part.boundary.outputs.len()
        );
        if let Some((tick, point)) = before.evidence.first_difference(&after.evidence) {
            println!("  first difference: tick {tick}, {}", self.point(point)?);
        }
        println!("  both versions ran in {:.1} ms", took.as_secs_f64() * 1e3);
        Ok(())
    }
    /// The same with a panel, printed.
    pub fn try_out<F: Fn() -> Wider>(
        &mut self,
        what: &str,
        edits: &[Edit],
        panel: &Panel<Wider, F>,
    ) -> Outcome<Trial<Behaviour>> {
        let start = Instant::now();
        let done = self.tried(edits, panel)?;
        self.judged(what, &done, start.elapsed())?;
        Ok(done)
    }
    pub fn head(&self) -> Outcome<Pin> {
        Ok(self.repository.head(MAIN)?.ok_or("no head")?)
    }
    /// Try a replacement of the head, and publish it with its receipt if the
    /// panel accepts.
    pub fn publish<F: Fn() -> Wider>(
        &mut self,
        what: &str,
        edits: &[Edit],
        panel: &Panel<Wider, F>,
    ) -> Outcome<Trial<Behaviour>> {
        let before = self.head()?;
        let proposal = Proposal {
            original: before,
            region: &self.region,
            edits,
        };
        let start = Instant::now();
        let done = substitute(&mut self.repository, MAIN, proposal, panel)?;
        self.judged(what, &done, start.elapsed())?;
        let now = self.head()?;
        println!(
            "  head of {MAIN}: {} before, {} now",
            short(before),
            short(now)
        );
        Ok(done)
    }
    /// Publish the opposite of a commit and move the session there.
    pub fn take_back(&mut self, step: &str, undone: Pin, expected: Expect) -> Outcome<()> {
        let Merged::Clean(back) = revert(&self.store, self.head()?, undone, HISTORY)? else {
            return Err("a later change depends on the replacement".into());
        };
        let back = self.repository.publish(MAIN, &back, &[])?;
        self.follow(step, back, expected)?;
        let state = |commit| Graph::open(&self.store, commit).map(|graph| graph.state());
        let is_first = state(back)? == state(self.root)?;
        println!("  the state of the graph is that of the original: {is_first}");
        self.must(is_first, "taking back restores the original state");
        Ok(())
    }
}
