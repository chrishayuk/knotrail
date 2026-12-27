//! The four cases that the acceptance test of goal 4 must include, on the first
//! tokens of the text. Everything is in memory and compared after each step.
use super::{
    compare::{bits, ensure, same},
    courses::{self, MAIN},
    keeper::{nothing_ran, Learned},
    plan::Plan,
    reference::{self, Course},
    rules::Rules,
    Outcome,
};
use knotrail::{
    compute::{Budget, Evolution, Options, Refusal},
    ordered2::{commit, Edit, Graph, Store},
    Id, Pin,
};
use std::sync::{
    atomic::{AtomicU64, Ordering::Relaxed},
    Arc,
};

struct Case {
    rules: Rules,
    store: Store<'static>,
    base: Pin,
    evolution: Evolution<Rules>,
    course: Course,
}
impl Case {
    fn new(rules: &Rules, course: Course) -> Outcome<Self> {
        let mut store = Store::new();
        let first = rules.plan.first(&rules.model, &course.base)?;
        let base = first.pin();
        first.admit(&mut store)?;
        let graph = Graph::open(&store, base)?;
        let evolution = Evolution::new(rules.clone(), &graph, Options::DEFAULT)?;
        let rules = rules.clone();
        Ok(Self {
            rules,
            store,
            base,
            evolution,
            course,
        })
    }
    fn session(&self) -> &Learned {
        self.evolution.session()
    }
    fn observe(&mut self, token: usize) -> Result<(), Refusal<String>> {
        let observed = [(Plan::TOKEN, vec![token as f32])];
        self.evolution
            .observe(&mut self.store, observed)
            .map(|_| ())
    }
    /// Read the text up to a tick.
    fn read_to(&mut self, ticks: usize) -> Outcome<()> {
        for tick in self.session().ticks() as usize..ticks {
            self.observe(self.course.tokens[tick])?;
        }
        self.agrees()
    }
    /// Everything there is equals a reference that had all of this from the start.
    fn agrees(&self) -> Outcome<()> {
        let mut course = self.course.clone();
        course.tokens.truncate(self.session().ticks() as usize);
        let run = reference::run(&self.rules.model, &self.rules.plan, &course)?;
        same(self.session(), &self.store, &run, 0).map(|_| ())
    }
    /// Edit the first graph, and learn again from there.
    fn edit(&mut self, edits: &[Edit], bonus: Vec<f32>) -> Outcome<()> {
        let edited = commit(&self.store, &[self.base], edits)?;
        self.base = edited.pin();
        if Graph::open(&self.store, self.base).is_err() {
            edited.admit(&mut self.store)?;
        }
        self.evolution.rebase(&mut self.store, self.base)?;
        self.course.base.bonus = Some(bonus);
        self.agrees()
    }
    fn weigh(&mut self, bonus: &[f32]) -> Outcome<()> {
        let plan = self.rules.plan;
        self.edit(
            &[Edit::SetRow(plan.bonus(), plan.worth(bonus)?)],
            bonus.to_vec(),
        )
    }
    /// The scores at all ticks up to one.
    fn scores(&self, ticks: usize) -> Vec<Option<Vec<u32>>> {
        let scores = self.rules.plan.scores();
        let at = |tick| {
            self.session()
                .value(tick as u64, scores)
                .map(|row| bits(row))
        };
        (0..ticks).map(at).collect()
    }
    fn cause(&self, tick: usize, node: Id) -> Option<Pin> {
        self.session().cause(tick as u64, node)
    }
}
pub fn run(rules: &Rules) -> Outcome<()> {
    let plan = rules.plan;
    let main = courses::course(&rules.model, &plan, MAIN)?;
    let is_repeated = |tick: &usize| main.tokens[..*tick].contains(&main.tokens[*tick]);
    let first = (0..main.tokens.len())
        .find(is_repeated)
        .ok_or("no token comes twice")?;
    let unseen = (0..)
        .find(|token| !main.tokens.contains(token))
        .ok_or("no other token")?;

    // An edit that shows only later. Until a token comes twice there is nothing
    // to recall, so its weight changes no score.
    let mut plain = Case::new(rules, main.clone())?;
    let mut edited = Case::new(rules, main.clone())?;
    plain.read_to(first)?;
    edited.read_to(first)?;
    edited.edit(&plan.start_recalling(&[4.0])?, vec![4.0])?;
    ensure(
        plain.scores(first) == edited.scores(first),
        "the edit already shows",
    )?;
    plain.read_to(first + 1)?;
    edited.read_to(first + 1)?;
    ensure(
        plain.scores(first + 1) != edited.scores(first + 1),
        "the edit never shows",
    )?;
    println!("case 1: an edit left all scores of {first} ticks as they were and changed the next");

    // The last observation makes the use eligible. With another token it is not,
    // and then its weight does not matter.
    let mut other = main.clone();
    other.tokens[first] = unseen;
    let mut blocked = Case::new(rules, other)?;
    blocked.read_to(first + 1)?;
    blocked.edit(&plan.start_recalling(&[4.0])?, vec![4.0])?;
    for (case, is_open) in [(&mut blocked, false), (&mut edited, true)] {
        let before = case.scores(first + 1);
        case.weigh(&[6.0])?;
        let differs = before[first] != case.scores(first + 1)[first];
        ensure(
            differs == is_open,
            "the observation does not decide on the use",
        )?;
    }
    println!("case 3: a token seen before opened the use of what is recalled, a new one did not");

    // Two equal uses of one target, then one of them changed.
    edited.weigh(&[2.0, 2.0])?;
    let equal = edited.scores(first + 1);
    let mut causes = vec![];
    for weights in [[2.0, 3.0], [3.0, 2.0]] {
        edited.weigh(&weights)?;
        ensure(
            equal != edited.scores(first + 1),
            "one of two equal uses did not count",
        )?;
        causes.push(edited.cause(first, plan.bonus()).ok_or("no cause")?);
    }
    ensure(
        causes[0] != causes[1],
        "two uses of one target were taken for one",
    )?;
    edited.weigh(&[2.0, 2.0])?;
    ensure(
        equal == edited.scores(first + 1),
        "changing it back gave other scores",
    )?;
    println!("case 2: each of two equal uses was changed alone, and changed back");

    refuse(&mut edited, first + 1)
}
/// Stop a tick at many points and give it a token that no model knows. Then
/// the right one.
fn refuse(case: &mut Case, tick: usize) -> Outcome<()> {
    let token = case.course.tokens[tick];
    let asked = Arc::new(AtomicU64::new(0));
    let stop_after = |most: u64| {
        let asked = asked.clone();
        asked.store(0, Relaxed);
        let stop = move || asked.fetch_add(1, Relaxed) >= most;
        Budget {
            stop: Some(Arc::new(stop)),
            ..Budget::UNLIMITED
        }
    };
    // How often a whole tick asks, found by taking one back.
    case.evolution
        .change_options(|options| options.budget = stop_after(u64::MAX));
    let store = &mut case.store;
    let whole = case.evolution.probe(|probe| {
        probe
            .observe(store, [(Plan::TOKEN, vec![token as f32])])
            .map(|_| asked.load(Relaxed))
    })?;
    case.agrees()?;
    let (tip, points) = (case.session().revision(), 12);
    for point in 0..points {
        let budget = stop_after(whole * point / points);
        case.evolution
            .change_options(|options| options.budget = budget);
        let is_stopped = matches!(case.observe(token), Err(Refusal::Stopped));
        ensure(is_stopped, "the tick was not stopped")?;
        case.agrees()?;
    }
    case.evolution
        .change_options(|options| options.budget = Budget::UNLIMITED);
    let unknown = case.rules.model.shape().vocabulary;
    let is_refused = matches!(
        case.observe(unknown),
        Err(Refusal::Operation {
            node: Plan::EMBED,
            ..
        })
    );
    ensure(is_refused, "an unknown token was not refused")?;
    ensure(
        case.session().revision() == tip,
        "a refused tick left a graph",
    )?;
    case.agrees()?;
    case.read_to(tick + 1)?;
    nothing_ran(&case.evolution.settle(&case.store)?)?;
    println!("case 4: {points} stopped ticks and one refused one left nothing, then the same tick went well");
    Ok(())
}
