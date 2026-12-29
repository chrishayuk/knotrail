#![cfg(all(feature = "compute", feature = "sqlite"))]
//! What is said of graphs around a corrected evolution, and of every graph that an evolution
//! ever learned over random corrections and saves. See `base_warnings.rs`.
#[allow(dead_code)]
mod based;
#[allow(dead_code)]
mod learning;
#[allow(dead_code)]
mod logged;
#[path = "saved/scratch.rs"]
mod scratch;

use based::*;
use knotrail::{compute::*, ordered2::*, Pin};
use learning::LIMITS;
use logged::{Bits, Pupil, PROMPT};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

const NONE: BaseTrust = BaseTrust::NoKnownIssue;
const CORRECTED: &str = "corrected";

fn chain(evolution: &Evolution<Pupil>) -> Vec<Pin> {
    let session = evolution.session();
    let ticks = (0..session.ticks()).map(|tick| session.revision_at(tick).unwrap());
    let mut all: Vec<Pin> = ticks.chain([session.revision()]).collect();
    all.dedup();
    all
}
/// Whom a warning names, and whether the graph is known to be wrong.
fn blamed(trust: &BaseTrust) -> Option<(&str, bool)> {
    match trust {
        BaseTrust::Affected(suspect) => Some((&suspect.session, false)),
        BaseTrust::Wrong(suspect) => Some((&suspect.session, true)),
        _ => None,
    }
}
/// Every graph that somebody learned, with the way there from the first one.
#[derive(Default)]
struct Made {
    commits: BTreeMap<Pin, Commit>,
    ways: BTreeMap<Pin, Vec<Pin>>,
}
impl Made {
    fn note(&mut self, evolution: &Evolution<Pupil>, commits: Vec<Commit>) -> Vec<Pin> {
        let commits = commits.into_iter().map(|one| (one.pin(), one));
        self.commits.extend(commits);
        let all = chain(evolution);
        for (at, pin) in all.iter().enumerate() {
            self.ways.entry(*pin).or_insert(all[..=at].to_vec());
        }
        all
    }
    /// Publish one of them in a repository, as somebody does who has it from elsewhere.
    fn publish(&self, repo: &mut Repository, pin: Pin, name: &str) {
        let store = repo.load(Verify::OnRead).unwrap();
        let way = &self.ways[&pin];
        let is_there = |pin: &&Pin| Graph::open(&store, **pin).is_ok();
        let there = way.iter().take_while(is_there).count();
        repo.branch_at(name, way[there - 1], &store).unwrap();
        for pin in &way[there..] {
            repo.publish(name, &self.commits[pin], &[]).unwrap();
        }
    }
}
/// What the call, the audit and opening say of a session on this graph, which must agree.
fn said(desk: &mut Desk, name: &str) -> BaseTrust {
    let opened = desk.reader(name);
    let said = opened.base_trust();
    let asked = desk.sessions.base_trust(&desk.repo, &opened, ROOMY);
    assert_eq!(asked.unwrap(), said);
    assert_eq!(desk.audited(name).unwrap_or(NONE), said);
    said
}
fn corrected(desk: &mut Desk) -> Evolution<Pupil> {
    desk.reload();
    let (sessions, store) = (desk.sessions.clone(), &mut desk.store);
    let begun = sessions.begin_corrected(&desk.repo, MISLED, [], pupil(0), store, LIMITS);
    begun.unwrap().unwrap().evolution
}
/// Somebody else learns the same as the corrected one, and does not save it.
fn elsewhere(desk: &mut Desk) -> (Made, Vec<Pin>) {
    let (mut made, graph) = (
        Made::default(),
        Graph::open(&desk.store, desk.first).unwrap(),
    );
    let mut one = Evolution::new(pupil(0), &graph, LIMITS).unwrap();
    let mut all = vec![];
    for value in VALUES {
        let values = [(PROMPT, value), (logged::WAITS, 1.0)];
        let done = one.observe(&mut desk.store, values).unwrap();
        all = made.note(&one, done.commits);
    }
    (made, all)
}
/// Sessions on the graphs of the old one, on those of the corrected one and in the middle of
/// both, before the corrected one is saved, after that, and once it is in doubt itself.
#[test]
fn a_corrected_evolution_vouches_for_its_own_graphs_only() {
    let mut desk = Desk::new();
    desk.mislead();
    let old = chain(&desk.evolution(MISLED));
    let (made, right) = elsewhere(&mut desk);
    let places = [
        ("old tip", old[old.len() - 1]),
        ("old middle", old[old.len() / 2]),
        ("new tip", right[right.len() - 1]),
        ("new middle", right[right.len() / 2]),
        ("base", desk.first),
    ];
    assert!(places[..2].iter().all(|(_, pin)| !right.contains(pin)));
    assert!(places[2..4].iter().all(|(_, pin)| !old.contains(pin)));
    for (name, pin) in &places[2..4] {
        made.publish(&mut desk.repo, *pin, &format!("from elsewhere, {name}"));
    }
    for (name, pin) in places {
        desk.read_on(name, pin);
        assert_eq!(said(&mut desk, name), NONE);
    }
    desk.refute(FINDER);
    let check = |desk: &mut Desk, at: &str, of_new: Option<(&str, bool)>| {
        for (name, _) in places {
            let expected = match &name[..3] {
                // Nothing replaces a graph of the old one for good, since it stays in doubt.
                "old" => Some((MISLED, false)),
                "new" => of_new,
                _ => None,
            };
            let said = said(desk, name);
            assert_eq!(blamed(&said), expected, "{at}, {name}: {said}");
            assert!(expected.is_some() || said == NONE, "{at}, {name}: {said}");
        }
        for name in [MISLED, CORRECTED] {
            let base = desk.audited(name);
            assert!(base.is_none_or(|base| base == NONE), "{at}, {name}");
        }
    };
    check(&mut desk, "before", None);
    let mut new = corrected(&mut desk);
    assert_eq!(chain(&new), right);
    let own = desk.sessions.base_trust(&desk.repo, new.session(), ROOMY);
    assert_eq!(own.unwrap(), NONE);
    check(&mut desk, "begun", None);
    desk.save(CORRECTED, &mut new);
    check(&mut desk, "saved", None);
    // The old one goes on being saved, and says no more than before.
    let mut opened = desk.evolution(MISLED);
    desk.save(MISLED, &mut opened);
    check(&mut desk, "both saved", None);
    desk.refute("second");
    check(&mut desk, "refuted again", Some((CORRECTED, false)));
    let cured = desk.cure(CORRECTED);
    assert_eq!(chain(&cured), right);
    check(&mut desk, "learned again", None);
    // Its row is lost, and with it where it comes from and that it is trusted.
    let db = rusqlite::Connection::open(desk.file()).unwrap();
    db.execute_batch("DELETE FROM knotrail_doubt WHERE owner<>x''")
        .unwrap();
    check(&mut desk, "without its row", Some((CORRECTED, false)));
}
/// Another result is found to be wrong between its beginning and its first save. Its row then
/// says only where it comes from, and that is no trust.
#[test]
fn an_origin_alone_clears_no_graph() {
    let mut desk = Desk::new();
    desk.mislead();
    desk.refute(FINDER);
    let mut new = corrected(&mut desk);
    desk.refute("second");
    desk.save(CORRECTED, &mut new);
    assert_eq!(new.trust(), Trust::Doubtful);
    let sessions = desk.sessions.clone();
    assert!(sessions.origin(&desk.repo, CORRECTED).unwrap().is_some());
    let all = chain(&new);
    for (name, pin) in [("tip", all[all.len() - 1]), ("middle", all[all.len() / 2])] {
        desk.read_on(name, pin);
        assert_eq!(blamed(&said(&mut desk, name)), Some((CORRECTED, false)));
    }
    let cured = desk.cure(CORRECTED);
    assert_eq!(chain(&cured), all);
    for name in ["tip", "middle"] {
        assert_eq!(said(&mut desk, name), NONE);
    }
}
/// The corrected one learns on the same base. If that is what somebody learned wrongly, it is
/// told, before its first save and after it.
#[test]
fn a_corrected_evolution_on_a_wrong_base_is_told() {
    let mut desk = Desk::new();
    let mut other = desk.learned(WRONG, &VALUES);
    desk.save("other", &mut other);
    desk.reload();
    let graph = Graph::open(&desk.store, other.session().revision()).unwrap();
    let mut old = Evolution::new(pupil(WRONG), &graph, LIMITS).unwrap();
    for value in VALUES {
        observe(&mut desk, &mut old, value);
    }
    desk.save(MISLED, &mut old);
    desk.refute(FINDER);
    let mut new = corrected(&mut desk);
    assert_eq!(blamed(&new.session().base_trust()), Some(("other", false)));
    desk.save(CORRECTED, &mut new);
    let audited = desk.audited(CORRECTED).unwrap();
    assert_eq!(blamed(&audited), Some(("other", false)));
    let opened = desk.evolution(CORRECTED);
    assert_eq!(opened.trust(), Trust::Unquestioned);
    assert_eq!(opened.session().base_trust(), audited);
    desk.cure("other");
    let opened = desk.evolution(CORRECTED);
    assert_eq!(
        blamed(&opened.session().base_trust()),
        Some(("other", true))
    );
}

