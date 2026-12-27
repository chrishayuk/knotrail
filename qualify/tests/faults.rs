//! Mistakes that an engine can make without one wrong value in a consumer
//! like the learner on TinyStories, and that these tests notice without any
//! weights.
//!
//! That learner gets a new token at every tick and learns from every one, so
//! nearly every operation runs anew each time and what the engine holds in
//! doubt hardly ever decides a value. The [pupil](pupil) here is as small and
//! has what that one lacks. Every check compares the engine with something
//! that is not the engine:
//!
//! | What | Compared with |
//! |---|---|
//! | Every value and every learned graph | [Plain arithmetic in one loop](plain) |
//! | Runs that the engine reports | Runs that the operations counted themselves |
//! | Where operations ran | Where the plain loop says that something read is new |
//! | Operations looked at | What the graphs say a tick can reach, and must |
//! | Causes | Keys made of the graph and the plain loop's values |
//! | What a restart looks at | What the learner reads, from the graphs |
//! | Causes and provenance after a restart | Those before it, and a run from nothing |
#[path = "faults/bench.rs"]
mod bench;
#[path = "faults/plain.rs"]
mod plain;
#[path = "faults/pupil.rs"]
mod pupil;

use bench::{agree, needed, note, reach, said, Bench, Check, File, NAME};
use knotrail::compute::{Evaluation, Evolution, Evolved, Options};
use knotrail_qualify::{expect::Expected, Dice};
use pupil::{Pupil, NOTE, SCORE, TOKEN, WATCH};

const SEEDS: u64 = 8;
const TICKS: usize = 40;
/// Tokens are below this.
const TOKENS: usize = 6;
/// A token that no text has.
const UNHEARD: u64 = 9;
/// Keeps results that were replaced.
const REMEMBERING: Options = Options {
    remembered: 1 << 20,
    ..Options::DEFAULT
};
const ON_DEMAND: Options = Options {
    evaluation: Evaluation::OnDemand,
    ..Options::DEFAULT
};

