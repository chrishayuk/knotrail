//! Which page of the file names which, so that a transaction notices when it gives a page a
//! second owner.
//!
//! In a sound file every page in use has exactly one: a page of a tree is named by the one
//! above it, and a page with the rest of a row by that row or by the page before. If the
//! list of free pages names a page that is in use, SQLite takes it, and what stood there is
//! gone without a word. The page that takes it is written, and the one that named it before
//! still does. This needs to know nothing of the tables, and nothing is read again for it.
//!
//! **This only says when to look.** Whether the file is broken says the check of SQLite. So
//! a mistake here on a sound file costs time, and refuses nothing.
use super::pages::{on_page, page_number, short, varint};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};

/// Stands for the owner of the first page of a tree.
const ROOT: u32 = u32::MAX;
const TREE_INNER: u8 = 5;
const INDEX_INNER: u8 = 2;
const INDEX_LEAF: u8 = 10;
const TREE_LEAF: u8 = 13;
/// The first page of the file begins with a head.
const HEAD: usize = 100;
const IN_BLOCK: u32 = 256;

/// What is known of a page. All zeros for one of which nothing is.
#[derive(Clone, Copy, Debug, Default)]
struct Known {
    /// The page that names it.
    by: u32,
    /// How often that one had been written then. **If it was written since, it says itself
    /// what it names,** and this counts no more.
    at: u32,
    /// How often this page was written.
    turn: u32,
    /// Whether it goes on with a row and is no page of a tree.
    is_rest: bool,
}
/// What a page that was written names.
#[derive(Debug)]
pub(super) enum Names {
    /// The pages below it, and those on which its rows go on.
    Tree { below: Vec<u32>, rests: Vec<u32> },
    /// It is no page of a tree. If it goes on with a row, this is the next one. If it is a
    /// list of free pages, see [`listed`].
    Rest { next: u32, listed: [u32; 2] },
    /// It says that it is a page of a tree, and is none.
    Broken,
}
impl Names {
    pub fn of(number: u32, page: &[u8]) -> Self {
        let head = if number == 1 { HEAD } else { 0 };
        match page.get(head) {
            Some(&(INDEX_INNER | TREE_INNER | INDEX_LEAF | TREE_LEAF)) => {
                tree(page, head).unwrap_or(Self::Broken)
            }
            _ => Self::Rest {
                next: page_number(page, 0).unwrap_or(0),
                listed: listed(page),
            },
        }
    }
}
/// If this is a list of free pages that SQLite has just written, one of the two is a page of
/// the file: the last one on it, which was put there, or the one behind it, which was taken
/// and is still to be read. Before that comes the next list, and how many there are.
fn listed(page: &[u8]) -> [u32; 2] {
    let count = page_number(page, 4).map_or(usize::MAX, |count| count as usize);
    if count > page.len() / 4 - 2 {
        return [0; 2];
    }
    let one = |n| page_number(page, 8 + 4 * n).unwrap_or(0);
    [count.checked_sub(1).map_or(0, one), one(count)]
}
fn tree(page: &[u8], head: usize) -> Option<Names> {
    let kind = page[head];
    let is_inner = matches!(kind, INDEX_INNER | TREE_INNER);
    let (mut below, mut rests) = (vec![], vec![]);
    if is_inner {
        below.push(page_number(page, head + 8)?);
    }
    let cells = head + if is_inner { 12 } else { 8 };
    for i in 0..short(page, head + 3)? {
        let mut at = short(page, cells + 2 * i)?;
        if is_inner {
            below.push(page_number(page, at)?);
            at += 4;
        }
        if kind == TREE_INNER {
            continue;
        }
        let size = varint(page, &mut at)? as usize;
        if kind == TREE_LEAF {
            varint(page, &mut at)?;
        }
        let here = on_page(page.len(), size, kind == TREE_LEAF);
        if here < size {
            rests.push(page_number(page, at + here)?);
        }
    }
    Some(Names::Tree { below, rests })
}
/// The pages that a transaction wrote.
#[derive(Debug, Default)]
pub(super) struct Wrote {
    pub pages: BTreeMap<u32, Names>,
    /// Those that lay there like this before it began, left from one that was taken back. SQLite
    /// may have written them again just so, or not at all. **So both count,** what they say
    /// and what was known before.
    pub doubtful: BTreeSet<u32>,
    /// Whether there were lists of free pages before it began. Without any, SQLite cannot
    /// have taken another page for one.
    pub had_free: bool,
    /// The last page of the file.
    pub last: u32,
}

