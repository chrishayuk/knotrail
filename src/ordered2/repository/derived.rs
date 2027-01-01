//! Leaving out the indexes that follow from the rows of a graph, and building them again.
use super::{
    changes,
    dense::{self, holds_only, Form},
    heads,
    import::Straight,
    levels::add_pack,
    meta::may_write,
    publish::saved,
    seal,
    segments::packs,
    sql, Pack, Repository,
};
use crate::{
    ordered2::{
        assemble::{self, Use},
        dense::DenseWriter,
        diff::changed,
        edge::Outgoing,
        header::Header,
        history::ancestry,
        schema::{edge_key, use_key, Derived, Map},
        store::{ByPin, Stage},
        tree::{self, Changes, Key},
        Damage, Failure, Graph, Segment, Store, Verify,
    },
    Error, Pin,
};
use rusqlite::{params, Connection, Transaction};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// The features of a repository that leaves an index out. Whoever does not know them would
/// take it for damage.
pub(super) const VERSION: i64 = 1;
pub(super) const NO_INCOMING: &str = "no-incoming";
pub(super) const NO_OWNERS: &str = "no-owners";
fn feature(derived: Derived) -> &'static str {
    match derived {
        Derived::Incoming => NO_INCOMING,
        Derived::Owners => NO_OWNERS,
    }
}
/// The indexes that need not be there.
pub(super) fn left_out(db: &Connection) -> Result<Vec<Derived>, Failure> {
    let mut out = vec![];
    for derived in Derived::ALL {
        if db.query_row(sql::MUST_BE_READ, [feature(derived)], |r| r.get(0))? {
            out.push(derived);
        }
    }
    Ok(out)
}
/// Say that these are left out and that all others are there.
pub(super) fn say(tx: &Transaction<'_>, without: &[Derived]) -> Result<(), Failure> {
    for derived in Derived::ALL {
        let name = feature(derived);
        match without.contains(&derived) {
            true => tx.execute(sql::ADD_FEATURE, params![name, VERSION, "read"])?,
            false => tx.execute(sql::DROP_FEATURE, [name])?,
        };
    }
    (left_out(tx)?.len() == without.len())
        .then_some(())
        .ok_or(Failure::Damaged(Damage::Repository))
}
/// Every commit that something names.
fn named(db: &Connection) -> Result<Vec<Pin>, Failure> {
    let tips = heads::all(db)?.into_iter().map(|(_, tip, _)| tip);
    Ok(tips.chain(saved(db)?).collect())
}
/// These commits, each after its parents.
fn in_order(commits: &BTreeMap<Pin, Header>) -> Vec<Pin> {
    let (mut out, mut done) = (vec![], HashSet::new());
    for tip in commits.keys() {
        let mut todo = vec![*tip];
        while let Some(pin) = todo.last() {
            let parents = commits[pin].parents.iter();
            let before: Vec<_> = parents.filter(|p| !done.contains(*p)).copied().collect();
            if before.is_empty() {
                out.extend(done.insert(*pin).then_some(*pin));
                todo.pop();
            }
            todo.extend(before);
        }
    }
    out
}
fn is_whole(store: &Store<'_>, map: Map, root: &Pin) -> Result<bool, Error> {
    let mut lost = Ok(false);
    let mut look = |id: Pin| match store.length(&id) {
        Ok(found) => {
            if let Ok(is_lost) = &mut lost {
                *is_lost |= found.is_none();
            }
        }
        Err(e) => lost = Err(e),
    };
    match tree::reach(store, map.shape(), root, &mut HashSet::new(), &mut look) {
        Err(Error::Incomplete) => Ok(false),
        done => done.and(lost).map(|is_lost| !is_lost),
    }
}
/// What an index says about a use.
fn entry(derived: Derived, u: &Outgoing<'_>) -> (Key, Vec<u8>) {
    match derived {
        Derived::Incoming => (use_key(u.target, u.owner, u.id), vec![]),
        Derived::Owners => (edge_key(u.id), u.owner.to_le_bytes().to_vec()),
    }
}
/// How an index changes from one graph to another.
fn difference(derived: Derived, from: &Graph<'_>, to: &Graph<'_>) -> Result<Changes, Error> {
    let (mut before, mut after) = (BTreeMap::new(), BTreeMap::new());
    for delta in changed(from, to, Map::Forward)? {
        for (side, value) in [(&mut before, delta.before), (&mut after, delta.after)] {
            if let Some(value) = value {
                side.extend([entry(derived, &Outgoing::decode(delta.key, value)?)]);
            }
        }
    }
    let mut out = Changes::new();
    for key in before.keys().filter(|key| !after.contains_key(*key)) {
        out.insert(*key, None);
    }
    for (key, value) in after {
        if before.get(&key) != Some(&value) {
            out.insert(key, Some(value));
        }
    }
    Ok(out)
}

