//! Segments of a repository in which a chunk can be a change of an older one, see
//! [`changed`].
use super::{
    dense::{self, DamagedBlock},
    files::Files,
    levels::{add, add_pack, drop_segment, raise, LARGEST},
    seal,
    segments::{packs, Exact, Listing, Look, Place},
    sql, Pack,
};
use crate::{
    ordered2::{
        dense::{
            changed::{self, Body, Change, Name, DEEPEST, WORTH, WORTH_AGAIN, WORTH_LARGE},
            list, map_of,
        },
        edit,
        header::Header,
        schema::{Map, Roots},
        segment::{self, Segment},
        store::{ByPin, Store},
        Commit, Damage, Failure, Verify,
    },
    pin, Error, Pin,
};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap, HashSet},
    fs::File,
    io::{Read, Seek, Write},
};

/// The feature of a repository that has such segments.
pub(super) const CHANGES: &str = "changes";
pub(super) const VERSION: i64 = 1;
/// The feature of a repository where one of them has a list of edits without the records of
/// the graph. Only together with the one above.
pub(super) const LISTS: &str = "lists";

/// Whether there can be such segments.
pub(super) fn are_there(db: &Connection) -> Result<bool, Failure> {
    is_there(db, CHANGES)
}
fn is_there(db: &Connection, feature: &str) -> Result<bool, Failure> {
    Ok(db.query_row(sql::MUST_BE_READ, [feature], |r| r.get(0))?)
}
/// Refuse one without its feature, as for a dense pack.
pub(super) fn expect(db: &Connection) -> Result<(), Failure> {
    is_said(db, true)
}
fn is_said(db: &Connection, expected: bool) -> Result<(), Failure> {
    (are_there(db)? == expected)
        .then_some(())
        .ok_or(Failure::Damaged(Damage::Repository))
}
pub(super) fn begin(tx: &Transaction<'_>, has_list: bool) -> Result<(), Failure> {
    for feature in [CHANGES, LISTS].iter().take(1 + usize::from(has_list)) {
        tx.execute(sql::ADD_FEATURE, params![feature, VERSION, "read"])?;
        let is_said = is_there(tx, feature)?;
        is_said
            .then_some(())
            .ok_or(Failure::Damaged(Damage::Repository))?;
    }
    Ok(())
}
/// The last of them is gone.
pub(super) fn end(tx: &Transaction<'_>) -> Result<(), Failure> {
    tx.execute(sql::DROP_FEATURE, [CHANGES])?;
    tx.execute(sql::DROP_FEATURE, [LISTS])?;
    is_said(tx, false)
}
/// Whether the segment that begins with this part is one, and then whether it has lists. If
/// that cannot be read, whoever reads the segment says why.
pub(super) fn form(db: &Connection, part: i64) -> Result<Option<bool>, Failure> {
    let mut stmt = db.prepare_cached(sql::FIRST_BYTES)?;
    let found: Option<Vec<u8>> = stmt.query_row([part], |r| r.get(0)).optional()?;
    Ok(found.and_then(|magic| changed::form(&magic)))
}
/// As [`segment::measure`], for both forms.
pub(super) fn measure(head: &[u8], length: usize) -> Result<(usize, usize), Error> {
    match changed::form(head) {
        Some(_) => changed::measure(head, length),
        None => segment::measure(head, length),
    }
}
/// Refuse a whole segment of either form if its beginning does not have this pin.
pub(super) fn expect_pin(bytes: &[u8], expected: &Pin) -> Result<(), Error> {
    let start = measure(bytes, bytes.len()).map_err(|_| Error::Damaged)?.1;
    let found = bytes.get(..start).map(pin);
    (found.as_ref() == Some(expected))
        .then_some(())
        .ok_or(Error::Damaged)
}
/// How many objects a file of this length has.
pub(super) fn count(file: &mut File, length: usize) -> Result<usize, Failure> {
    let mut head = [0; changed::HEADER];
    file.rewind()?;
    file.read_exact(&mut head)?;
    Ok(changed::measure(&head, length)?.0)
}

