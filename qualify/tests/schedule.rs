//! The suite on a consumer that is not a model, and that it notices mistakes.
#[path = "schedule/mod.rs"]
mod site;

use knotrail::{
    compute::{Budget, Session, Work},
    ordered2::{commit, Edit, Graph, Store},
};
use knotrail_qualify::{
    exchanged, Change, Contender, Dice, Expect, Meter, Qualification, Report, Step, Way, What,
};
use site::{more_tasks, record, settle, subject, wander, End, Fault, Site, LAST, RECORDED};
use std::{env, fs, path::PathBuf, process::Command};

#[global_allocator]
static METER: Meter = Meter;

const SEEDS: u64 = 4;
const STEPS: usize = 80;
const LEFT: &str = "KNOTRAIL_QUALIFY_LEFT";

fn wandered(fault: Fault, seed: u64, steps: usize) -> Report {
    let make = || Site::new(fault);
    let mut site = Qualification::new(subject(&make, seed)).unwrap();
    wander(&mut site, &mut Dice(seed + 100), steps).unwrap();
    site.finish().unwrap()
}
#[test]
fn a_schedule_follows_random_changes_exactly() {
    let mut stopped = 0;
    for seed in 1..=SEEDS {
        let report = wandered(Fault::None, seed, STEPS);
        assert!(report.is_clean(), "{}\n{report}", report.findings[0]);
        let lines = &report.lines;
        assert!(report.probes > 10 && report.refusals > 50, "{report}");
        assert!(lines.iter().any(|l| l.changed > 5), "{report}");
        assert!(lines.iter().all(|l| l.early.examined <= l.full.examined));
        let early = |l: &&_| {
            let l: &knotrail_qualify::Line = l;
            l.early.examined < l.full.examined
        };
        stopped += lines.iter().filter(early).count();
        if seed == 1 {
            println!("{report}");
        }
    }
    assert!(stopped > 50, "{stopped}");
}
/// A record of how the end came about is told of every exchange, although the
/// end is the same. Without it nothing behind the exchange is looked at.
#[test]
fn whoever_depends_on_history_is_told() {
    let make = || Site::new(Fault::None);
    let mut site = Qualification::new(subject(&make, 2)).unwrap();
    let exchange = |site: &Qualification<'_, _, _>, ran| {
        let edit = exchanged(&site.graph().unwrap(), LAST, [0, 1]).unwrap();
        Step::new("exchange", "last", Change::Edit(vec![edit])).expecting(Expect::Same { ran })
    };
    let step = exchange(&site, 1);
    site.step(step).unwrap();
    let step = Step::new("record", "add", Change::Edit(record(true)));
    site.step(step.expecting(Expect::Changes(vec![RECORDED])))
        .unwrap();
    let before = site.value(RECORDED).cloned();
    // Nothing is expected to stay but the end.
    let step = exchange(&site, 2).expecting(Expect::Changes(vec![RECORDED]));
    site.step(step).unwrap();
    assert_ne!(site.value(RECORDED).cloned(), before);
    assert_eq!(site.report().lines[2].early.ran, 2);
    let step = Step::new("record", "remove", Change::Edit(record(false)));
    site.step(step).unwrap();
    site.skip_again().unwrap();
    let step = exchange(&site, 1);
    site.step(step).unwrap();
    assert_eq!(site.report().lines[4].early.examined, 1);
    let report = site.finish().unwrap();
    assert!(report.is_clean(), "{:?}", report.findings);
}
/// What a use depends on can follow from the declaration of its target. If that
/// alone changes, the record reads something else, though no value did.
#[test]
fn a_declaration_changes_what_its_readers_depend_on() {
    let make = || Site::new(Fault::None);
    let mut site = Qualification::new(subject(&make, 2)).unwrap();
    site.step(Step::new("record", "add", Change::Edit(record(true))))
        .unwrap();
    for way in [Way::Try, Way::Keep] {
        for is_over in [true, false] {
            let edit = settle(&site.graph().unwrap(), LAST, is_over).unwrap();
            let step = Step::new("settle", format!("{is_over}"), Change::Edit(vec![edit]));
            let step = match way {
                // The last task was not over, so this declares nothing new.
                Way::Try if !is_over => continue,
                _ => step.expecting(Expect::Changes(vec![RECORDED])),
            };
            site.step(step.by(way)).unwrap();
            let edit = exchanged(&site.graph().unwrap(), LAST, [0, 1]).unwrap();
            let step = Step::new("exchange", "last", Change::Edit(vec![edit]));
            site.step(step).unwrap();
        }
    }
    let report = site.finish().unwrap();
    assert!(report.is_clean(), "{}\n{report}", report.findings[0]);
}
/// New operations that nobody asks for their history cost no more than in a
/// session that never stops early.
#[test]
fn new_tasks_take_no_more_than_in_a_plain_session() {
    let make = || Site::new(Fault::None);
    let mut site = Qualification::new(subject(&make, 2)).unwrap();
    let step = Step::new("exchange", "last", {
        let edit = exchanged(&site.graph().unwrap(), LAST, [0, 1]).unwrap();
        Change::Edit(vec![edit])
    });
    site.step(step.expecting(Expect::Same { ran: 1 })).unwrap();
    for (first, reads) in [(60, [LAST - 1, 62]), (70, [62, 72]), (80, [72, LAST - 2])] {
        for way in [Way::Try, Way::Interrupted] {
            let change = Change::Edit(more_tasks(first, &reads));
            site.step(Step::new("new tasks", "three", change).by(way))
                .unwrap();
        }
    }
    let report = site.finish().unwrap();
    assert!(report.is_clean(), "{}\n{report}", report.findings[0]);
    assert_eq!(report.costlier().count(), 0, "{report}");
}
/// A new operation that does ask for history has all behind it examined once,
/// because nobody kept that history. No operation runs again for it.
#[test]
fn a_new_record_runs_no_more_than_in_a_plain_session() {
    let make = || Site::new(Fault::None);
    let mut site = Qualification::new(subject(&make, 2)).unwrap();
    for way in [Way::Try, Way::Keep] {
        let step = Step::new("record", "add", Change::Edit(record(true)));
        site.step(step.by(way)).unwrap();
    }
    let report = site.finish().unwrap();
    assert!(report.is_clean(), "{}\n{report}", report.findings[0]);
    let once = u64::try_from(report.operations).unwrap() + 1;
    for line in &report.lines {
        assert_eq!(line.early.ran, line.full.ran, "{report}");
        // The new one and at most every other one, once.
        assert!(line.early.examined <= once, "{report}");
    }
}
/// The same over several ticks, and under a bound on logical work. What is
/// enough for a plain session has to be enough for one that may stop early.
#[test]
fn a_new_record_needs_no_greater_budget() {
    let make = || Site::new(Fault::None);
    let subject = subject(&make, 2);
    let mut store = Store::new();
    let first = commit(&store, &[], &subject.graph).unwrap();
    let first = first.admit(&mut store).unwrap();
    let next = commit(&store, &[first], &record(true)).unwrap();
    let next = next.admit(&mut store).unwrap();
    let old = Graph::open(&store, first).unwrap();
    let new = Graph::open(&store, next).unwrap();
    let ready = |skips: bool| {
        let mut session = Session::new(make(), &old, subject.options.clone()).unwrap();
        for _ in 0..3 {
            session.observe(&old, subject.observed.clone()).unwrap();
        }
        assert!(!skips || session.skip_provenance(&old).unwrap());
        session
    };
    let mut plain = ready(false);
    plain.revise(&new).unwrap();
    let enough = plain.spent().logical.operations;
    let mut early = ready(true);
    early.revise(&new).unwrap();
    let mut bounded = ready(true);
    bounded.change_options(|o| {
        o.budget = Budget {
            logical: Work {
                operations: enough,
                ..Work::UNLIMITED
            },
            ..Budget::default()
        }
    });
    bounded.revise(&new).unwrap();
    assert_eq!(bounded.spent().logical.operations, enough);
    for tick in 0..3 {
        for session in [&early, &bounded] {
            assert_eq!(plain.value(tick, RECORDED), session.value(tick, RECORDED));
            assert_eq!(plain.cause(tick, RECORDED), session.cause(tick, RECORDED));
        }
    }
}
/// Each mistake is noticed, and by the control that is meant for it.
#[test]
fn mistakes_of_a_consumer_are_noticed() {
    for (fault, by) in [
        (Fault::HalfIdentity, What::Identity),
        (Fault::HalfIdentity, What::Value),
        (Fault::Stale, What::Value),
        (Fault::MissedUse, What::Value),
        (Fault::Impure, What::Value),
    ] {
        let report = wandered(fault, 3, 60);
        let found = report.findings.iter().find(|finding| finding.what == by);
        let found = found.unwrap_or_else(|| panic!("{fault:?} went unnoticed by {by:?}"));
        println!(
            "{fault:?}: {} findings, first {found}",
            report.findings.len()
        );
        assert_ne!(found.contender, Contender::Cold, "{fault:?}");
    }
}
/// Wrong expectations are reported too, or a hope would pass for a result.
#[test]
fn a_disappointed_expectation_is_reported() {
    let make = || Site::new(Fault::None);
    let mut site = Qualification::new(subject(&make, 2)).unwrap();
    let late = End { day: 999, last: 0 };
    let step = Step::new("late", "late", Change::Replace(LAST, late));
    site.step(step.by(Way::Try).expecting(Expect::Same { ran: 9 }))
        .unwrap();
    let same = Change::Edit(vec![
        exchanged(&site.graph().unwrap(), LAST, [0, 1]).unwrap()
    ]);
    site.step(Step::new("same", "same", same).expecting(Expect::Changes(vec![LAST])))
        .unwrap();
    let allowed: Vec<Edit> = record(true);
    let step = Step::new("allowed", "allowed", Change::Edit(allowed));
    site.step(step.expecting(Expect::Refused)).unwrap();
    let report = site.finish().unwrap();
    let kinds = report.findings.iter().map(|finding| match finding.what {
        What::Expectation(_) => 'e',
        What::Refusal(_) => 'r',
        _ => '?',
    });
    let kinds: String = kinds.collect();
    assert!(kinds.starts_with("eerr"), "{kinds}");
}
fn directory(name: &str) -> PathBuf {
    let path = env::temp_dir().join(format!("knotrail-qualify-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}
#[test]
fn a_new_process_goes_on_from_storage() {
    let path = directory("restart");
    let make = || Site::new(Fault::None);
    let mut site = Qualification::new(subject(&make, 4)).unwrap();
    wander(&mut site, &mut Dice(9), 60).unwrap();
    site.leave(&path).unwrap();
    assert!(site.finish().unwrap().is_clean());
    let child = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "goes_on_in_a_new_process",
            "--ignored",
            "--nocapture",
        ])
        .env(LEFT, &path)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&child.stdout);
    assert!(child.status.success(), "{said}");
    assert!(said.contains("went on"), "{said}");
    fs::remove_dir_all(path).unwrap();
}
#[test]
#[ignore = "run by a_new_process_goes_on_from_storage"]
fn goes_on_in_a_new_process() {
    let path = PathBuf::from(env::var(LEFT).unwrap());
    let make = || Site::new(Fault::None);
    let (mut site, restart) = Qualification::take_up(subject(&make, 4), &path).unwrap();
    assert_eq!((restart.wrong, restart.ran), (0, 0));
    assert!(restart.compared > 100);
    wander(&mut site, &mut Dice(10), 60).unwrap();
    let report = site.finish().unwrap();
    assert!(report.is_clean(), "{:?}", report.findings);
    println!("went on for {} steps", report.lines.len());
}
