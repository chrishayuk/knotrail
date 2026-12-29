//! Which graphs in the history of a base were learned from what may be wrong.
//!
//! This only reads. The history of the base is followed first, within a limit. The logs of
//! all evolutions are then read one entry at a time, and only what is in that history is
//! kept. **Whatever cannot be read or does not fit is said, and never taken for nothing.**
//! See `docs/doubted-learning.md`, points B1 to B4.
use super::{doubt, read_row, sql, Failed, SessionRow};
use crate::{
    compute::{
        bases::{BaseTrust, Refuted, Suspect, Unsure},
        log::{entry::START, Entry, Fact, Kind, Subject},
    },
    ordered2::{
        heads,
        sessions::{self, Listed},
    },
    Error, Pin,
};
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// The branch that keeps the graphs that an evolution learned again since. The digest of the
/// first entry of its log and the number of entries that it had by then follow.
pub(in crate::compute) const REPLACED: &str = "knotrail/replaced/";

/// How far to look.
#[derive(Clone, Copy)]
pub(crate) struct Limit {
    /// Commits in the history of the bases, and as many again in what was replaced.
    commits: usize,
    /// Entries of all logs together.
    rows: u64,
}
impl Limit {
    /// For whoever did not ask for it, such as somebody who opens a session. It holds about
    /// 100 bytes for each commit.
    pub const UNASKED: Self = Self::of(10_000);
    const ROWS_FOR_EACH: u64 = 25;

    pub const fn of(commits: usize) -> Self {
        Self {
            commits,
            rows: (commits as u64).saturating_mul(Self::ROWS_FOR_EACH),
        }
    }
}
/// The parents of a commit.
pub(crate) type Parents<'p> = &'p dyn Fn(&Pin) -> Result<Vec<Pin>, Error>;