fn text(seed: u64, ticks: usize) -> Vec<u64> {
    let mut dice = Dice(seed);
    (0..ticks).map(|_| dice.below(TOKENS) as u64).collect()
}
/// What one tick took, by everybody who can say.
struct Step {
    /// Runs that the operations counted.
    own: u64,
    /// Runs that the engine says it made, and those its trace lists.
    physical: u64,
    traced: u64,
    /// Operations that the engine says it looked at.
    examined: u64,
    /// Places whose key no place had before.
    new: u64,
    /// The fewest and the most that it may look at.
    reach: [u64; 2],
    commits: usize,
}
struct Course {
    bench: Bench,
    evolution: Evolution<Pupil>,
    expected: Expected,
    tokens: Vec<u64>,
    steps: Vec<Step>,
}
impl Course {
    fn begin(
        bench: Bench,
        evolution: Evolution<Pupil>,
        expected: Expected,
        tokens: &[u64],
    ) -> Self {
        Self {
            bench,
            evolution,
            expected,
            tokens: tokens.to_vec(),
            steps: vec![],
        }
    }
    /// Read one more token.
    fn step(&mut self, token: u64) -> Check<()> {
        let tick = self.tokens.len() as u64;
        self.tokens.push(token);
        let before = self.bench.tally.so_far();
        let observed = self
            .evolution
            .observe(&mut self.bench.store, [(TOKEN, token)]);
        let evolved = observed.map_err(said)?;
        let own = self.bench.since(before);
        let (session, store) = (self.evolution.session(), &self.bench.store);
        let spent = session.spent();
        let new = note(
            &mut self.expected,
            session,
            store,
            &self.tokens,
            tick..tick + 1,
        )?;
        let plain = plain::run(&self.tokens).0;
        let last = tick.saturating_sub(1) as usize;
        let learned = [plain[last].learned, plain[tick as usize].learned];
        self.steps.push(Step {
            own,
            physical: spent.physical.operations,
            traced: evolved.trace.ran() as u64,
            examined: spent.logical.operations,
            new,
            reach: reach(&self.expected, session, store, learned, tick)?,
            commits: evolved.commits.len(),
        });
        Ok(())
    }
    fn agrees(&self) -> Check<usize> {
        let (session, all) = (self.evolution.session(), self.tokens.len() as u64);
        agree(session, &self.bench.store, &self.tokens, 0..all)
    }
    /// Causes and provenance at every place are those of another evolution.
    fn came_about_as(&self, other: &Evolution<Pupil>) -> Check<usize> {
        let (mine, theirs) = (self.evolution.session(), other.session());
        let mut compared = 0;
        for (tick, found) in plain::run(&self.tokens).0.iter().enumerate() {
            let tick = tick as u64;
            if mine.revision_at(tick) != theirs.revision_at(tick) {
                return Err(format!("tick {tick} ran on another graph"));
            }
            for id in found.values.keys() {
                let causes = [mine.cause(tick, *id), theirs.cause(tick, *id)];
                let provenances = [mine.provenance(tick, *id), theirs.provenance(tick, *id)];
                if causes[0].is_none() || causes[0] != causes[1] {
                    return Err(format!("{id} at tick {tick} has another cause"));
                }
                if provenances[0].is_none() || provenances[0] != provenances[1] {
                    return Err(format!("{id} at tick {tick} has another provenance"));
                }
                compared += 2;
            }
        }
        Ok(compared)
    }
    fn causes(&self) -> Check<()> {
        let session = self.evolution.session();
        let wrong = [self.expected.coarser(session), self.expected.finer(session)].concat();
        match wrong.first() {
            None => Ok(()),
            Some(first) => Err(format!("{first}, and {} more", wrong.len() - 1)),
        }
    }
}
/// Learn a text from the first graph, without looking at any result.
fn learn(seed: u64, ticks: usize) -> Check<Course> {
    learn_with(seed, ticks, Options::DEFAULT)
}
fn learn_with(seed: u64, ticks: usize, options: Options) -> Check<Course> {
    let bench = Bench::new()?;
    let evolution = bench.begin(options)?;
    let mut course = Course::begin(bench, evolution, Expected::default(), &[]);
    for token in text(seed, ticks) {
        course.step(token)?;
    }
    Ok(course)
}
/// Save a course and open it as another process would, which has only the
/// first graph. Returns it with what opening took.
fn reopen(course: &Course, file: &File, options: Options) -> Check<(Course, Evolved, Step)> {
    let saved = file.open()?.save_evolution(NAME, &course.evolution);
    saved.map_err(said)?;
    let mut bench = Bench::new()?;
    bench.tally = course.bench.tally.clone();
    let before = bench.tally.so_far();
    let archive = file.open()?;
    let resumed = archive.resume_evolution(NAME, bench.pupil(), &mut bench.store, options);
    let (evolution, evolved) = resumed.map_err(said)?.ok_or("nothing was saved")?;
    let spent = evolution.session().spent();
    let step = Step {
        own: bench.since(before),
        physical: spent.physical.operations,
        traced: evolved.trace.ran() as u64,
        examined: spent.logical.operations,
        new: 0,
        reach: [needed(evolution.session(), &bench.store)?; 2],
        commits: evolved.commits.len(),
    };
    let reopened = Course::begin(bench, evolution, course.expected.clone(), &course.tokens);
    Ok((reopened, evolved, step))
}
/// Read everything back. Returns the runs counted by the operations, those
/// the engine reports and the operations it looked at.
fn settle(course: &mut Course) -> Check<[u64; 3]> {
    let before = course.bench.tally.so_far();
    let trace = course.evolution.settle(&course.bench.store).map_err(said)?;
    let examined = course.evolution.session().spent().logical.operations;
    Ok([course.bench.since(before), trace.ran() as u64, examined])
}
fn every_seed(check: impl Fn(u64) -> Check<()>) {
    let wrong: Vec<String> = (1..=SEEDS)
        .filter_map(|seed| Some(format!("seed {seed}: {}", check(seed).err()?)))
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
fn ensure(holds: bool, otherwise: impl FnOnce() -> String) -> Check<()> {
    match holds {
        true => Ok(()),
        false => Err(otherwise()),
    }
}

/// Without these the other tests would say little.
#[test]
fn the_texts_teach_everything_that_the_tests_need() {
    let mut lessons = [0; pupil::LESSONS as usize];
    let (mut silent, mut again) = (0, 0);
    for seed in 1..=SEEDS {
        let course = learn(seed, TICKS).unwrap();
        let ticks = plain::run(&course.tokens).0;
        for (tick, step) in ticks.iter().zip(&course.steps) {
            lessons[tick.lesson() as usize] += 1;
            silent += usize::from(step.commits == 0);
            // Nothing that it reads is new, and yet it is another tick.
            again += usize::from(step.own < step.examined);
        }
        let earlier = |at: usize| {
            ticks[..at]
                .iter()
                .any(|tick| tick.learned == ticks[at].learned)
        };
        let back = (1..ticks.len()).filter(|at| ticks[*at].learned != ticks[at - 1].learned);
        assert!(back.clone().any(earlier), "seed {seed} never goes back");
        assert!(ticks.iter().any(|tick| tick.learned.note.is_some()));
    }
    assert!(lessons.iter().all(|count| *count > 0), "{lessons:?}");
    assert!(silent > 0 && again > 0, "{silent} {again}");
}
#[test]
fn every_value_and_graph_is_that_of_a_plain_loop() {
    every_seed(|seed| {
        let bench = Bench::new()?;
        let evolution = bench.begin(Options::DEFAULT)?;
        let mut course = Course::begin(bench, evolution, Expected::default(), &[]);
        for token in text(seed, TICKS) {
            course.step(token)?;
            course.agrees()?;
        }
        Ok(())
    });
}
#[test]
fn the_engine_reports_the_runs_that_the_operations_counted() {
    every_seed(|seed| {
        for (tick, step) in learn(seed, TICKS)?.steps.iter().enumerate() {
            let Step {
                own,
                physical,
                traced,
                ..
            } = step;
            ensure(own == physical && own == traced, || {
                format!("tick {tick}: {own} ran, the engine says {physical} and lists {traced}")
            })?;
        }
        Ok(())
    });
}
#[test]
fn operations_run_where_something_they_read_is_new_and_nowhere_else() {
    every_seed(|seed| {
        for (tick, step) in learn(seed, TICKS)?.steps.iter().enumerate() {
            let Step { own, new, .. } = step;
            ensure(own == new, || {
                format!("tick {tick}: {own} ran, and {new} places read something new")
            })?;
        }
        Ok(())
    });
}
#[test]
fn a_tick_looks_at_what_it_must_and_at_nothing_out_of_reach() {
    every_seed(|seed| {
        for (tick, step) in learn(seed, TICKS)?.steps.iter().enumerate() {
            let (examined, [fewest, most]) = (step.examined, step.reach);
            ensure((fewest..=most).contains(&examined), || {
                format!("tick {tick}: {examined} looked at, not {fewest} to {most}")
            })?;
        }
        Ok(())
    });
}
#[test]
fn equal_causes_mean_that_the_same_was_read_and_the_other_way_round() {
    every_seed(|seed| learn(seed, TICKS)?.causes());
}
#[test]
fn a_restart_runs_nothing_and_looks_at_what_the_learner_reads() {
    every_seed(|seed| {
        let course = learn(seed, TICKS)?;
        for options in [Options::DEFAULT, ON_DEMAND] {
            let (reopened, evolved, step) = reopen(&course, &File::new(), options)?;
            let Step {
                own,
                physical,
                traced,
                examined,
                reach,
                ..
            } = step;
            ensure(own == 0 && physical == 0 && traced == 0, || {
                format!("opening ran {own}, the engine says {physical} and lists {traced}")
            })?;
            ensure(
                examined == reach[0] && evolved.trace.reused() as u64 == examined,
                || {
                    format!(
                        "opening looked at {examined}, the learner reads {}",
                        reach[0]
                    )
                },
            )?;
            let (before, after) = (course.evolution.session(), reopened.evolution.session());
            let same =
                (0..=TICKS as u64).all(|tick| before.revision_at(tick) == after.revision_at(tick));
            ensure(same && before.revision() == after.revision(), || {
                "the graphs were derived differently".into()
            })?;
        }
        Ok(())
    });
}
#[test]
fn everything_is_read_back_after_a_restart_as_it_was_saved() {
    every_seed(|seed| {
        let course = learn(seed, TICKS)?;
        for options in [Options::DEFAULT, ON_DEMAND] {
            let (mut reopened, _, step) = reopen(&course, &File::new(), options)?;
            let [own, traced, examined] = settle(&mut reopened)?;
            ensure(own == 0 && traced == 0, || {
                format!("reading back ran {own}, and the engine lists {traced}")
            })?;
            let rest = course.expected.places() as u64 - step.reach[0];
            ensure(examined == rest, || {
                format!("reading back looked at {examined}, and {rest} places were left")
            })?;
            reopened.agrees()?;
            reopened.causes()?;
            reopened.came_about_as(&course.evolution)?;
        }
        Ok(())
    });
}
#[test]
fn one_place_asked_for_after_a_restart_is_right_and_runs_nothing() {
    every_seed(|seed| {
        let course = learn(seed, TICKS)?;
        let plain = plain::run(&course.tokens).0;
        for tick in [TICKS / 3, TICKS / 2, TICKS - 1] {
            for id in [WATCH, NOTE, SCORE] {
                let Some(expected) = plain[tick].values.get(&id) else {
                    continue;
                };
                let (mut reopened, ..) = reopen(&course, &File::new(), ON_DEMAND)?;
                let (tick, before) = (tick as u64, reopened.bench.tally.so_far());
                let asked = reopened.evolution.demand(&reopened.bench.store, tick, [id]);
                let own = reopened.bench.since(before);
                ensure(asked.map_err(said)?.ran() == 0 && own == 0, || {
                    format!("asking for {id} at {tick} ran {own}")
                })?;
                let found = reopened.evolution.session().value(tick, id);
                ensure(found == Some(expected), || {
                    format!("{id} at tick {tick} is {found:?}, the plain loop has {expected}")
                })?;
            }
        }
        Ok(())
    });
}
#[test]
fn a_correction_right_after_a_restart_gives_the_corrected_text() {
    every_seed(|seed| {
        let course = learn(seed, TICKS)?;
        let (mut reopened, ..) = reopen(&course, &File::new(), ON_DEMAND)?;
        let at = TICKS / 4;
        let at_once = correct(&mut reopened, at, UNHEARD)?;
        let [later, ..] = settle(&mut reopened)?;
        reopened.agrees()?;
        // The token itself is new and did not run: it was supplied.
        let new = note_again(&mut reopened, at)?;
        ensure(at_once + later + 1 == new, || {
            format!("{at_once} ran, {later} more while reading back, and {new} places are new")
        })?;
        reopened.causes()?;
        let session = reopened.evolution.session();
        // The same text from the start, by an evolution that never heard the other.
        let bench = Bench::new()?;
        let mut cold = bench.begin(Options::DEFAULT)?;
        let mut store = bench.store;
        for token in &reopened.tokens {
            cold.observe(&mut store, [(TOKEN, *token)]).map_err(said)?;
        }
        let same = (0..=TICKS as u64)
            .all(|tick| cold.session().revision_at(tick) == session.revision_at(tick));
        ensure(same, || {
            "the corrected graphs are not those of the text".into()
        })?;
        let values = plain::run(&reopened.tokens).0;
        for (tick, found) in values.iter().enumerate() {
            for id in found.values.keys().filter(|id| (tick, **id) != (at, TOKEN)) {
                let causes = [cold.session(), session].map(|s| s.cause(tick as u64, *id));
                ensure(causes[0] == causes[1], || {
                    format!("{id} at tick {tick} has another cause than from the start")
                })?;
            }
        }
        Ok(())
    });
}
/// Replace a token of the text. Returns the runs counted by the operations.
fn correct(course: &mut Course, at: usize, token: u64) -> Check<u64> {
    course.tokens[at] = token;
    let before = course.bench.tally.so_far();
    let store = &mut course.bench.store;
    let corrected = course
        .evolution
        .intervene(store, at as u64, TOKEN, Some(token));
    corrected.map_err(said)?;
    Ok(course.bench.since(before))
}
/// Give the places from a tick on the keys of the corrected text. Returns how
/// many are new.
fn note_again(course: &mut Course, from: usize) -> Check<u64> {
    course.expected.cut(from as u64);
    let (session, store) = (course.evolution.session(), &course.bench.store);
    let all = from as u64..course.tokens.len() as u64;
    note(&mut course.expected, session, store, &course.tokens, all)
}
#[test]
fn a_correction_of_what_is_held_gives_the_corrected_text() {
    every_seed(|seed| {
        // A result that the correction replaces can be what a later place
        // needs. It is found there only if it is kept that long.
        let mut course = learn_with(seed, TICKS, REMEMBERING)?;
        let at = TICKS / 4;
        let own = correct(&mut course, at, UNHEARD)?;
        course.agrees()?;
        // The token itself is new and did not run: it was supplied.
        let new = note_again(&mut course, at)?;
        ensure(own + 1 == new, || {
            format!("{own} ran, and {new} places are new")
        })?;
        course.causes()
    });
}
/// Until somebody asks, a place that a correction reaches shows nothing. It
/// must never show what it was before.
#[test]
fn what_a_correction_reaches_shows_nothing_until_it_is_asked_for() {
    every_seed(|seed| {
        let mut course = learn(seed, TICKS)?;
        course
            .evolution
            .change_options(|options| options.evaluation = Evaluation::OnDemand);
        correct(&mut course, TICKS / 4, UNHEARD)?;
        let (mut shown, mut hidden) = (0, 0);
        for (tick, found) in plain::run(&course.tokens).0.iter().enumerate() {
            for (id, value) in &found.values {
                match course.evolution.session().value(tick as u64, *id) {
                    None => hidden += 1,
                    Some(other) if other == value => shown += 1,
                    Some(other) => {
                        return Err(format!(
                            "{id} at tick {tick} shows {other}, the corrected text has {value}"
                        ))
                    }
                }
            }
        }
        ensure(shown > 0 && hidden > 0, || {
            format!("{shown} places show something and {hidden} nothing")
        })?;
        settle(&mut course)?;
        course.agrees()?;
        note_again(&mut course, TICKS / 4)?;
        course.causes()
    });
}
#[test]
fn learning_goes_on_after_a_restart_as_if_there_had_been_none() {
    every_seed(|seed| {
        let (first, more) = (TICKS / 2, text(seed, TICKS));
        let course = learn(seed, first)?;
        let (mut reopened, ..) = reopen(&course, &File::new(), Options::DEFAULT)?;
        for token in &more[first..] {
            reopened.step(*token)?;
        }
        for (tick, step) in reopened.steps.iter().enumerate() {
            let Step {
                own,
                physical,
                new,
                examined,
                reach,
                ..
            } = step;
            ensure(own == new && own == physical, || {
                format!(
                    "tick {}: {own} ran, {new} are new, the engine says {physical}",
                    first + tick
                )
            })?;
            // The first tick also finds again what its delayed uses read.
            let most = if tick == 0 { u64::MAX } else { reach[1] };
            ensure((reach[0]..=most).contains(examined), || {
                format!("tick {}: {examined} looked at, not {reach:?}", first + tick)
            })?;
        }
        settle(&mut reopened)?;
        reopened.agrees()?;
        reopened.causes()?;
        reopened.came_about_as(&learn(seed, TICKS)?.evolution)?;
        Ok(())
    });
}