impl Listing {
    /// An object of such a segment, made from its base and compared with its digest. Each
    /// base is less deep, so this ends.
    pub(super) fn make(
        &mut self,
        db: &Connection,
        (i, place): (usize, Place),
    ) -> Result<Vec<u8>, Failure> {
        let made = self.make_any(db, (i, place));
        let made = made.and_then(|bytes| match pin(&bytes) == place.entry.pin {
            true => Ok(bytes),
            false => Err(Error::Damaged.into()),
        });
        made.inspect_err(|_| self.0[i].forget())
    }
    fn make_any(
        &mut self,
        db: &Connection,
        (i, Place { entry, kind }): (usize, Place),
    ) -> Result<Vec<u8>, Failure> {
        let bytes = self.0[i].range(db, entry.offset, entry.len)?;
        let depth = changed::depth(kind).ok_or(Error::Damaged)?;
        if kind == changed::LIST {
            return self.make_list(db, &bytes);
        }
        if depth == 0 {
            return Ok(bytes);
        }
        let (name, steps) = changed::split(&bytes)?;
        let base = self.base(db, name, depth)?;
        let base = self.body(db, base)?;
        // The steps are numbered again by the map that the kind says.
        if map_of(&base) != changed::map(kind) {
            return Err(Error::Damaged.into());
        }
        self.with_names(db, i, |named| changed::apply(&base, steps, named))
    }
    /// A list of edits, with the records that the graph behind it has.
    fn make_list(&mut self, db: &Connection, body: &[u8]) -> Result<Vec<u8>, Failure> {
        if !is_there(db, LISTS)? {
            return Err(Failure::Damaged(Damage::Repository));
        }
        let (name, short) = changed::split(body)?;
        let state = self.beneath(db, &|held| held.find_name(db, name))?;
        let state = self.body(db, state)?;
        let roots = Roots::decode(&state)?;
        list::make(short, [roots[Map::Nodes], roots[Map::Forward]], |id| {
            let found = self.beneath(db, &|held| held.find(db, id))?;
            self.body(db, found)
        })
    }
    /// Where something is that another object rests on. **That is never a list,** whatever a
    /// directory says. Otherwise a forged list could rest on itself, and to make it would
    /// never end. One that is passed over does not hide another entry.
    fn beneath(&mut self, db: &Connection, look: Look<'_>) -> Result<(usize, Place), Failure> {
        let found = self.search_surely(db, &|held| {
            Ok(look(held)?.filter(|found| found.kind != changed::LIST))
        })?;
        Ok(found.ok_or(Error::Incomplete)?)
    }
    /// The edits of a commit in the short form, if that saves something. What the
    /// repository does not have is in `objects`, in ascending order.
    fn shorten(
        &mut self,
        db: &Connection,
        commit: &Commit,
        objects: &[(Pin, &[u8])],
    ) -> Result<Option<(Pin, Vec<u8>)>, Failure> {
        let here = |id: &Pin| {
            let at = objects.binary_search_by_key(id, |o| o.0).ok()?;
            Some(objects[at].1)
        };
        let header = Header::decode(here(&commit.pin()).ok_or(Error::Invalid)?)?;
        // Another commit can have the same one. An import has none.
        let (Some(edits), Some(state)) = (here(&header.changes), here(&header.state)) else {
            return Ok(None);
        };
        if edit::check(edits).is_err() {
            return Ok(None);
        }
        let slots = list::slots(objects.iter().map(|o| o.1))?;
        let fetch = |id: &Pin| match here(id) {
            Some(body) => Ok(body.to_vec()),
            None => Ok::<_, Failure>(self.read_object(db, id)?.ok_or(Error::Incomplete)?),
        };
        let body = short_body(edits, (&header.state, state), &slots, fetch)?;
        Ok(body.map(|body| (header.changes, body)))
    }
    /// The same, where a graph or a file that cannot be read only means that nothing is saved.
    /// **Made ready before the lock, a file that cannot be read is an error:** it can be
    /// there again under the lock, and the commit is written then as it would be there.
    fn short_list(
        &mut self,
        db: &Connection,
        commit: &Commit,
        objects: &[(Pin, &[u8])],
        is_ready: bool,
    ) -> Result<Option<(Pin, Vec<u8>)>, Failure> {
        let mut sorted = objects.to_vec();
        sorted.sort_unstable_by_key(|o| o.0);
        match self.shorten(db, commit, &sorted) {
            Err(unread @ Failure::Io(_)) if is_ready => Err(unread),
            Err(Failure::Graph(_) | Failure::Io(_)) => Ok(None),
            done => done,
        }
    }
    /// Where the base of something of this depth is.
    fn base(&mut self, db: &Connection, name: &Name, depth: u8) -> Result<(usize, Place), Failure> {
        self.beneath(db, &|held| {
            let found = held.find_name(db, name)?;
            // It can be there more than once.
            Ok(found.filter(|found| changed::depth(found.kind).is_some_and(|is| is < depth)))
        })
    }
    /// The change to write for a chunk whose base is there. None if the chunk has to be whole.
    /// Nothing says yet that it is right.
    fn choose<'c>(
        &mut self,
        db: &Connection,
        (change, mut base): (&'c Change, (usize, Place)),
        (body, pins): (&[u8], &[Pin]),
    ) -> Result<Option<Chosen<'c>>, Failure> {
        let mut change = Cow::Borrowed(change);
        let mut depth = changed::depth(base.1.kind).ok_or(Error::Damaged)?;
        let is_full = depth == DEEPEST;
        while is_full && depth > 0 {
            let entry = base.1.entry;
            let bytes = self.0[base.0].range(db, entry.offset, entry.len)?;
            base = self.base(db, changed::split(&bytes)?.0, depth)?;
            depth = changed::depth(base.1.kind).ok_or(Error::Damaged)?;
        }
        if is_full {
            let old = self.body(db, base)?;
            let again = Change::of((base.1.entry.pin, &old), body, pins);
            match again.filter(|again| again.is_below(WORTH_AGAIN, body)) {
                Some(again) => change = Cow::Owned(again),
                None => return Ok(None),
            }
        }
        Ok(Some(Chosen {
            change,
            depth: depth + 1,
            base,
        }))
    }
    /// Do something that asks for objects of a segment by their numbers.
    fn with_names<T>(
        &mut self,
        db: &Connection,
        i: usize,
        act: impl FnOnce(&dyn Fn(usize) -> Option<Pin>) -> Result<T, Error>,
    ) -> Result<T, Failure> {
        let (held, unread) = (RefCell::new(&mut self.0[i]), Cell::new(None));
        let named = |n: usize| {
            let held = &mut *held.borrow_mut();
            if n >= held.objects {
                return None;
            }
            let found = held.entry(db, n).map(|place| place.entry.pin);
            found.map_err(|failure| unread.set(Some(failure))).ok()
        };
        let done = act(&named);
        match unread.take() {
            Some(failure) => Err(failure),
            None => Ok(done?),
        }
    }
    /// The whole directory of a segment, compared with its pin.
    fn places(&mut self, db: &Connection, i: usize) -> Result<Vec<Place>, Failure> {
        let held = &mut self.0[i];
        held.compare(db)?;
        (0..held.objects).map(|n| held.entry(db, n)).collect()
    }
}
/// The change that is written for a chunk.
struct Chosen<'c> {
    change: Cow<'c, Change>,
    /// Its own one, with that of the base below it.
    depth: u8,
    base: (usize, Place),
}
/// The body of a list in the short form, for the graph with this state. None if that saves
/// too little or does not give the same again.
fn short_body(
    edits: &[u8],
    (id, state): (&Pin, &[u8]),
    slots: &list::Slots,
    mut fetch: impl FnMut(&Pin) -> Result<Vec<u8>, Failure>,
) -> Result<Option<Vec<u8>>, Failure> {
    let roots = Roots::decode(state)?;
    let roots = [roots[Map::Nodes], roots[Map::Forward]];
    let short = list::write(edits, roots, slots, &mut fetch)?;
    let body = [&id[..changed::NAME], &short].concat();
    if !changed::is_below(body.len(), WORTH, edits) {
        return Ok(None);
    }
    let is_right = list::makes(&short, roots, edits, &mut fetch)?;
    Ok(is_right.then_some(body))
}
/// Bytes of all directories that stay in memory while a commit is written. Its chunks are
/// looked for one by one, in any order.
const DIRECTORIES: usize = 64 << 20;
/// A pack of them has to save so much at least.
const SAVES: usize = 4 << 10;
/// Bytes of lists and their entries in one segment. Its positions have 32 bits.
const LONGEST: usize = u32::MAX as usize - changed::HEADER - size_of::<Pin>();
/// A whole segment, and what is in it.
type Filled = (Vec<u8>, HashSet<Pin>);
/// Bytes of chunks that stay in memory while the lists of a history are made.
const CHUNKS: usize = 64 << 20;
/// Chunks that are read at once. To begin a transaction costs more than to read one.
const TOGETHER: usize = 32;
/// Objects of a store, where a list asks for the same ones up to three times: for the places
/// of its uses, to write it, and to make it again.
struct Again<'s> {
    store: &'s Store<'s>,
    held: HashMap<Pin, Vec<u8>>,
    bytes: usize,
}
impl<'s> Again<'s> {
    fn new(store: &'s Store<'s>) -> Self {
        Self {
            store,
            held: HashMap::new(),
            bytes: 0,
        }
    }
    /// Read those that are not held, and hold them.
    fn read(&mut self, ids: &[Pin]) -> Result<(), Failure> {
        let mut away = ids.to_vec();
        away.retain(|id| !self.held.contains_key(id));
        for (id, body) in away.iter().zip(self.store.once(&away)) {
            let body = body?;
            if pin(&body) != *id {
                return Err(Error::Damaged.into());
            }
            self.bytes += body.len();
            self.held.insert(*id, body.into_owned());
        }
        Ok(())
    }
    fn get(&mut self, id: &Pin) -> Result<&[u8], Failure> {
        self.read(&[*id])?;
        Ok(self.held.get(id).ok_or(Error::Incomplete)?)
    }
    /// Let all go if it has become too much.
    fn tidy(&mut self) {
        if self.bytes > CHUNKS {
            self.held.clear();
            self.bytes = 0;
        }
    }
}
/// A segment with the short lists of a whole history, for a compaction that writes all else
/// into other packs. `all` has the edits and the state of each commit, and the chunks of its
/// uses that no commit before it has. Gives the lists that are in it too.
pub(super) fn short_lists(
    store: &Store<'_>,
    all: &[(Pin, Pin, Vec<Pin>)],
) -> Result<Option<Filled>, Failure> {
    let mut chunks = Again::new(store);
    let (mut made, mut saved, mut total) = (BTreeMap::new(), 0, 0);
    for (edits, state, uses) in all {
        // Nothing asks for a list twice.
        let list = store.once(&[*edits]).remove(0)?;
        if pin(&list) != *edits {
            return Err(Error::Damaged.into());
        }
        // An import has none. Two commits can have the same.
        if made.contains_key(edits) || edit::check(&list).is_err() {
            continue;
        }
        let mut slots = list::Slots::new();
        for ids in uses.chunks(TOGETHER) {
            chunks.read(ids)?;
            for id in ids {
                list::add_slots(&mut slots, chunks.get(id)?)?;
            }
            chunks.tidy();
        }
        let roots = chunks.get(state)?.to_vec();
        let fetch = |id: &Pin| {
            chunks.tidy();
            chunks.get(id).map(<[u8]>::to_vec)
        };
        let Some(body) = short_body(&list, (state, &roots), &slots, fetch)? else {
            continue;
        };
        let takes = body.len() + changed::ENTRY;
        if list.len() > takes && total + takes < LONGEST {
            saved += list.len() - takes;
            total += takes;
            made.insert(*edits, body);
        }
    }
    if saved < SAVES {
        return Ok(None);
    }
    let bodies = made.iter().map(|(id, body)| (*id, Body::List(body)));
    let bytes = changed::seal(bodies.collect())?;
    Ok(Some((bytes, made.into_keys().collect())))
}
/// Write such a segment as a pack.
pub(super) fn install(files: &Files, bytes: &[u8], made: &mut Vec<Pack>) -> Result<Pack, Failure> {
    let id = name_of(bytes)?;
    files.install(made, |out| {
        out.write_all(bytes)?;
        Ok(id)
    })
}
/// What was made for a chunk, or None if it has to be written whole because of something in
/// the graph. What cannot be read at all is no reason for that.
fn or_whole<T>(made: Result<Option<T>, Failure>) -> Result<Option<T>, Failure> {
    match made {
        Err(Failure::Graph(_)) => Ok(None),
        made => made,
    }
}
/// Add a commit with its chunks as changes, if this repository has the dense form and that
/// saves something. Whether it did.
///
/// **Each of them is made again from what the repository has** before it counts. What cannot
/// be made is written whole.
pub(super) fn add_commit(
    tx: &Transaction<'_>,
    files: &Files,
    commit: &Commit,
) -> Result<bool, Failure> {
    if !dense::is_allowed(tx)? {
        return Ok(false);
    }
    let mut listing = match Listing::read(tx, files, Listing::default(), |_| true) {
        // It needs nothing that is there, so a pack that cannot be opened does not stop it.
        Err(_) if commit.changes().is_empty() => return Ok(false),
        listing => listing?,
    };
    listing.share(Some(DIRECTORIES));
    let objects: Vec<_> = commit.segment().objects()?.collect();
    let mut pins: Vec<Pin> = objects.iter().map(|(id, _)| *id).collect();
    pins.sort_unstable();
    let mut changes: ByPin<Chosen<'_>> = ByPin::default();
    for (id, body) in &objects {
        let Some(change) = commit.changes().get(id) else {
            continue;
        };
        let mut make = || {
            let Some(found) = listing.find(tx, &change.base)? else {
                return Ok(None);
            };
            let Some(chosen) = listing.choose(tx, (change, found), (body, &pins))? else {
                return Ok(None);
            };
            let base = listing.body(tx, chosen.base)?;
            let is_right = chosen.change.apply(&base, &pins).as_deref() == Ok(*body);
            Ok::<_, Failure>(is_right.then_some(chosen))
        };
        if let Some(chosen) = or_whole(make())? {
            changes.insert(*id, chosen);
        }
    }
    let list = listing.short_list(tx, commit, &objects, false)?;
    if changes.is_empty() && list.is_none() {
        return Ok(false);
    }
    let body = |(id, body)| match (changes.get(&id), &list) {
        (Some(chosen), _) => (id, Body::Change(&chosen.change, chosen.depth)),
        (_, Some((edits, short))) if *edits == id => (id, Body::List(short)),
        _ => (id, Body::Whole(Cow::Borrowed(body))),
    };
    let bytes = changed::seal(objects.into_iter().map(body).collect())?;
    begin(tx, list.is_some())?;
    add(tx, 0, &bytes, bytes.len(), |_| Ok(()))?;
    Ok(true)
}
/// The packs of a commit that is too large for the database. They are written, and no row
/// names them yet.
pub(super) struct Large {
    packs: Vec<Pack>,
    /// What the pack of changes needs, if there is one.
    needs: Option<Needs>,
}
struct Needs {
    has_list: bool,
    /// The pins of all segments and packs in which the bases were found.
    seen: HashSet<Pin>,
    /// The beginning of the digest of each base, and the depth of what rests on it.
    bases: Vec<(Name, u8)>,
}
impl Large {
    /// Whether all that it rests on is there, for a writer that looks after others could write.
    /// The graph of the parent has to be there too, which the caller sees.
    ///
    /// A segment is named by the digests of its objects. So while those that were seen are
    /// there, nothing is gone. Otherwise somebody joined some or compacted, and every base is
    /// looked for again.
    fn is_sound(&self, tx: &Transaction<'_>, files: &Files) -> Result<bool, Failure> {
        let Some(needs) = &self.needs else {
            return Ok(true);
        };
        let mut listing = Listing::read(tx, files, Listing::default(), |_| true)?;
        let now: HashSet<Pin> = listing.0.iter().map(|held| held.pin).collect();
        if needs.seen.is_subset(&now) {
            return Ok(true);
        }
        listing.share(Some(DIRECTORIES));
        for (name, depth) in &needs.bases {
            match listing.base(tx, name, *depth) {
                Ok(_) => {}
                Err(Failure::Graph(_)) => return Ok(false),
                Err(unread) => return Err(unread),
            }
        }
        Ok(true)
    }
    #[cfg(test)]
    pub fn has_changes(&self) -> bool {
        self.needs.is_some()
    }
    /// Name its packs, if it is sound. Whether they were named.
    pub fn add(&self, tx: &Transaction<'_>, files: &Files) -> Result<bool, Failure> {
        if !self.is_sound(tx, files)? {
            return Ok(false);
        }
        dense::begin(tx)?;
        if let Some(needs) = &self.needs {
            begin(tx, needs.has_list)?;
        }
        self.packs.iter().try_for_each(|pack| add_pack(tx, pack))?;
        Ok(true)
    }
}
/// Write a commit that is too large for the database: a pack of changes, and a dense pack of
/// everything else, or one dense pack if changes save nothing. This needs no lock, see
/// [`Large::add`].
///
/// A dense pack makes most chunks much smaller too, so a change has to be smaller than that.
pub(super) fn write_large(
    db: &Connection,
    files: &Files,
    (commit, is_ready): (&Commit, bool),
    made: &mut Vec<Pack>,
) -> Result<Large, Failure> {
    if let Some(large) = write_changed(db, files, (commit, is_ready), made)? {
        return Ok(large);
    }
    let write = |out: &mut _| super::import::write_segment(commit.segment(), out);
    Ok(Large {
        packs: vec![files.install(made, write)?],
        needs: None,
    })
}
fn write_changed(
    db: &Connection,
    files: &Files,
    (commit, is_ready): (&Commit, bool),
    made: &mut Vec<Pack>,
) -> Result<Option<Large>, Failure> {
    let mut listing = Listing::read(db, files, Listing::default(), |_| true)?;
    listing.share(Some(DIRECTORIES));
    let objects: Vec<_> = commit.segment().objects()?.collect();
    let mut pins: Vec<Pin> = objects.iter().map(|(id, _)| *id).collect();
    pins.sort_unstable();
    let mut wanted = vec![];
    for (id, body) in &objects {
        let change = commit.changes().get(id);
        let Some(change) = change.filter(|change| change.is_below(WORTH_LARGE, body)) else {
            continue;
        };
        let mut make = || match listing.find(db, &change.base)? {
            Some(found) => listing.choose(db, (change, found), (body, &pins)),
            None => Ok(None),
        };
        if let Some(chosen) = or_whole(make())? {
            wanted.push((*id, *body, chosen));
        }
    }
    // In the order in which their bases lie, so that each block is read once.
    wanted.sort_unstable_by_key(|(id, _, Chosen { base: (i, at), .. })| (*i, at.entry.offset, *id));
    let list = listing.short_list(db, commit, &objects, is_ready)?;
    let named = |n: usize| pins.get(n).copied();
    // The numbers of children follow from what is in the pack. So each is made again with the
    // numbers that are written, and if one is not right, all are numbered anew without it.
    let changes = loop {
        let mut kept: Vec<Pin> = wanted.iter().map(|(id, ..)| *id).collect();
        kept.extend(list.iter().map(|(edits, _)| *edits));
        kept.sort_unstable();
        let mut changes: ByPin<(u8, Vec<u8>)> = ByPin::default();
        for (id, body, chosen) in &wanted {
            let mut make = || {
                let change = Body::Change(&chosen.change, chosen.depth);
                let (kind, bytes) = (change.kind(), change.bytes());
                let moved = changed::moved((kind, &bytes), &named, &kept)?;
                let base = listing.body(db, chosen.base)?;
                let steps = changed::split(&moved)?.1;
                let again = changed::apply(&base, steps, &|n| kept.get(n).copied())?;
                Ok::<_, Failure>((again == *body).then_some((kind, moved)))
            };
            if let Some(made) = or_whole(make())? {
                changes.insert(*id, made);
            }
        }
        if changes.len() == wanted.len() {
            break changes;
        }
        wanted.retain(|(id, ..)| changes.contains_key(id));
    };
    if changes.is_empty() && list.is_none() {
        return Ok(None);
    }
    let is_list = |id: &Pin| list.as_ref().is_some_and(|(edits, _)| edits == id);
    let bodies =
        (changes.iter()).map(|(id, (kind, moved))| (*id, Body::Moved(*kind, moved.clone())));
    let edits = list.iter().map(|(id, short)| (*id, Body::List(short)));
    let bytes = match changed::seal(bodies.chain(edits).collect()) {
        // Its positions have 32 bits, and those of a dense pack do not.
        Err(Error::Limit) => return Ok(None),
        sealed => sealed?,
    };
    let rest = objects
        .iter()
        .filter(|(id, _)| !changes.contains_key(id) && !is_list(id));
    let rest = rest.map(|(id, body)| (*id, *body));
    let rest = files.install(made, |out| super::import::write_objects(rest, out))?;
    let changed = install(files, &bytes, made)?;
    let bases = wanted.iter().map(|(.., chosen)| {
        let name = changed::name(&chosen.change.base);
        (name, chosen.depth)
    });
    Ok(Some(Large {
        packs: vec![rest, changed],
        needs: Some(Needs {
            has_list: list.is_some(),
            seen: listing.0.iter().map(|held| held.pin).collect(),
            bases: bases.collect(),
        }),
    }))
}
/// What became of some segments.
enum Joined {
    /// No object is left.
    Nothing,
    /// The one segment has no chunk of the map that goes.
    Same,
    Bytes(Vec<u8>),
}
/// One segment of these, without the chunks of a map. Of an object that several have, the
/// least deep stays, since another one can rest on it. Every chunk is made once, so damage
/// is refused and never spreads.
///
/// **A list is taken as it is.** Nothing that it names goes, and its bytes are compared with
/// what the pin of its segment covers. So damage to a list is refused, and damage to the graph
/// behind it stops neither a commit nor the dropping of an index.
fn joined(
    db: &Connection,
    listing: &mut Listing,
    members: &[usize],
    without: Option<Map>,
) -> Result<Joined, Failure> {
    let mut found: BTreeMap<Pin, (usize, Place)> = BTreeMap::new();
    for &i in members {
        for place in listing.places(db, i)? {
            let depth = changed::depth(place.kind).ok_or(Error::Invalid)?;
            let is = found.entry(place.entry.pin).or_insert((i, place));
            if changed::depth(is.1.kind).is_some_and(|is| depth < is) {
                *is = (i, place);
            }
        }
    }
    let (mut kept, count) = (vec![], found.len());
    for (id, (i, place)) in found {
        if place.kind == changed::LIST {
            kept.push((id, i, place, vec![]));
            continue;
        }
        let bytes = listing.body(db, (i, place))?;
        if without.is_none() || map_of(&bytes) != without {
            kept.push((id, i, place, if place.kind == 0 { bytes } else { vec![] }));
        }
    }
    if kept.is_empty() {
        return Ok(Joined::Nothing);
    }
    if without.is_some() && kept.len() == count {
        return Ok(Joined::Same);
    }
    for &i in members {
        if listing.0[i].has_lists {
            listing.0[i].compare_bodies(db)?;
        }
    }
    let pins: Vec<Pin> = kept.iter().map(|(id, ..)| *id).collect();
    let mut objects = Vec::with_capacity(kept.len());
    for (id, i, Place { entry, kind }, bytes) in kept {
        let body = match kind {
            0 => Body::Whole(Cow::Owned(bytes)),
            // What it names stays in the repository.
            changed::LIST => Body::Moved(kind, listing.0[i].range(db, entry.offset, entry.len)?),
            _ => {
                let body = listing.0[i].range(db, entry.offset, entry.len)?;
                let moved = |named: &dyn Fn(usize) -> Option<Pin>| {
                    changed::moved((kind, &body), named, &pins)
                };
                let moved = listing.with_names(db, i, moved)?;
                // What it comes from is dropped after this, so it has to give the same.
                let (name, steps) = changed::split(&moved)?;
                let depth = changed::depth(kind).ok_or(Error::Invalid)?;
                let base = listing.base(db, name, depth)?;
                let base = listing.body(db, base)?;
                let again = changed::apply(&base, steps, &|n| pins.get(n).copied())?;
                if pin(&again) != id {
                    return Err(Error::Invalid.into());
                }
                Body::Moved(kind, moved)
            }
        };
        objects.push((id, body));
    }
    Ok(Joined::Bytes(changed::seal(objects)?))
}
/// The pin of a whole segment.
fn name_of(bytes: &[u8]) -> Result<Pin, Error> {
    Ok(pin(&bytes[..changed::measure(bytes, bytes.len())?.1]))
}
/// Put it into the database at a level, or beside it if it has none or is too long.
fn put(
    tx: &Transaction<'_>,
    files: &Files,
    (level, bytes): (Option<i64>, &[u8]),
    made: &mut Vec<Pack>,
) -> Result<(), Failure> {
    if let Some(level) = level.filter(|_| bytes.len() <= LARGEST) {
        return add(tx, level, bytes, bytes.len(), |_| Ok(()));
    }
    add_pack(tx, &install(files, bytes, made)?)
}
/// As the joining of other segments, if one of these has changes.
pub(super) fn join(
    tx: &Transaction<'_>,
    files: &Files,
    level: i64,
    (pins, exact): (&[Pin], &Exact),
    made: &mut Vec<Pack>,
) -> Result<(), Failure> {
    // Packs are only asked for the bases of changes. If one cannot be opened and none of these
    // rests on it, that stops nothing.
    let listing = match Listing::read(tx, files, Listing::default(), |_| true) {
        Err(unread @ Failure::Io(_)) => {
            let here = Listing::read(tx, files, Listing::default(), |_| false)?;
            return join_in(tx, files, (here, level), (pins, exact), made).map_err(|e| match e {
                Failure::Graph(Error::Incomplete) => unread,
                e => e,
            });
        }
        listing => (listing?, level),
    };
    join_in(tx, files, listing, (pins, exact), made)
}
fn join_in(
    tx: &Transaction<'_>,
    files: &Files,
    (mut listing, level): (Listing, i64),
    (pins, exact): (&[Pin], &Exact),
    made: &mut Vec<Pack>,
) -> Result<(), Failure> {
    let is_member = |i: &usize| listing.0[*i].row.is_some() && pins.contains(&listing.0[*i].pin);
    let members: Vec<usize> = (0..listing.0.len()).filter(is_member).collect();
    let Joined::Bytes(bytes) = joined(tx, &mut listing, &members, None)? else {
        return Err(Error::Invalid.into());
    };
    let id = name_of(&bytes)?;
    let all = members.iter().map(|i| &listing.0[*i]);
    if raise(tx, all.clone(), &id, (level, exact))? {
        return Ok(());
    }
    put(tx, files, (Some(level), &bytes), made)?;
    all.into_iter()
        .try_for_each(|held| drop_segment(tx, held, exact))
}
/// Write every segment that has changes again without the chunks of a map, while all that
/// they rest on is still there. Packs that this replaces are given in `dropped`.
pub(super) fn leave_out(
    tx: &Transaction<'_>,
    files: &Files,
    map: Map,
    (dropped, made): (&mut Vec<Pack>, &mut Vec<Pack>),
) -> Result<(), Failure> {
    if !are_there(tx)? {
        return Ok(());
    }
    let mut listing = Listing::read(tx, files, Listing::default(), |_| true)?;
    let exact = Listing::to_write(tx)?.check_parts(tx)?;
    let mut new = vec![];
    for i in (0..listing.0.len()).rev() {
        if listing.0[i].is_changed {
            match joined(tx, &mut listing, &[i], Some(map))? {
                Joined::Same => {}
                Joined::Nothing => new.push((i, None)),
                Joined::Bytes(bytes) => new.push((i, Some(bytes))),
            }
        }
    }
    let mut packs = packs(tx, files)?;
    for (i, _) in &new {
        let held = &listing.0[*i];
        drop_segment(tx, held, &exact)?;
        if let Some(at) = packs.iter().position(|pack| pack.pin == held.pin) {
            seal::one_row(tx.execute(sql::DROP_PACK, [held.pin])?, Damage::Repository)?;
            dropped.push(packs.swap_remove(at));
        }
    }
    for (i, bytes) in &new {
        if let Some(bytes) = bytes {
            let level = listing.0[*i].row.map(|row| row.level);
            put(tx, files, (level, bytes), made)?;
        }
    }
    Ok(())
}
/// The segments with an object that cannot be made, and those objects.
pub(super) fn damaged(db: &Connection, files: &Files) -> Result<Vec<DamagedBlock>, Failure> {
    let mut out = vec![];
    if !are_there(db)? {
        return Ok(out);
    }
    let mut listing = Listing::read(db, files, Listing::default(), |_| true)?;
    for i in 0..listing.0.len() {
        let held = &mut listing.0[i];
        if !held.is_changed {
            // One whose first bytes are damaged looks like this, and is not passed over.
            if held.row.is_some() {
                expect_pin(&held.range(db, 0, held.length)?, &held.pin)?;
            }
            continue;
        }
        let mut objects = vec![];
        for place in listing.places(db, i)? {
            match listing.body(db, (i, place)) {
                Ok(_) => {}
                Err(Failure::Graph(e)) if e != Error::Unread => objects.push(place.entry.pin),
                Err(unread) => return Err(unread),
            }
        }
        if !objects.is_empty() {
            let (pack, block) = (listing.0[i].pin, 0);
            out.push(DamagedBlock {
                pack,
                block,
                objects,
            });
        }
    }
    Ok(out)
}
/// Give a store every segment and every pack that rests on others.
pub(super) fn add_to(
    db: &Connection,
    files: &Files,
    store: &mut Store<'_>,
    verify: Verify,
) -> Result<(), Failure> {
    let mut listing = Listing::read(db, files, Listing::default(), |_| true)?;
    for i in (0..listing.0.len()).rev() {
        if listing.0[i].is_changed {
            let mut objects = vec![];
            for place in listing.places(db, i)? {
                objects.push((place.entry.pin, listing.body(db, (i, place))?));
            }
            store.admit(Segment::seal(objects))?;
        } else if listing.0[i].row.is_some() {
            let held = &mut listing.0[i];
            store.attach(held.whole(db)?, held.pin, verify)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ordered2::{
        dense::changed::{seal, Body},
        repository::segments::PART,
        segment::Segment,
        tree::chunk::{Entries, Link},
    };

    fn put(db: &Connection, number: i64, bytes: &[u8]) {
        const ROOM: i64 = 1_000;
        let (objects, start) = measure(bytes, bytes.len()).unwrap();
        for (i, part) in bytes.chunks(PART).enumerate() {
            let add = "INSERT INTO knotrail_part VALUES(?1,?2)";
            db.execute(add, params![number * ROOM + i as i64, part])
                .unwrap();
        }
        let (id, len) = (pin(&bytes[..start]), bytes.len() as i64);
        let add = "INSERT INTO knotrail_segment VALUES(?1,0,?2,?3,?4,?5)";
        let row = params![number, id, len, objects as i64, number * ROOM];
        db.execute(add, row).unwrap();
    }
    /// What a repository with these segments, the newest last, says an object is.
    fn read_of(segments: &[&[u8]], id: &Pin) -> Result<Option<Vec<u8>>, Failure> {
        with(segments, |db, all| all.read_object(db, id))
    }
    fn with<T>(
        segments: &[&[u8]],
        act: impl FnOnce(&Connection, &mut Listing) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let db = Connection::open_in_memory().unwrap();
        let tables = "CREATE TABLE knotrail_segment(sequence INTEGER PRIMARY KEY,
                level INTEGER, pin BLOB, length INTEGER, objects INTEGER, part INTEGER);
            CREATE TABLE knotrail_part(part INTEGER PRIMARY KEY, data BLOB);
            CREATE TABLE knotrail_pack(pin BLOB PRIMARY KEY, length INTEGER, objects INTEGER);
            CREATE TABLE knotrail_feature(name TEXT PRIMARY KEY, version INTEGER, need TEXT);
            INSERT INTO knotrail_feature VALUES('changes', 1, 'read'), ('lists', 1, 'read');";
        db.execute_batch(tables).unwrap();
        for (number, bytes) in (1..).zip(segments) {
            put(&db, number, bytes);
        }
        let files = Files {
            file: "/nowhere/graph".into(),
            copy: [0; 32],
        };
        let mut all = Listing::read(&db, &files, Listing::default(), |_| true)?;
        act(&db, &mut all)
    }
    /// A list with this digest that asks the graph of this state for the occurrence 7.
    fn forged(id: Pin, state: &Pin) -> (Pin, Body<'static>) {
        let asks = [1, 16, 14];
        let body = [&state[..changed::NAME], &asks].concat();
        (id, Body::Moved(changed::LIST, body))
    }
    /// To make a list never needs another one. So whatever a directory says, it ends.
    #[test]
    fn a_list_that_rests_on_itself_is_refused() {
        const LIST: Pin = [9; 32];
        let is_refused = |objects: Vec<(Pin, Body<'_>)>| {
            let bytes = seal(objects).unwrap();
            let read = read_of(&[&bytes], &LIST);
            assert!(
                matches!(read, Err(Failure::Graph(Error::Incomplete))),
                "{read:?}"
            );
        };
        // It is its own state.
        is_refused(vec![forged(LIST, &LIST)]);
        // It is the root of the graph that it asks.
        let of = |root: Pin| Roots::try_from_fn(|_| Ok(root)).unwrap().encode();
        let state = of(LIST);
        let whole = Body::Whole(Cow::Borrowed(&state[..]));
        is_refused(vec![forged(LIST, &pin(&state)), (pin(&state), whole)]);
        // That root is a change, and the list is the base of it.
        let root = [8; 32];
        let state = of(root);
        let whole = Body::Whole(Cow::Borrowed(&state[..]));
        let change = Body::Moved(1, [&LIST[..changed::NAME], &[5]].concat());
        is_refused(vec![
            forged(LIST, &pin(&state)),
            (pin(&state), whole),
            (root, change),
        ]);
    }
    /// What a list rests on is only in its body. So the name of its segment covers that.
    #[test]
    fn a_segment_with_lists_is_named_by_its_bodies() {
        let [one, two] = [[1; 32], [2; 32]].map(|state| seal(vec![forged([9; 32], &state)]));
        let (one, two) = (one.unwrap(), two.unwrap());
        assert_eq!(one.len(), two.len());
        assert_ne!(name_of(&one).unwrap(), name_of(&two).unwrap());
        assert!(one.starts_with(changed::LISTS_MAGIC));
        // Only that form can have one.
        let mut old = changed::MAGIC.to_vec();
        old.extend(1_u32.to_le_bytes());
        old.extend((one.len() as u32 - 32).to_le_bytes());
        old.extend([9; 32]);
        old.extend((changed::HEADER as u32 + changed::ENTRY as u32).to_le_bytes());
        old.push(changed::LIST);
        old.extend(&one[changed::HEADER + changed::ENTRY + 32..]);
        let read = read_of(&[&old], &[9; 32]);
        assert!(
            matches!(read, Err(Failure::Graph(Error::Invalid))),
            "{read:?}"
        );
    }
    /// A list is not made when segments are joined, so its bytes are compared there.
    #[test]
    fn a_damaged_list_is_not_taken_over() {
        let whole = seal(vec![forged([9; 32], &[1; 32])]).unwrap();
        for at in changed::HEADER + changed::ENTRY..whole.len() {
            let mut bytes = whole.clone();
            bytes[at] ^= 1;
            let all = |bytes: &[u8]| with(&[bytes], |db, listing| joined(db, listing, &[0], None));
            assert!(matches!(all(&whole), Ok(Joined::Bytes(same)) if same == whole));
            // The digest of the bodies is a part of what the name covers.
            let refused = all(&bytes);
            assert!(matches!(refused, Err(Failure::Graph(Error::Damaged))));
        }
    }
    /// The chunk that a list needs is found, although a newer segment says that it is a list.
    #[test]
    fn a_forged_list_hides_nothing() {
        let put = |n| edit::Edit::PutNode(7, crate::ordered2::Body::new("Op", n, &[]).unwrap());
        let made = crate::ordered2::commit(&Store::new(), &[], &[put(1)]).unwrap();
        let all: Vec<_> = made.segment().objects().unwrap().collect();
        let of = |id: &Pin| all.iter().find(|o| o.0 == *id).unwrap().1;
        let header = Header::decode(of(&made.pin())).unwrap();
        let root = Roots::decode(of(&header.state)).unwrap()[Map::Nodes];
        let rest = all.iter().filter(|o| o.0 != header.changes);
        let rest = Segment::seal(rest.map(|o| (o.0, o.1.to_vec())).collect());
        let list = seal(vec![forged(header.changes, &header.state)]).unwrap();
        let other = seal(vec![forged(root, &header.state)]).unwrap();
        for all in [&[rest.bytes(), &list][..], &[rest.bytes(), &list, &other]] {
            let read = read_of(all, &header.changes).unwrap();
            assert_eq!(read.as_deref(), Some(of(&header.changes)));
        }
    }
    /// The map that a kind says decides how its steps are numbered again when segments are
    /// joined. So a wrong one is refused before, although the object could be made.
    #[test]
    fn a_change_that_names_another_map_is_refused() {
        let link = |n: u8| Link::<3> {
            last: [0; 3],
            pin: [n; 32],
            count: 5,
        };
        let chunk = |links: &[(u64, u8)]| {
            let mut all = Entries::default();
            for (key, n) in links {
                all.push([*key, 1, 0], &link(*n).encode()).unwrap();
            }
            all.encode(Map::Forward.shape(), 1)
        };
        let old = chunk(&[(5, 1), (900, 2)]);
        let new = chunk(&[(5, 1), (6, 3), (900, 4)]);
        let change = Change::of((pin(&old), &old), &new, &[pin(&new)]).unwrap();
        let good = seal(vec![(pin(&new), Body::Change(&change, 1))]).unwrap();
        // The kind is the last byte of the only entry. Its upper four bits say the map.
        let kind = changed::HEADER + changed::ENTRY - 1;
        assert_eq!(good[kind], 0x11);
        for map in 0..=4 {
            let mut bytes = good.clone();
            bytes[kind] = map << 4 | 1;
            let first = Segment::seal(vec![(pin(&old), old.clone())]);
            let read = read_of(&[first.bytes(), &bytes], &pin(&new));
            match map {
                1 => assert_eq!(read.unwrap(), Some(new.clone())),
                _ => assert!(read.is_err()),
            }
        }
    }
}