/// The owner of every page in use. A page that is not known here is a free one, or a new one.
#[derive(Debug, Default)]
pub(super) struct Owners(BTreeMap<u32, Box<[Known; IN_BLOCK as usize]>>);
impl Owners {
    fn get(&self, page: u32) -> Known {
        let block = self.0.get(&(page / IN_BLOCK));
        block.map_or(Known::default(), |b| b[(page % IN_BLOCK) as usize])
    }
    fn at(&mut self, page: u32) -> &mut Known {
        let block = self.0.entry(page / IN_BLOCK);
        let block = block.or_insert_with(|| Box::new([Known::default(); IN_BLOCK as usize]));
        &mut block[(page % IN_BLOCK) as usize]
    }
    pub fn add_root(&mut self, page: u32) {
        self.at(page).by = ROOT;
    }
    /// Add a page of a file as it is now. False if it has an owner already.
    pub fn add(&mut self, page: u32, by: u32, is_rest: bool) -> bool {
        let at = self.get(by).turn;
        let known = self.at(page);
        let is_first = known.by == 0;
        (known.by, known.at, known.is_rest) = (by, at, is_rest);
        is_first
    }
    /// Whether a page may have two owners after a transaction, or is written as something
    /// else than its owner takes it for.
    pub fn is_strange(&self, wrote: &Wrote) -> bool {
        let now = Now::of(self, wrote);
        let mut named = now.claims.iter();
        if named.any(|(page, by)| {
            let old = self.get(*page);
            let is_root = old.by == ROOT;
            is_root || (by.len() > 1 || now.old(*page).is_some()) && now.owners(*page).len() > 1
        }) {
            return true;
        }
        wrote.pages.iter().any(|(page, names)| {
            let known = self.get(*page);
            let (by, is_rest) = match now.owners(*page)[..] {
                [one] => one,
                _ => return matches!(names, Names::Rest { .. }) && known.by == ROOT,
            };
            match names {
                Names::Tree { .. } => is_rest,
                Names::Broken => true,
                Names::Rest { .. } if !is_rest => true,
                // A row can be written again in its place. But if the free pages begin with one
                // of ours, SQLite writes the list there.
                Names::Rest { listed, .. } => {
                    let is_list = listed.iter().any(|page| (2..=wrote.last).contains(page));
                    wrote.had_free && is_list && by == known.by
                }
            }
        })
    }
    /// The transaction was committed.
    pub fn take_over(&mut self, wrote: &Wrote) {
        let now = Now::of(self, wrote);
        let mut all = vec![];
        // If one before still names the page too, SQLite has found the file sound or nobody
        // asked it. What was written last is right then.
        for (page, claims) in &now.claims {
            let mut used = claims.iter().filter(|(by, _)| now.is_used(*by));
            if let (Some((by, is_rest)), None) = (used.next(), used.next()) {
                all.push((*page, *by, *is_rest));
            }
        }
        for page in wrote.pages.keys() {
            let known = self.at(*page);
            known.turn = known.turn.wrapping_add(1);
        }
        for (page, by, is_rest) in all {
            self.add(page, by, is_rest);
        }
    }
    #[cfg(test)]
    pub fn owner(&self, page: u32) -> u32 {
        self.get(page).by
    }
}
/// The owners as they are after a transaction.
struct Now<'o> {
    known: &'o Owners,
    wrote: &'o Wrote,
    /// Which of the pages that were written name this one, and whether to go on with a row.
    claims: BTreeMap<u32, Vec<(u32, bool)>>,
    used: RefCell<BTreeMap<u32, bool>>,
}
impl<'o> Now<'o> {
    fn of(known: &'o Owners, wrote: &'o Wrote) -> Self {
        let mut now = Self {
            known,
            wrote,
            claims: BTreeMap::new(),
            used: RefCell::default(),
        };
        // Pages that go on with a row name the next one, also if only they were written.
        let is_rest = |page: &&u32| known.get(**page).is_rest;
        let mut todo: Vec<u32> = wrote.pages.keys().filter(is_rest).copied().collect();
        for (page, names) in &wrote.pages {
            if let Names::Tree { below, rests } = names {
                below.iter().for_each(|one| now.claim(*one, *page, false));
                rests.iter().for_each(|one| now.claim(*one, *page, true));
                todo.extend(rests);
            }
        }
        let mut done = BTreeSet::new();
        while let Some(page) = todo.pop() {
            if let Some(Names::Rest {
                next: next @ 1.., ..
            }) = wrote.pages.get(&page)
            {
                if done.insert(page) {
                    now.claim(*next, page, true);
                    todo.push(*next);
                }
            }
        }
        now
    }
    fn claim(&mut self, page: u32, by: u32, is_rest: bool) {
        self.claims.entry(page).or_default().push((by, is_rest));
    }
    /// The one before, if it still says so.
    fn old(&self, page: u32) -> Option<u32> {
        let known = self.known.get(page);
        let is_tree = !matches!(known.by, 0 | ROOT);
        let is_same =
            || !self.wrote.pages.contains_key(&known.by) || self.wrote.doubtful.contains(&known.by);
        let by = (is_tree && is_same()).then_some(known.by)?;
        (self.known.get(by).turn == known.at).then_some(by)
    }
    fn named(&self, page: u32) -> Vec<(u32, bool)> {
        let claims = self.claims.get(&page).into_iter().flatten().copied();
        let is_rest = self.known.get(page).is_rest;
        claims
            .chain(self.old(page).map(|by| (by, is_rest)))
            .collect()
    }
    /// Those that are in use themselves. SQLite does not write a page again that it gives
    /// back, so one can still name others.
    fn owners(&self, page: u32) -> Vec<(u32, bool)> {
        let mut named = self.named(page);
        named.retain(|(by, _)| self.is_used(*by));
        named
    }
    fn is_used(&self, page: u32) -> bool {
        // From one to the next, since a long row goes on over many pages.
        let (mut way, mut todo) = (vec![], vec![page]);
        let mut seen = BTreeSet::new();
        let mut is_used = false;
        while let Some(page) = todo.pop() {
            if let Some(known) = self.used.borrow().get(&page) {
                if *known {
                    is_used = true;
                    break;
                }
                continue;
            }
            if !seen.insert(page) {
                continue;
            }
            way.push(page);
            if self.known.get(page).by == ROOT {
                is_used = true;
                break;
            }
            todo.extend(self.named(page).into_iter().map(|(by, _)| by));
        }
        // With more than one way up only the first page is certain.
        let is_line = way
            .iter()
            .all(|page| self.named(page.to_owned()).len() <= 1);
        let certain = if is_line { way.len() } else { 1 };
        let mut used = self.used.borrow_mut();
        used.extend(way.into_iter().take(certain).map(|page| (page, is_used)));
        is_used
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    /// One tree of two pages, of which the second has a row that goes on over two more.
    fn owners() -> Owners {
        let mut all = Owners::default();
        all.add_root(2);
        for (page, by, is_rest) in [(3, 2, false), (4, 3, true), (5, 4, true)] {
            assert!(all.add(page, by, is_rest));
        }
        all
    }
    fn tree(below: &[u32], rests: &[u32]) -> Names {
        Names::Tree {
            below: below.to_vec(),
            rests: rests.to_vec(),
        }
    }
    fn rest(next: u32) -> Names {
        let listed = [0; 2];
        Names::Rest { next, listed }
    }
    fn is_strange<const N: usize>(pages: [(u32, Names); N]) -> bool {
        let wrote = Wrote {
            pages: BTreeMap::from(pages),
            had_free: true,
            last: 99,
            ..Wrote::default()
        };
        owners().is_strange(&wrote)
    }
    #[test]
    fn a_page_is_written_as_what_its_owner_takes_it_for() {
        // The same again, a longer row, and one that ends sooner.
        assert!(!is_strange([(3, tree(&[], &[4]))]));
        assert!(!is_strange([(4, rest(5)), (5, rest(6)), (6, rest(0))]));
        assert!(!is_strange([(3, tree(&[], &[4])), (4, rest(0))]));
        // Nobody names it any more, so it can become anything.
        assert!(!is_strange([(3, tree(&[], &[])), (4, tree(&[], &[]))]));

        assert!(is_strange([(3, rest(0))]), "a page of a tree");
        assert!(is_strange([(4, tree(&[], &[]))]), "the rest of a row");
        assert!(is_strange([(3, Names::Broken)]));
        assert!(is_strange([(2, rest(0))]), "the first page of a tree");
        let listed = [7, 0];
        let list = Names::Rest { next: 5, listed };
        assert!(is_strange([(4, list)]), "a list of free pages");
    }
    #[test]
    fn a_page_has_one_owner() {
        // It moved, and the one before was written without it.
        let moved = [(2, tree(&[3, 6], &[])), (3, tree(&[], &[]))];
        let [a, b] = moved;
        assert!(!is_strange([a, b, (6, tree(&[], &[4]))]));
        // The one before was not written, and still names it.
        assert!(is_strange([(2, tree(&[3, 6], &[])), (6, tree(&[], &[4]))]));
        assert!(is_strange([(2, tree(&[3, 6], &[])), (6, tree(&[], &[5]))]));
        assert!(is_strange([(3, tree(&[2], &[4]))]), "a first page");
        // The page that names it is in no tree itself.
        assert!(!is_strange([(6, tree(&[], &[4]))]));
    }
}