impl From<Failed> for Unsure {
    fn from(_: Failed) -> Self {
        Self::Unread
    }
}
/// What was found out about some bases while there is a refutation.
pub(crate) struct Look<'p> {
    /// The refutations that this is about. None if they are not known.
    pub now: Option<Pin>,
    parents: Parents<'p>,
    limit: Limit,
    /// The parents of every commit that was looked at. None if they cannot be read.
    history: BTreeMap<Pin, Option<Vec<Pin>>>,
    /// Whether that is all of it.
    is_whole: bool,
    /// Whether it was replaced, and who learned it.
    suspects: BTreeMap<Pin, (bool, String)>,
    refuted: Vec<Refuted>,
    /// What could not be found out. It only concerns whoever rests on the commit, if there
    /// is one.
    unsure: Vec<(Option<Pin>, Unsure)>,
    /// Bases on which an evolution learned graphs that no save wrote, and what it learned
    /// there that is as good as the evolution.
    given_up: Vec<(Pin, BTreeSet<Pin>)>,
}
/// How far a chain of learned commits could be followed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach {
    Whole,
    /// It is not in the file, not even its last commit.
    Gone,
    /// A part of it is not known, and that was said, or nothing was followed.
    Cut,
}
/// What the log of an evolution says about the history of the bases.
#[derive(Default)]
struct Learned {
    base: Pin,
    /// The entry with which it recovered from all refutations of now.
    recovered: Option<u64>,
    /// Commits that it learned, by the last entry that led to each.
    named: BTreeMap<Pin, u64>,
    /// Those that it followed when learning again was completed.
    replaced: BTreeSet<Pin>,
    /// Whether all that it learned in their place is in `named`.
    is_again_known: bool,
    /// Commits that need not be followed once more.
    seen: BTreeSet<Pin>,
    /// Bases of chains that are not in the file, and the entries that led to them.
    gone: Vec<(Pin, u64)>,
    /// Those that a later entry replaced. A save writes only what is there by then, so a
    /// chain that was replaced before is missing in a file that is whole.
    given_up: Vec<(Pin, u64)>,
}
/// Whether a result was found to be wrong, or nobody can tell.
pub(crate) fn is_refuted(tx: &Connection) -> bool {
    !matches!(doubt::refutations(tx), Ok(Some(doubt::NOTHING)))
}
/// Whether there are shared results that nobody uses, since v0.10.0 or v0.10.1 left them behind
/// a refutation. For whoever only reports.
pub(crate) fn has_left(tx: &Connection) -> Result<bool, Failed> {
    match doubt::refutations(tx)? {
        Some(now) => doubt::are_left(tx, now),
        None => Ok(false),
    }
}
/// Look into the history of these bases, or None while no result was found to be wrong.
pub(crate) fn look<'p>(
    tx: &Connection,
    bases: impl IntoIterator<Item = Pin>,
    parents: Parents<'p>,
    limit: Limit,
) -> Option<Look<'p>> {
    let now = match doubt::refutations(tx) {
        Ok(Some(doubt::NOTHING)) => return None,
        now => now.ok().flatten(),
    };
    let mut look = Look {
        now,
        parents,
        limit,
        history: BTreeMap::new(),
        is_whole: true,
        suspects: BTreeMap::new(),
        refuted: vec![],
        unsure: vec![],
        given_up: vec![],
    };
    let Some(now) = now else {
        look.unsure.push((None, Unsure::Refutations));
        return Some(look);
    };
    look.follow(bases.into_iter().collect());
    if let Err(unsure) = look.ask_all(tx, now) {
        look.unsure.push((None, unsure));
    }
    Some(look)
}
impl Look<'_> {
    /// Read the history, nearest first.
    fn follow(&mut self, mut next: VecDeque<Pin>) {
        while let Some(pin) = next.pop_front() {
            if self.history.contains_key(&pin) {
                continue;
            }
            if self.history.len() >= self.limit.commits {
                self.is_whole = false;
                return;
            }
            let parents = (self.parents)(&pin).ok();
            self.is_whole &= parents.is_some();
            next.extend(parents.iter().flatten());
            self.history.insert(pin, parents);
        }
    }
    fn ask_all(&mut self, tx: &Connection, now: Pin) -> Result<(), Unsure> {
        let replaced = heads::all(tx).map_err(Failed::from)?.into_iter();
        let replaced = replaced.filter_map(|(name, ..)| Some(name.strip_prefix(REPLACED)?.into()));
        let replaced: Vec<String> = replaced.collect();
        for one in sessions::all(tx).map_err(Failed::from)? {
            if let Err(unsure) = self.ask(tx, &one, now, &replaced) {
                self.unsure.push((None, unsure));
            }
        }
        Ok(())
    }
    fn ask(
        &mut self,
        tx: &Connection,
        one: &Listed,
        now: Pin,
        replaced: &[String],
    ) -> Result<(), Unsure> {
        let row = read_row(tx, one)?;
        if row.refuted > 0 {
            self.refuted.push(Refuted {
                session: one.name.clone(),
                receipts: row.refuted,
            });
        }
        let Some(learned) = self.read(tx, one.id, &row, now, replaced)? else {
            return Ok(());
        };
        let is_right = |number| learned.recovered.is_some_and(|at| number >= at);
        let given_up = learned.given_up.iter();
        let given_up = given_up.filter(|(_, number)| !is_right(*number));
        let given_up: BTreeSet<Pin> = given_up.map(|(base, _)| *base).collect();
        if !given_up.is_empty() {
            let right = learned
                .named
                .iter()
                .filter(|(_, number)| is_right(**number));
            let right: BTreeSet<Pin> = right.map(|(pin, _)| *pin).collect();
            let given_up = given_up.into_iter().map(|base| (base, right.clone()));
            self.given_up.extend(given_up);
        }
        for (pin, number) in learned.named {
            // What it learned since is as good as the evolution.
            if is_right(number) {
                continue;
            }
            // One that is in doubt again may have replaced the right one.
            let is_replaced = learned.recovered.is_some()
                && learned.is_again_known
                && learned.replaced.contains(&pin);
            let known = self.suspects.entry(pin);
            let known = known.or_insert_with(|| (is_replaced, one.name.clone()));
            if is_replaced && !known.0 {
                *known = (true, one.name.clone());
            }
        }
        Ok(())
    }
    /// Whether anything that was learned on this commit can be in the history.
    fn concerns(&self, base: &Pin) -> bool {
        !self.is_whole || self.history.contains_key(base)
    }
    /// The commits of the history that an evolution learned between a base and this tip,
    /// as far as they were not seen.
    fn chain(&mut self, tip: Pin, base: Pin, seen: &mut BTreeSet<Pin>) -> (Vec<Pin>, Reach) {
        let (mut found, mut next) = (vec![], tip);
        if !self.concerns(&base) {
            return (found, Reach::Whole);
        }
        while next != base && seen.insert(next) {
            let known = self.history.get(&next);
            if known.is_some() {
                found.push(next);
            }
            if self.limit.commits == 0 {
                self.unsure.push((Some(base), Unsure::Limit));
                return (found, Reach::Cut);
            }
            self.limit.commits -= 1;
            let parents = match known {
                Some(parents) => parents.clone(),
                None => match (self.parents)(&next) {
                    Err(Error::Incomplete) if next == tip => return (found, Reach::Gone),
                    parents => parents.ok(),
                },
            };
            // One that was learned has one parent.
            let Some([parent]) = parents.as_deref() else {
                self.unsure.push((Some(base), Unsure::Unread));
                return (found, Reach::Cut);
            };
            next = *parent;
        }
        (found, Reach::Whole)
    }
    fn count(&mut self) -> Result<(), Unsure> {
        self.limit.rows = self.limit.rows.checked_sub(1).ok_or(Unsure::Limit)?;
        Ok(())
    }
    /// Read a log, one entry at a time. None if it is not that of an evolution.
    fn read(
        &mut self,
        tx: &Connection,
        id: i64,
        row: &SessionRow,
        now: Pin,
        replaced: &[String],
    ) -> Result<Option<Learned>, Unsure> {
        let unread = |_: rusqlite::Error| Unsure::Unread;
        let mut statement = tx.prepare_cached(sql::ENTRIES).map_err(unread)?;
        let mut rows = statement.query([id]).map_err(unread)?;
        let mut learned = Learned::default();
        // How many entries there were when something was replaced, and the entry with which
        // it recovered, whether that still counts or not.
        let (mut before, mut saved) = (vec![], None);
        let (mut next, mut last, mut tip) = (0, START, START);
        while let Some(found) = rows.next().map_err(unread)? {
            self.count()?;
            let number: i64 = found.get(0).map_err(unread)?;
            let (bytes, digest) = (found.get(1).map_err(unread)?, found.get(2).map_err(unread)?);
            let entry = Entry::read_behind(&last, next, bytes, digest).map_err(Failed::from)?;
            if number as u64 != next {
                return Err(Unsure::Unread);
            }
            let commit = entry.commit();
            let fact = entry.fact().map_err(Failed::from)?;
            let (mut is_completed, mut is_moved) = (false, false);
            match &fact {
                Fact::Begin(begin) if begin.subject == Subject::Session => return Ok(None),
                Fact::Begin(_) => {
                    learned.base = commit;
                    before = replaced_at(&digest, replaced);
                    saved = doubt::saved(tx, &digest)?;
                }
                Fact::Rebase { base } => {
                    let is_saved = saved
                        .as_ref()
                        .is_some_and(|saved| saved.at == (next, digest));
                    // The save that replaced something wrote this right behind.
                    is_completed = is_saved || before.iter().any(|entries| *entries <= next);
                    if is_completed {
                        before.retain(|entries| *entries > next);
                        let old = self.chain(tip, learned.base, &mut BTreeSet::new());
                        if old.1 == Reach::Gone {
                            self.unsure.push((Some(learned.base), Unsure::Unread));
                        }
                        learned.replaced.extend(old.0);
                    }
                    is_moved = learned.base != *base;
                    if is_moved {
                        // On this one it can have learned the base that it had.
                        learned.seen.clear();
                    }
                    learned.base = *base;
                }
                _ => {}
            }
            if let Some(saved) = saved.as_ref().filter(|saved| saved.at == (next, digest)) {
                let end = (row.entries.saturating_sub(1), row.last);
                let has_begun = matches!(entry.kind(), Kind::Rebase | Kind::Begin);
                if has_begun && saved.last == end && saved.refuted == now {
                    learned.recovered = Some(next);
                    // From here on all counts anew.
                    learned.seen.clear();
                }
            }
            if matches!(fact, Fact::Rebase { .. }) || commit == learned.base {
                learned.given_up.append(&mut learned.gone);
            }
            if commit != learned.base && self.concerns(&learned.base) {
                // The next tick adds one commit, and everything else can change them all.
                let (all, reach) = match fact {
                    Fact::Observe { .. } => {
                        // Behind a chain that is gone, the next one is followed to its end.
                        if learned.gone.is_empty() {
                            learned.seen.insert(commit);
                        }
                        let is_known = self.history.contains_key(&commit);
                        (is_known.then_some(commit).into_iter().collect(), Reach::Cut)
                    }
                    _ if commit == tip && !is_completed && !is_moved => (vec![], Reach::Cut),
                    _ => self.chain(commit, learned.base, &mut learned.seen),
                };
                learned.named.extend(all.into_iter().map(|pin| (pin, next)));
                match reach {
                    // It does not lead through any that is gone, so it replaced them.
                    Reach::Whole => learned.given_up.append(&mut learned.gone),
                    Reach::Gone => {
                        learned.gone.push((learned.base, next));
                        learned.seen.clear();
                    }
                    Reach::Cut => {}
                }
                if is_completed {
                    learned.is_again_known = reach == Reach::Whole;
                }
            } else if is_completed {
                learned.is_again_known = true;
            }
            (next, last, tip) = (next + 1, digest, commit);
        }
        // Nothing replaced these, so the last save wrote them and the file lost them.
        let lost = learned.gone.iter();
        let lost = lost.map(|(base, _)| (Some(*base), Unsure::Unread));
        self.unsure.extend(lost);
        match (next, last) == (row.entries, row.last) {
            true => Ok(Some(learned)),
            false => Err(Unsure::Unread),
        }
    }
    /// Whether one of these can be a graph that was given up and that no log names. Each has
    /// one parent, which is the base or another one that was learned there.
    fn can_be_given_up(&self, seen: &BTreeSet<Pin>) -> bool {
        self.given_up.iter().any(|(base, right)| {
            let is_next = |pin: &Pin| match self.history.get(pin) {
                Some(Some(parents)) => match parents[..] {
                    [parent] => parent == *base || right.contains(&parent),
                    _ => false,
                },
                _ => false,
            };
            seen.iter().any(|pin| !right.contains(pin) && is_next(pin))
        })
    }
    /// What this says about somebody who was given these.
    pub fn says(&self, bases: &[Pin]) -> BaseTrust {
        let (mut seen, mut next) = (BTreeSet::new(), VecDeque::new());
        next.extend(bases.iter().map(|base| (*base, *base)));
        let (mut affected, mut unsure) = (None, None);
        while let Some((pin, base)) = next.pop_front() {
            if !seen.insert(pin) {
                continue;
            }
            if let Some((is_replaced, session)) = self.suspects.get(&pin) {
                let suspect = || {
                    Box::new(Suspect {
                        base,
                        learned: pin,
                        session: session.clone(),
                        refuted: self.refuted.clone(),
                    })
                };
                if *is_replaced {
                    return BaseTrust::Wrong(suspect());
                }
                affected.get_or_insert_with(suspect);
            }
            match self.history.get(&pin) {
                Some(Some(parents)) => next.extend(parents.iter().map(|pin| (*pin, base))),
                Some(None) => unsure = Some(Unsure::Unread),
                None => _ = unsure.get_or_insert(Unsure::Limit),
            }
        }
        let is_about =
            |on: &Option<Pin>| on.is_none_or(|on| unsure.is_some() || seen.contains(&on));
        let other = self.unsure.iter().find(|(on, _)| is_about(on));
        let given_up = || self.can_be_given_up(&seen).then_some(Unsure::GivenUp);
        let unsure = other.map(|(_, why)| *why).or(unsure).or_else(given_up);
        match (affected, unsure) {
            (Some(suspect), _) => BaseTrust::Affected(suspect),
            (None, Some(unsure)) => BaseTrust::NotKnown(unsure),
            (None, None) => BaseTrust::NoKnownIssue,
        }
    }
}
/// How many entries this log had whenever something that it had learned was replaced, by the
/// names of the branches. One whose name was taken has another number behind that.
fn replaced_at(begin: &Pin, replaced: &[String]) -> Vec<u64> {
    let begin = format!("{:?}/", crate::Hex(begin));
    let ends = replaced.iter().filter_map(|name| name.strip_prefix(&begin));
    ends.filter_map(|end| end.split('/').next()?.parse().ok())
        .collect()
}
/// The name of a session and the bases that it has. None if that cannot be read.
type Given = (String, Option<Vec<Pin>>);
/// What every session has now, by its log.
pub(crate) fn given(tx: &Connection) -> Result<Vec<Given>, Failed> {
    let all = sessions::all(tx)?.into_iter().map(|one| {
        let bases = read_row(tx, &one).and_then(|row| given_to(tx, one.id, &row));
        (one.name, bases.ok())
    });
    Ok(all.collect())
}
fn given_to(tx: &Connection, id: i64, row: &SessionRow) -> Result<Vec<Pin>, Failed> {
    // Each with the first tick that runs on it.
    let mut bases: Vec<(u64, Pin)> = vec![];
    let mut statement = tx.prepare_cached(sql::ENTRIES)?;
    let mut rows = statement.query([id])?;
    let (mut next, mut last) = (0, START);
    while let Some(found) = rows.next()? {
        let entry = Entry::read_behind(&last, next, found.get(1)?, found.get(2)?)?;
        match entry.fact()? {
            Fact::Begin(_) => bases.push((0, entry.commit())),
            Fact::Rebase { base } => bases = vec![(0, base)],
            Fact::Revise { from, .. } => {
                bases.retain(|(first, _)| *first < from);
                bases.push((from, entry.commit()));
            }
            _ => {}
        }
        (next, last) = (next + 1, entry.digest());
    }
    match (next, last) == (row.entries, row.last) {
        true => Ok(bases.into_iter().map(|(_, pin)| pin).collect()),
        false => Err(Failed::Session),
    }
}