/// The old one learned some of its graphs from right results, and the corrected one learns
/// the same commits. The old one stays in doubt for good, so whoever is given one of these
/// goes on being warned, although an evolution that nobody doubts learned it too.
#[test]
fn a_graph_that_both_learned_stays_affected() {
    let mut desk = Desk::new();
    let mut old = desk.learned(0, &VALUES);
    desk.save(MISLED, &mut old);
    desk.refute(FINDER);
    let mut new = corrected(&mut desk);
    assert_eq!(chain(&new), chain(&old));
    desk.save(CORRECTED, &mut new);
    assert_eq!(desk.evolution(CORRECTED).trust(), Trust::Unquestioned);
    desk.read_on(READER, new.session().revision());
    assert_eq!(blamed(&said(&mut desk, READER)), Some((MISLED, false)));
}

/// The old one was corrected several times before its save, so some of its graphs are in no
/// file. The corrected one learns on the same base. Nothing is wrong with its graphs, but the
/// log of the old one does not tell them from those. That errs on the side of care.
#[test]
fn a_corrected_graph_beside_what_was_given_up_is_not_known() {
    let mut desk = Desk::new();
    let mut old = desk.learned(WRONG, &VALUES);
    for value in [0.75, 1.75, 1.25] {
        let done = old.intervene(&mut desk.store, 0, PROMPT, Some(value));
        done.unwrap();
    }
    desk.save(MISLED, &mut old);
    desk.refute(FINDER);
    let mut new = corrected(&mut desk);
    desk.save(CORRECTED, &mut new);
    assert_eq!(desk.evolution(CORRECTED).trust(), Trust::Unquestioned);
    desk.read_on(READER, new.session().revision());
    let given_up = BaseTrust::NotKnown(Unsure::GivenUp);
    assert_eq!(said(&mut desk, READER), given_up);
}
/// The only occurrence that learns replaces itself, so on the graph that it learned nothing
/// more is learned. An evolution begins on that graph, which somebody gave it, and is rebased
/// to the one before. It ends at the same commit, but that was its base and is learned now.
#[test]
fn a_base_that_is_learned_after_a_rebase_is_affected() {
    let mut desk = Desk::new();
    let silent = |id| Edit::PutNode(id, learning::body("Sum", 0.0));
    let learner = Edit::PutNode(5, learning::body("Learner", 0.0));
    let put = [silent(4), silent(7), learner];
    let before = commit(&desk.store, &[desk.first], &put).unwrap();
    desk.repo.publish("base", &before, &[]).unwrap();
    desk.reload();
    let begin = |desk: &mut Desk, on: Pin, value: f64| {
        let graph = Graph::open(&desk.store, on).unwrap();
        let mut one = Evolution::new(pupil(WRONG), &graph, LIMITS).unwrap();
        let values = [(PROMPT, value), (logged::WAITS, 1.0)];
        let done = one.observe(&mut desk.store, values).unwrap();
        (one, done.commits)
    };
    let mut values = (0..64).map(|n| f64::from(n) / 8.0);
    let (value, given) = values
        .find_map(|value| {
            let (_, commits) = begin(&mut desk, before.pin(), value);
            let given = commits.last()?;
            let is_silent = begin(&mut desk, given.pin(), value).1.is_empty();
            is_silent.then(|| (value, given.clone()))
        })
        .unwrap();
    desk.repo.publish("base", &given, &[]).unwrap();
    desk.reload();
    let given = given.pin();
    let (mut misled, _) = begin(&mut desk, given, value);
    assert_eq!(chain(&misled), [given]);
    misled.rebase(&mut desk.store, before.pin()).unwrap();
    assert_eq!(chain(&misled), [before.pin(), given]);
    desk.save(MISLED, &mut misled);
    desk.read_on(READER, given);
    desk.refute(FINDER);
    assert_eq!(desk.evolution(MISLED).trust(), Trust::Doubtful);
    assert_eq!(blamed(&said(&mut desk, READER)), Some((MISLED, false)));
}

