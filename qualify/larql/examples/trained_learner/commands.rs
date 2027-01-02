//! What single processes do. Each opens what others left, and compares all of it
//! with the reference before it ends.
use super::{
    compare::{bits, ensure, same},
    courses::{self, course, HEARD, MAIN, MISHEARD_AT, OTHER, RIGHT, SILENCED_AT, WRONG},
    keeper::{self, line, millis, nothing_ran_since, print_branch, revision, Keeper, Learned},
    plan::{Part, Plan, Weights},
    reference::{self, Course, Run},
    rules::{self, lesson, Rules},
    witness,
};
use crate::{model::backend, program::straight, whole};
use knotrail::{
    compute::{Evolution, Options},
    ordered2::Graph,
    Id, Pin,
};
use knotrail_qualify::{expect::Expected, Outcome};
use std::{path::Path, time::Instant};

/// An earlier tick to look at alone.
const EARLIER: u64 = 10;

fn expected(rules: &Rules, name: &str, ticks: u64) -> Outcome<Run> {
    let mut course = course(&rules.model, &rules.plan, name)?;
    course.tokens.truncate(ticks as usize);
    Ok(reference::run(&rules.model, &rules.plan, &course)?)
}
pub fn create(rules: Rules, directory: &Path) -> Outcome<()> {
    let first = rules
        .plan
        .first(&rules.model, &Weights::trained(&rules.plan))?;
    println!("first_bytes {}", first.segment().bytes().len());
    keeper::create(directory, MAIN, &first)
}
pub fn learn(rules: Rules, directory: &Path, name: &str, ticks: u64, per_save: u64) -> Outcome<()> {
    let tokens = course(&rules.model, &rules.plan, name)?.tokens;
    let mut keeper = Keeper::open(directory, name, rules.clone())?;
    keeper.recall()?;
    let before = keeper.ticks();
    let end = before + ticks;
    let run = expected(&rules, name, end)?;
    ensure(run.ticks.len() as u64 == end, "the text is not that long")?;
    // What earlier processes saved is there to be found.
    let mut expected = Expected::default();
    witness::note(
        &mut expected,
        keeper.session(),
        &keeper.store,
        &run,
        0..before,
    )?;
    for tick in before..end {
        let (start, since) = (Instant::now(), rules::ran());
        keeper.step(tokens[tick as usize])?;
        let (took, own) = (millis(start), rules::ran() - since);
        let spent = keeper.session().spent();
        let (examined, ran) = (spent.logical.operations, spent.physical.operations);
        same(keeper.session(), &keeper.store, &run, tick)?;
        let (session, store) = (keeper.session(), &keeper.store);
        let new = witness::note(&mut expected, session, store, &run, tick..tick + 1)?;
        witness::ran(tick, own, ran, new)?;
        ensure(
            examined >= ran && examined <= run.ticks[tick as usize].values.len() as u64,
            "a tick looked at more operations than there are",
        )?;
        println!("step {took:.3} {examined} {ran}");
        if (tick + 1 - before).is_multiple_of(per_save) || tick + 1 == end {
            let save = keeper.save()?;
            let (millis, results) = (save.millis, save.results);
            println!(
                "save {millis:.3} {results} {} {}",
                save.bytes, save.graph_bytes
            );
        }
    }
    let compared = same(keeper.session(), &keeper.store, &run, 0)?;
    witness::causes(&expected, keeper.session())?;
    println!("agrees {name} {end} {compared}");
    Ok(())
}
/// Read everything back in a process that computed none of it.
pub fn history(rules: Rules, directory: &Path, name: &str) -> Outcome<()> {
    let mut keeper = Keeper::open(directory, name, rules.clone())?;
    let run = expected(&rules, name, keeper.ticks())?;
    let row = rules.plan.part(rules.plan.layers - 1, Part::FeedSum);
    let since = rules::ran();
    nothing_ran_since(
        &keeper.evolution.demand(&keeper.store, EARLIER, [row])?,
        since,
    )?;
    let found = keeper.session().value(EARLIER, row).ok_or("no row")?;
    let earlier = &run.ticks[EARLIER as usize].values[&row];
    ensure(
        bits(found) == bits(earlier),
        "an earlier tick has another row",
    )?;
    keeper.recall()?;
    let compared = same(keeper.session(), &keeper.store, &run, 0)?;
    let session = keeper.session();
    let mut learned = line(session, session.ticks());
    // The first tick teaches nothing.
    learned.dedup();
    ensure(
        learned == keeper.published()?,
        "the branch is not what was learned",
    )?;
    println!(
        "history {name} {} {compared} {}",
        session.ticks(),
        learned.len()
    );
    Ok(())
}
/// LARQL runs the checkpoint by itself. The rows of the model, which learning
/// must not touch, are its rows, and so are the scores of the first tick.
pub fn plain(rules: Rules, checkpoint: &Path, directory: &Path, name: &str) -> Outcome<()> {
    let (model, plan) = (&rules.model, rules.plan);
    let mut keeper = Keeper::open(directory, name, rules.clone())?;
    keeper.recall()?;
    let session = keeper.session();
    let tokens = &course(model, &plan, name)?.tokens[..session.ticks() as usize];
    let start = Instant::now();
    let run = expected(&rules, name, session.ticks())?;
    let with_history = millis(start) / tokens.len() as f64;
    let larql = whole::open(checkpoint)?;
    let own = backend("production").ok_or("no backend")?;
    let is = |tick: usize, id: Id, row: &[f32]| {
        session.value(tick as u64, id).map(|found| bits(found)) == Some(bits(row))
    };
    let (first, _) = larql(&own, &tokens[..1], 1)?;
    ensure(
        is(0, plan.scores(), &first.scores),
        "the first scores are not LARQL's",
    )?;
    let (all, took) = larql(&own, tokens, 3)?;
    let places =
        (0..tokens.len()).flat_map(|tick| (0..plan.layers).map(move |layer| (tick, layer)));
    let rows = all.attention_sums.iter().zip(&all.feed_sums);
    let mut compared = 0;
    for ((tick, layer), (mixed, fed)) in places.zip(rows) {
        for (part, row) in [(Part::AttentionSum, mixed), (Part::FeedSum, fed)] {
            ensure(
                is(tick, plan.part(layer, part), row),
                "a row is not LARQL's",
            )?;
            compared += 1;
        }
    }
    ensure(
        compared == 2 * tokens.len() * plan.layers,
        "rows are missing",
    )?;
    let mut prefixes = 0;
    for ticks in (1..=tokens.len()).step_by(9) {
        let (alone, _) = larql(&own, &tokens[..ticks], 1)?;
        let frozen = &run.ticks[ticks - 1].frozen;
        ensure(
            bits(&alone.scores) == bits(frozen),
            "scores without learning are not LARQL's",
        )?;
        prefixes += 1;
    }
    let loops = (0..3).map(|_| {
        let start = Instant::now();
        straight(model, tokens).map(|_| millis(start))
    });
    let loops = loops.collect::<Result<Vec<f64>, _>>()?;
    let loops = loops.into_iter().fold(f64::MAX, f64::min);
    let larql = took.as_secs_f64() * 1e3;
    println!("plain {compared} {prefixes} {larql:.1} {loops:.1} {with_history:.2}");
    Ok(())
}
/// Learn a text from the first graph on. A saved session has one name, so a
/// course that is kept beside it is another evolution.
fn learned(rules: &Rules, keeper: &mut Keeper, tokens: &[usize]) -> Outcome<Evolution<Rules>> {
    let first = Graph::open(&keeper.store, revision(keeper.session(), 0))?;
    let mut evolution = Evolution::new(rules.clone(), &first, Options::DEFAULT)?;
    for token in tokens {
        evolution.observe(&mut keeper.store, [(Plan::TOKEN, vec![*token as f32])])?;
    }
    Ok(evolution)
}
/// The same text with one token heard wrong, learned from the first graph on.
pub fn mishear(rules: Rules, directory: &Path) -> Outcome<()> {
    let mut keeper = Keeper::open(directory, MAIN, rules.clone())?;
    let tokens = course(&rules.model, &rules.plan, WRONG)?.tokens;
    let mut evolution = learned(&rules, &mut keeper, &tokens[..HEARD])?;
    let run = expected(&rules, WRONG, HEARD as u64)?;
    let compared = same(evolution.session(), &keeper.store, &run, 0)?;
    let heard = HEARD as u64;
    print_branch(
        WRONG,
        &line(evolution.session(), heard),
        &line(keeper.session(), heard),
    );
    keeper.save_other(WRONG, &mut evolution)?;
    println!("agrees {WRONG} {HEARD} {compared}");

    // The same correction as in the next process, but here nothing can find the
    // results of the right course, so all that it changes has to run.
    let token = course(&rules.model, &rules.plan, RIGHT)?.tokens[MISHEARD_AT] as f32;
    let start = Instant::now();
    let (store, tick) = (&mut keeper.store, MISHEARD_AT as u64);
    let evolved = evolution.intervene(store, tick, Plan::TOKEN, Some(vec![token]))?;
    let took = millis(start);
    let run = expected(&rules, RIGHT, HEARD as u64)?;
    let compared = same(evolution.session(), &keeper.store, &run, 0)?;
    let ran = evolved.trace.ran();
    println!(
        "corrected {compared} {ran} {} {took:.1}",
        evolved.commits.len()
    );
    Ok(())
}
/// Correct that token in another process. Afterwards nothing tells this course
/// from the one that heard it right, not even the names of its graphs.
pub fn correct(rules: Rules, directory: &Path) -> Outcome<()> {
    let main = Keeper::open(directory, MAIN, rules.clone())?;
    let graphs = |session: &Learned| -> Vec<Pin> { line(session, HEARD as u64) };
    let right = graphs(main.session());
    drop(main);
    let mut keeper = Keeper::open(directory, WRONG, rules.clone())?;
    keeper.recall()?;
    let wrong = expected(&rules, WRONG, HEARD as u64)?;
    same(keeper.session(), &keeper.store, &wrong, 0)?;
    let before = graphs(keeper.session());
    let same_until = before
        .iter()
        .zip(&right)
        .take_while(|(a, b)| a == b)
        .count();
    ensure(same_until < HEARD, "the wrong token taught nothing")?;

    let token = course(&rules.model, &rules.plan, RIGHT)?.tokens[MISHEARD_AT] as f32;
    let (store, tick) = (&mut keeper.store, MISHEARD_AT as u64);
    let start = Instant::now();
    let evolved = keeper
        .evolution
        .intervene(store, tick, Plan::TOKEN, Some(vec![token]))?;
    let took = millis(start);
    let run = expected(&rules, RIGHT, HEARD as u64)?;
    let compared = same(keeper.session(), &keeper.store, &run, 0)?;
    ensure(
        graphs(keeper.session()) == right,
        "the graphs are not those of the right course",
    )?;
    let tokens = course(&rules.model, &rules.plan, RIGHT)?.tokens;
    let mut kept = learned(&rules, &mut keeper, &tokens[..HEARD])?;
    print_branch(RIGHT, &graphs(kept.session()), &right);
    keeper.save_other(RIGHT, &mut kept)?;
    let (ran, derived) = (evolved.trace.ran(), evolved.commits.len());
    println!("corrected {compared} {ran} {derived} {took:.1}");
    Ok(())
}
/// Let one part of the model give nothing at an earlier tick, first as a trial
/// and then for good, look at what follows, keep it and take it back.
pub fn silence(rules: Rules, directory: &Path) -> Outcome<()> {
    let plan = rules.plan;
    let mut keeper = Keeper::open(directory, MAIN, rules.clone())?;
    keeper.recall()?;
    let (ticks, tip) = (keeper.ticks(), keeper.session().revision());
    let [main, other] = [MAIN, OTHER].map(|name| expected(&rules, name, ticks));
    let (main, other) = (main?, other?);
    let (tick, node) = (SILENCED_AT as u64, plan.part(plan.layers / 2, Part::Feed));
    let nothing = vec![0.0; rules.model.shape().hidden];

    let store = &mut keeper.store;
    let effects = keeper.evolution.probe(|probe| -> Outcome<usize> {
        probe.intervene(store, tick, node, Some(nothing.clone()))?;
        same(probe.session(), store, &other, 0)?;
        Ok(probe.effects().len())
    })?;
    same(keeper.session(), &keeper.store, &main, 0)?;
    ensure(
        keeper.session().revision() == tip,
        "the trial left something behind",
    )?;

    let losses = |session: &Learned| -> Vec<f32> {
        let lesson = |tick| {
            session
                .value(tick, plan.learner())
                .map(|found| found[lesson::LOSS])
        };
        (1..ticks).filter_map(lesson).collect()
    };
    let before = losses(keeper.session());
    let graphs = line(keeper.session(), ticks);
    keeper
        .evolution
        .intervene(&mut keeper.store, tick, node, Some(nothing.clone()))?;
    let compared = same(keeper.session(), &keeper.store, &other, 0)?;
    let after = losses(keeper.session());
    let pairs = before.iter().zip(&after);
    let differ = pairs.clone().filter(|(a, b)| a != b).count();
    ensure(differ > 0, "the silenced part made no difference")?;
    let worse: f64 = pairs.map(|(a, b)| f64::from(*b) - f64::from(*a)).sum();
    let tokens = course(&rules.model, &plan, MAIN)?.tokens;
    let mut kept = learned(&rules, &mut keeper, &tokens[..ticks as usize])?;
    kept.intervene(&mut keeper.store, tick, node, Some(nothing))?;
    same(kept.session(), &keeper.store, &other, 0)?;
    print_branch(OTHER, &line(kept.session(), ticks), &graphs);
    keeper.save_other(OTHER, &mut kept)?;

    keeper
        .evolution
        .intervene(&mut keeper.store, tick, node, None)?;
    same(keeper.session(), &keeper.store, &main, 0)?;
    ensure(
        keeper.session().revision() == tip,
        "taking it back gave another graph",
    )?;
    println!("silenced {compared} {effects} {differ} {worse:.4}");
    Ok(())
}
fn show(text: &str, learned: &[f64], frozen: &[f64], started: Option<usize>) {
    let mean = |of: &[f64]| of.iter().sum::<f64>() / of.len() as f64;
    let (all, half) = (learned.len(), learned.len() / 2);
    for (what, range) in [
        ("all", 0..all),
        ("first half", 0..half),
        ("second half", half..all),
    ] {
        let (learned, frozen) = (&learned[range.clone()], &frozen[range]);
        let better = learned.iter().zip(frozen).filter(|(a, b)| a < b).count();
        println!(
            "loss {text}, {what}: {:.4} learning, {:.4} without, lower at {better} of {} tokens",
            mean(learned),
            mean(frozen),
            learned.len()
        );
    }
    match started {
        Some(tick) => println!("loss {text}: what is recalled is used from tick {tick} on"),
        None => println!("loss {text}: what is recalled was never used"),
    }
}
/// The loss at each token before anything was learned from it, against that of
/// the model as it was trained.
pub fn losses(rules: Rules, directory: &Path) -> Outcome<()> {
    let mut keeper = Keeper::open(directory, MAIN, rules.clone())?;
    keeper.recall()?;
    let frozen = |run: &Run, tokens: &[usize]| -> Vec<f64> {
        let pairs = run.ticks.iter().zip(&tokens[1..]);
        pairs
            .map(|(tick, token)| reference::loss(&tick.frozen, *token))
            .collect()
    };
    let started = |run: &Run| {
        run.ticks
            .iter()
            .position(|tick| tick.weights.bonus.is_some())
    };
    let session = keeper.session();
    let run = expected(&rules, MAIN, session.ticks())?;
    let tokens = course(&rules.model, &rules.plan, MAIN)?.tokens;
    let learned = (1..session.ticks()).map(|tick| {
        let lesson = session.value(tick, rules.plan.learner());
        lesson.map(|found| f64::from(found[lesson::LOSS]))
    });
    let learned = learned
        .collect::<Option<Vec<f64>>>()
        .ok_or("a lesson is missing")?;
    show("notes", &learned, &frozen(&run, &tokens), started(&run));
    let downhill = |text: &str, plan: &Plan, run: &Run, tokens: &[usize]| -> Outcome<()> {
        let (lower, steps, gained) = witness::downhill(&rules.model, plan, run, tokens)?;
        println!("loss {text}: lower after {lower} of {steps} steps for the token they learned from, by {gained:.4} in all");
        Ok(())
    };
    downhill("notes", &rules.plan, &run, &tokens)?;

    // Through the reference alone, which is as good after all these checks.
    let tokens = courses::fitting(&rules.model, &courses::STORY);
    let plan = Plan {
        back: tokens.len() - 1,
        ..rules.plan
    };
    let base = Weights::trained(&plan);
    let course = Course {
        tokens,
        base,
        silenced: None,
    };
    let run = reference::run(&rules.model, &plan, &course)?;
    let lessons = run.ticks[1..]
        .iter()
        .map(|tick| &tick.values[&plan.learner()]);
    let learned: Vec<f64> = lessons
        .map(|found| f64::from(found[lesson::LOSS]))
        .collect();
    show(
        "story",
        &learned,
        &frozen(&run, &course.tokens),
        started(&run),
    );
    downhill("story", &plan, &run, &course.tokens)
}