impl Repository {
    /// Drop an index of all graphs, with the packs that hold nothing else, and return
    /// those. Their files are left, as after a compaction, see [`Self::unreferenced`].
    ///
    /// **Nothing is lost,** and no identity changes. Whatever needs the index is refused as
    /// [`Error::Unindexed`] until [`Self::build_index`] has built it again. That includes
    /// edits of uses, and not edits that only put occurrences. A store that was loaded
    /// before says [`Error::Incomplete`] instead.
    ///
    /// Only [`Self::compact_dense`] and [`Self::build_index`] write packs that can go. If
    /// there is none, this does nothing.
    pub fn drop_index(&mut self, derived: Derived) -> Result<Vec<Pack>, Failure> {
        let (files, mut made) = (self.files.clone(), vec![]);
        let done = self.transact(|tx| {
            let mut dropped = vec![];
            for pack in packs(tx, &files)? {
                if pack.form()? == Form::Dense && holds_only(&pack, derived.map())? {
                    dropped.push(pack);
                }
            }
            if !dropped.is_empty() {
                let gone: Vec<Pin> = dropped.iter().map(|pack| pack.pin).collect();
                // What is left of the index could rest on what goes.
                changes::leave_out(tx, &files, derived.map(), (&mut dropped, &mut made))?;
                for pin in gone {
                    seal::one_row(tx.execute(sql::DROP_PACK, [pin])?, Damage::Repository)?;
                }
            }
            if !dropped.is_empty() {
                let mut without = left_out(tx)?;
                if !without.contains(&derived) {
                    without.push(derived);
                }
                say(tx, &without)?;
            }
            Ok(dropped)
        });
        done.inspect_err(|_| self.discard(&made))
    }
    /// The indexes that this repository leaves out.
    pub fn without(&self) -> Result<Vec<Derived>, Failure> {
        self.sealed(left_out)
    }
    /// Build an index that was left out, for every commit that a branch or a session
    /// reaches. Load a new store afterwards. If it is there, this does nothing.
    ///
    /// **Every root has to be the one that the commit names.** If one is not, this is
    /// refused as [`Error::Invalid`].
    ///
    /// The first commit costs one walk through all uses, with 24 bytes in memory for each.
    /// Every later one costs as much as it changed, and that stays in memory until the end.
    /// If the process stops, or if this is refused, the index still counts as left out, and
    /// what was built is used the next time.
    ///
    /// Refused as [`Error::Stale`] if somebody published or compacted meanwhile. Then try
    /// again. `limit` is the highest number of commits.
    pub fn build_index(&mut self, derived: Derived, limit: usize) -> Result<Vec<Pack>, Failure> {
        self.is_writable()?;
        if !self.without()?.contains(&derived) {
            return Ok(vec![]);
        }
        let map = derived.map();
        let mut built = vec![];
        let store = self.load(Verify::OnRead)?;
        let commits = ancestry(&store, &self.sealed(named)?, limit)?;
        let order = in_order(&commits);
        let mut done = BTreeSet::new();
        for commit in order.iter().filter(|pin| commits[*pin].parents.is_empty()) {
            let g = Graph::named(&store, *commit)?;
            let root = g.roots()[map];
            if done.insert(root) && !is_whole(&store, map, &root)? {
                built.push(self.build_whole(derived, &g)?);
            }
        }
        // What was built is read from its packs.
        let mut store = self.load(Verify::OnRead)?;
        let held = self.packs()?;
        let mut later: Vec<Segment> = vec![];
        for commit in &order {
            let Some(parent) = commits[commit].parents.first() else {
                continue;
            };
            let segment = {
                let from = Graph::named(&store, *parent)?;
                let to = Graph::named(&store, *commit)?;
                let (before, root) = (from.roots()[map], to.roots()[map]);
                if !done.insert(root) {
                    continue;
                }
                let changes = difference(derived, &from, &to)?;
                let mut stage = Stage::new(&store);
                let made = tree::update(&mut stage, &store, map.shape(), &before, changes)?;
                (made == root).then_some(()).ok_or(Error::Invalid)?;
                stage.seal().0
            };
            store.admit(segment.clone())?;
            later.push(segment);
        }
        let mut made = vec![];
        let mut rest = None;
        if later.iter().any(|segment| !segment.is_empty()) {
            rest = Some(self.files.install(&mut made, |out| {
                let (mut writer, mut given) = (DenseWriter::new(out)?, ByPin::default());
                for segment in &later {
                    for (id, body) in segment.objects()? {
                        if given.insert(id, ()).is_none() {
                            writer.put(id, body)?;
                        }
                    }
                }
                Ok(writer.finish()?.0)
            })?);
        }
        let files = self.files.clone();
        let done = self.transact(|tx| {
            let now = packs(tx, &files)?;
            let is_there = |pack: &Pack| now.iter().any(|is| is.pin == pack.pin);
            let is_known = |pin: &Pin| commits.contains_key(pin);
            if !held.iter().all(is_there) || !named(tx)?.iter().all(is_known) {
                return Err(Error::Stale.into());
            }
            if let Some(rest) = &rest {
                add_pack(tx, rest)?;
            }
            let mut without = left_out(tx)?;
            without.retain(|is| *is != derived);
            say(tx, &without)
        });
        done.inspect_err(|_| self.discard(&made))?;
        built.extend(rest);
        Ok(built)
    }
    /// Write the index of one graph to a pack of its own, which counts from then on for
    /// what is found, and not yet as an index that is there.
    fn build_whole(&mut self, derived: Derived, g: &Graph<'_>) -> Result<Pack, Failure> {
        {
            let tx = self.db.unchecked_transaction()?;
            seal::check(&tx)?;
            may_write(&tx, &self.files.file)?;
        }
        let mut uses: Vec<Use> = vec![];
        g.visit_uses(|u| {
            uses.push((u.target, u.owner, u.id));
            Ok(())
        })?;
        let mut made = vec![];
        let pack = self.files.install(&mut made, |out| {
            let mut sink = Straight::new(DenseWriter::new(out)?);
            let root = match derived {
                Derived::Incoming => assemble::incoming(&mut uses, &mut sink),
                Derived::Owners => assemble::owners(&mut uses, &mut sink),
            };
            let writer = sink.finish()?;
            (root? == g.roots()[derived.map()])
                .then_some(())
                .ok_or(Error::Invalid)?;
            Ok(writer.finish()?.0)
        })?;
        let done = self.transact(|tx| {
            // Whoever compacted meanwhile may have ended it.
            dense::begin(tx)?;
            add_pack(tx, &pack)
        });
        done.inspect_err(|_| self.discard(&made))?;
        Ok(pack)
    }
}