/// An evolution learns on one graph, is corrected twice there and rebased, all before its first
/// save. Neither base was learned by anybody. **What it had before the rebase is in no file of
/// its own, and whoever has it from elsewhere is still told.**
#[test]
fn what_was_learned_before_a_rebase_is_never_clear() {
    let mut desk = Desk::new();
    let side = commit(&Store::new(), &[], &learning::base(0.5)).unwrap();
    desk.repo.publish("side", &side, &[]).unwrap();
    desk.reload();
    let mut made = Made::default();
    let graph = Graph::open(&desk.store, side.pin()).unwrap();
    let mut misled = Evolution::new(pupil(WRONG), &graph, LIMITS).unwrap();
    let mut given = BTreeMap::new();
    for value in VALUES {
        let values = [(PROMPT, value), (logged::WAITS, 1.0)];
        let done = misled.observe(&mut desk.store, values).unwrap();
        let all = made.note(&misled, done.commits);
        given.insert(all[all.len() - 1], true);
    }
    for value in [0.75, 1.75] {
        let done = misled.intervene(&mut desk.store, 0, PROMPT, Some(value));
        let all = made.note(&misled, done.unwrap().commits);
        for (at, pin) in all.iter().enumerate().skip(1) {
            // The log names the last one, and nobody names those on the way.
            given.entry(*pin).or_insert(at + 1 == all.len());
        }
    }
    misled.rebase(&mut desk.store, desk.first).unwrap();
    desk.save(MISLED, &mut misled);
    desk.refute(FINDER);
    desk.reload();
    let is_missing = |pin: &Pin| Graph::open(&desk.store, *pin).is_err();
    assert!(given.keys().all(is_missing));
    let mut told = [0, 0];
    for (at, (pin, is_named)) in given.into_iter().enumerate() {
        let name = format!("given {at}");
        made.publish(&mut desk.repo, pin, &name);
        desk.read_on(&name, pin);
        let said = said(&mut desk, &name);
        let is_affected = matches!(said, BaseTrust::Affected(_));
        let is_given_up = said == BaseTrust::NotKnown(Unsure::GivenUp);
        assert!(is_affected || is_given_up && !is_named, "{at}: {said}");
        told[usize::from(is_affected)] += 1;
    }
    assert!(told[0] > 0 && told[1] > 0, "{told:?}");
    for (name, base) in [("first", desk.first), ("side", side.pin())] {
        desk.read_on(&format!("on {name}"), base);
        assert_eq!(said(&mut desk, &format!("on {name}")), NONE);
    }
}

