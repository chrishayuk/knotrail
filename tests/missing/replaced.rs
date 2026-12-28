//! Parts of the graph that a history replaces while it runs, as a program does it today:
//! a trial, the receipt and the commit published together, and the candidate taken up.
//! **A session** goes on with it from any tick and logs the receipt. **An evolution** can
//! only start again from it, with `rebase`, which keeps no reason.
use crate::{
    learning::{body, wire},
    logged::{Pupil, PROMPT, WAITS},
    together::{Call, Runs, Told},
};
use knotrail::{
    ordered2::*,
    substitution::{Receipt, *},
    Id, Pin,
};
use std::{cell::RefCell, collections::HashSet};

/// Ticks that a panel compares. Fewer than the longest delay, so that it also accepts
/// what gives something else later.
const JUDGED: u64 = 5;
/// An occurrence that no graph has at first.
const ADDED: Id = 15;

/// A region, what comes in its place, and a result in it that has to stay the same
/// although nobody reads it.
type Swap = (&'static [Id], fn() -> Vec<Edit>, Option<Id>);
const SWAPS: [Swap; 5] = [
    // One sum for two. An occurrence goes away.
    (
        &[11, 12],
        || {
            let row = vec![wire(94, 8, 0.5, 0), wire(95, 10, 0.5, 1)];
            let gone = [Edit::SetRow(11, vec![]), Edit::RemoveNode(11)];
            [vec![Edit::SetRow(12, row)], gone.into()].concat()
        },
        Some(12),
    ),
    // The same where the first reads what is seven ticks old.
    (
        &[13, 14],
        || {
            let row = vec![wire(97, 9, 1.0, 7)];
            let gone = [Edit::SetRow(13, vec![]), Edit::RemoveNode(13)];
            [vec![Edit::SetRow(14, row)], gone.into()].concat()
        },
        Some(14),
    ),
    // Two for one. What it feeds decides what is learned.
    (
        &[8],
        || {
            vec![
                Edit::PutNode(ADDED, body("Sum", 0.0)),
                Edit::SetRow(ADDED, vec![wire(98, 6, 1.0, 2)]),
                Edit::SetRow(8, vec![wire(7, ADDED, 1.0, 0)]),
            ]
        },
        None,
    ),
    // A tick too old. A short panel from the first tick on does not notice.
    (
        &[13],
        || vec![Edit::SetRow(13, vec![wire(96, 9, 1.0, 8)])],
        None,
    ),
    // Wrong at once.
    (&[9], || vec![Edit::PutNode(9, body("Sum", 0.25))], None),
];
/// An accepted replacement that is not published yet.
struct Made {
    original: Pin,
    swap: Swap,
    from: u64,
    receipt: Receipt,
}
/// What the histories of this thread did with replacements.
#[derive(Clone, Debug, Default)]
pub struct Tally {
    /// For each of the swaps.
    pub accepted: [usize; SWAPS.len()],
    pub rejected: usize,
    pub misfit: usize,
    /// Taken up at a tick that had run already.
    pub back: usize,
    /// Saves of a session, and of an evolution, that ran on a replacement.
    pub sessions: usize,
    pub evolutions: usize,
}
#[derive(Default)]
struct State {
    made: Vec<Made>,
    candidates: HashSet<Pin>,
    tally: Tally,
}
thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}
pub fn tally() -> Tally {
    STATE.with_borrow(|state| state.tally.clone())
}
fn attempt(
    original: Pin,
    (region, edits, watched): Swap,
    from: u64,
    with: impl FnOnce(Proposal<'_>, &Panel<Pupil, fn() -> Pupil>) -> Tried,
) -> Tried {
    let observed = |tick: u64| vec![(PROMPT, tick as f64 / 4.0 + 1.0), (WAITS, 0.5)];
    let panel = Panel {
        operations: Pupil::default as fn() -> Pupil,
        options: crate::learning::LIMITS,
        observations: (0..from + JUDGED).map(observed).collect(),
        from,
        scope: Scope::Graph,
        watched: watched.into_iter().collect(),
        needed: 1,
    };
    let (region, edits) = (region.iter().copied().collect(), edits());
    let proposal = Proposal {
        original,
        region: &region,
        edits: &edits,
    };
    with(proposal, &panel)
}
type Tried = Result<Trial<Behaviour>, String>;
/// Try a replacement in the graph of now, or in one to begin with, and go on with it if
/// it is accepted.
pub fn take_up(runs: &mut Runs, store: &mut Store<'_>, call: &Call) -> Told {
    let original = match call.node % 3 {
        0 => call.base,
        _ => runs.session().revision(),
    };
    let from = match runs {
        Runs::Session(_) => call.tick,
        Runs::Evolution(_) => 0,
    };
    let number = (call.value * 8.0) as usize % SWAPS.len();
    let swap = SWAPS[number];
    let tried = attempt(original, swap, from, |proposal, panel| {
        trial(store, proposal, panel).map_err(|e| format!("{e:?}"))
    });
    let count = |add: &dyn Fn(&mut Tally)| STATE.with_borrow_mut(|state| add(&mut state.tally));
    let receipt = match tried {
        Ok(done) if *done.verdict() == Verdict::Accepted => done.receipt,
        Ok(done) => {
            count(&|tally| tally.rejected += 1);
            return Err(format!("{:?}", done.receipt));
        }
        Err(refused) => {
            count(&|tally| tally.misfit += 1);
            return Err(refused);
        }
    };
    let candidate = receipt.candidate;
    let ticks = runs.session().ticks();
    let told = match runs {
        Runs::Session(s) => {
            let graph = Graph::open(store, candidate).unwrap();
            let reason = knotrail::pin(&receipt.encode().unwrap());
            let done = s.revise_from(&graph, from, Some(reason));
            done.map(|_| vec![candidate]).map_err(|e| format!("{e:?}"))
        }
        Runs::Evolution(e) => {
            let done = e.rebase(store, candidate);
            let commits = done.map(|e| e.commits.iter().map(Commit::pin).collect());
            commits.map_err(|e| format!("{e:?}"))
        }
    };
    if told.is_ok() {
        count(&|tally| tally.accepted[number] += 1);
        if from < ticks {
            count(&|tally| tally.back += 1);
        }
        STATE.with_borrow_mut(|state| {
            state.candidates.insert(candidate);
            // The one that never stops says the same. One of them is enough.
            if state.made.iter().all(|m| m.receipt != receipt) {
                state.made.push(Made {
                    original,
                    swap,
                    from,
                    receipt,
                });
            }
        });
    }
    told
}
/// Publish every replacement that was taken up since the last save, each on a branch of
/// its own. It has to be the one that was tried in memory.
pub fn publish(repo: &mut Repository, runs: &Runs) {
    let made = STATE.with_borrow_mut(|state| std::mem::take(&mut state.made));
    for made in made {
        let branch = format!("replaced {:?} {}", made.receipt.candidate, made.from);
        if repo.head(&branch).unwrap().is_none() {
            let store = repo.load(Verify::OnRead).unwrap();
            repo.branch_at(&branch, made.original, &store).unwrap();
            let done = attempt(made.original, made.swap, made.from, |proposal, panel| {
                substitute(repo, &branch, proposal, panel).map_err(|e| format!("{e:?}"))
            });
            assert_eq!(done.unwrap().receipt, made.receipt);
        }
        let kept = receipts(repo, made.receipt.candidate).unwrap();
        assert!(kept.contains(&made.receipt));
    }
    let session = runs.session();
    STATE.with_borrow_mut(|state| {
        let State {
            candidates, tally, ..
        } = state;
        let is_replaced = |pin| candidates.contains(&pin);
        let mut graphs = (0..session.ticks()).map(|tick| session.revision_at(tick).unwrap());
        match runs {
            Runs::Session(_) => tally.sessions += usize::from(graphs.any(is_replaced)),
            Runs::Evolution(_) => {
                tally.evolutions += usize::from(graphs.next().is_some_and(is_replaced));
            }
        }
    });
}