struct Random(u64);
impl Random {
    fn below(&mut self, end: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % end
    }
}
/// Learn, correct the past and save at random. Gives all that was learned meanwhile.
fn go_on(
    desk: &mut Desk,
    one: &mut Evolution<Pupil>,
    bases: [Pin; 2],
    r: &mut Random,
    made: &mut Made,
) -> BTreeSet<Pin> {
    let mut learned = BTreeSet::new();
    for _ in 0..4 + r.below(8) {
        let value = r.below(24) as f64 / 8.0;
        let ticks = one.session().ticks();
        let store = &mut desk.store;
        let done = match r.below(8) {
            0..=2 => one.observe(store, [(PROMPT, value), (logged::WAITS, 1.0)]),
            3..=5 if ticks > 0 => {
                let value = (value > 0.25).then_some(value);
                one.intervene(store, r.below(ticks), PROMPT, value)
            }
            // Also onto the one that it has, which learns the same again.
            6 => one.rebase(store, bases[r.below(2) as usize]),
            _ => {
                desk.save(MISLED, one);
                continue;
            }
        };
        // A value can be too large for the operation. Then nothing happened.
        if let Ok(done) = done {
            learned.extend(made.note(one, done.commits));
        }
    }
    desk.save(MISLED, one);
    learned
}
/// Whoever is given any graph that was ever learned while the evolution was in doubt, in the
/// middle of a correction or not, saved or not, is never told that there is no known issue.
#[test]
fn no_graph_that_was_ever_learned_in_doubt_has_no_known_issue() {
    let (mut fine, mut given_up, mut warned) = (0, 0, 0);
    // Among these are the histories that notice each way in which the look can miss a graph.
    for seed in [1, 2, 3, 22, 24, 36, 44u64] {
        let r = &mut Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut desk = Desk::new();
        let mut made = Made::default();
        let side = commit(&Store::new(), &[], &learning::base(0.5)).unwrap();
        desk.repo.publish("side", &side, &[]).unwrap();
        desk.reload();
        let bases = [desk.first, side.pin()];
        let graph = Graph::open(&desk.store, desk.first).unwrap();
        // One that is in doubt can have learned some of the right graphs.
        let mut one = Evolution::new(pupil(seed % 2), &graph, LIMITS).unwrap();
        let mut doubted = go_on(&mut desk, &mut one, bases, r, &mut made);
        desk.refute(FINDER);
        let mut right = BTreeSet::new();
        if r.below(3) > 0 {
            one = desk.cure(MISLED);
            right.extend(made.note(&one, vec![]));
            // Learning again gives no commits, but it saved them.
            right.extend(go_on(&mut desk, &mut one, bases, r, &mut made));
            if r.below(3) == 0 {
                desk.refute("second");
                doubted.append(&mut right);
                if r.below(2) == 0 {
                    one = desk.cure(MISLED);
                    right.extend(made.note(&one, vec![]));
                }
            }
        }
        doubted.retain(|pin| !right.contains(pin));
        doubted.retain(|pin| !bases.contains(pin));
        let all = doubted.iter().map(|pin| (*pin, true));
        for (at, (pin, is_doubted)) in all.chain(right.iter().map(|pin| (*pin, false))).enumerate()
        {
            let copy = desk.scratch.0.join(format!("copy {at}"));
            let mut repo = desk.repo.backup(&copy).unwrap();
            made.publish(&mut repo, pin, "from elsewhere");
            let sessions = Arc::new(Sessions::of(&mut repo, Bits, 1 << 24).unwrap());
            let store = repo.load(Verify::OnRead).unwrap();
            let graph = Graph::open(&store, pin).unwrap();
            let session = Session::new(pupil(0), &graph, LIMITS).unwrap();
            let said = sessions.base_trust(&repo, &session, ROOMY).unwrap();
            assert!(!is_doubted || said != NONE, "{seed} {at}");
            match said {
                BaseTrust::NoKnownIssue => fine += 1,
                BaseTrust::NotKnown(Unsure::GivenUp) => given_up += 1,
                BaseTrust::NotKnown(why) => panic!("{seed} {at}: {why}"),
                _ => warned += 1,
            }
        }
    }
    assert!(
        fine > 0 && given_up > 0 && warned > 0,
        "{fine} {given_up} {warned}"
    );
}
