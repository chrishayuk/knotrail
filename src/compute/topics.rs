//! Who is found under a topic, and who depends on that, at each tick.
use super::{past::Past, Operations, Topic};
use crate::{
    ordered2::{Occurrence, Outgoing},
    Id,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    iter,
    ops::Range,
    sync::Arc,
};

/// Every tick from some tick on, the ones still to come included.
pub(super) const FOREVER: u64 = u64::MAX;
/// What an operation found under each topic that it watches, by ID.
pub(super) type Found<'c> = BTreeMap<Topic, Vec<Occurrence<'c>>>;
/// Topics that an occurrence has during the same ticks. Shared, because
/// splitting a span and undoing a change both repeat them.
type Set = Arc<BTreeSet<Topic>>;

/// The topics of one occurrence from some tick up to another.
#[derive(Clone)]
struct Span {
    start: u64,
    end: u64,
    topics: Set,
}
/// Ticks from a multiple of a power of two up to the next one. Every finished
/// span is made of a few, and a tick lies in one of each size.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Block {
    size: u32,
    place: u64,
}
impl Block {
    fn around(tick: u64, size: u32) -> Self {
        Self {
            size,
            place: tick >> size,
        }
    }
    fn cover(mut start: u64, end: u64) -> impl Iterator<Item = Self> {
        iter::from_fn(move || {
            let left = end.checked_sub(start).filter(|left| *left > 0)?;
            let size = start.trailing_zeros().min(left.ilog2());
            let block = Self::around(start, size);
            start += 1 << size;
            Some(block)
        })
    }
}
/// Pairs of occurrences and topics, found from either side. Finding who has a
/// topic at a tick costs what is found, however many had it at another one.
#[derive(Default, Clone)]
struct Index {
    /// By occurrence and first tick. Spans do not overlap, and none is empty.
    spans: BTreeMap<(Id, u64), (u64, Set)>,
    /// Those that have the topic from a tick on, for ever.
    open: BTreeSet<(Topic, u64, Id)>,
    /// Those that had it throughout a block.
    closed: BTreeSet<(Topic, Block, Id)>,
    /// More than the size of any block used so far.
    sizes: u32,
}
impl Index {
    fn of(&self, id: Id, tick: u64) -> impl Iterator<Item = Topic> + '_ {
        let before = self.spans.range((id, 0)..=(id, tick));
        let now = before.last().filter(|(_, (end, _))| tick < *end);
        now.into_iter()
            .flat_map(|(_, (_, set))| set.iter().copied())
    }
    /// In no particular order, each once.
    fn under(&self, topic: Topic, tick: u64) -> impl Iterator<Item = Id> + '_ {
        let open = self.open.range((topic, 0, 0)..=(topic, tick, Id::MAX));
        let blocks = (0..self.sizes).map(move |size| Block::around(tick, size));
        let closed = blocks.flat_map(move |block| {
            let had = (topic, block, 0)..=(topic, block, Id::MAX);
            self.closed.range(had).map(|(_, _, id)| *id)
        });
        open.map(|(_, _, id)| *id).chain(closed)
    }
    /// Give an occurrence exactly these topics during some ticks. Returns what
    /// it had there, for [`Self::restore`], if it has or had any.
    fn set(&mut self, id: Id, ticks: &Range<u64>, topics: &BTreeSet<Topic>) -> Option<Vec<Span>> {
        let now = self.spans.range((id, 0)..=(id, ticks.start)).next_back();
        if now.is_some_and(|(_, (end, set))| *end >= ticks.end && **set == *topics) {
            return None;
        }
        let old = self.cut(id, ticks);
        if topics.is_empty() && old.is_empty() {
            return None;
        }
        if !topics.is_empty() {
            self.join(id, ticks, topics);
        }
        Some(old)
    }
    /// Put back what [`Self::set`] returned for the same ticks.
    fn restore(&mut self, id: Id, ticks: &Range<u64>, old: Vec<Span>) {
        self.cut(id, ticks);
        for span in old {
            self.join(id, &(span.start..span.end), &span.topics);
        }
    }
    /// Take everything away during some ticks, and return it.
    fn cut(&mut self, id: Id, ticks: &Range<u64>) -> Vec<Span> {
        let first = self.spans.range((id, 0)..=(id, ticks.start)).next_back();
        let first = first.map_or(ticks.start, |((_, start), _)| *start);
        let met = self.spans.range((id, first)..(id, ticks.end));
        let met = met.filter(|(_, (end, _))| *end > ticks.start);
        let met: Vec<Span> = met
            .map(|((_, start), span)| Span::of(*start, span))
            .collect();
        let mut taken = vec![];
        for span in met {
            self.remove(id, &span);
            let topics = &span.topics;
            for (start, end) in [
                (span.start, ticks.start.min(span.end)),
                (ticks.end.max(span.start), span.end),
            ] {
                if start < end {
                    self.insert(id, Span::new(start, end, topics));
                }
            }
            let (start, end) = (span.start.max(ticks.start), span.end.min(ticks.end));
            taken.push(Span::new(start, end, topics));
        }
        taken
    }
    /// Give topics during ticks at which there are none. Neighbours with the
    /// same ones become one span, so that a long history stays small.
    fn join(&mut self, id: Id, ticks: &Range<u64>, topics: &BTreeSet<Topic>) {
        let before = self.spans.range((id, 0)..(id, ticks.start)).next_back();
        let before = before.map(|((_, start), span)| Span::of(*start, span));
        let before = before.filter(|span| span.end == ticks.start && *span.topics == *topics);
        let after = self.spans.get(&(id, ticks.end));
        let after = after.map(|span| Span::of(ticks.end, span));
        let after = after.filter(|span| *span.topics == *topics);
        for span in before.iter().chain(&after) {
            self.remove(id, span);
        }
        let start = before.as_ref().map_or(ticks.start, |span| span.start);
        let end = after.as_ref().map_or(ticks.end, |span| span.end);
        let shared = before.or(after).map(|span| span.topics);
        let topics = shared.unwrap_or_else(|| Arc::new(topics.clone()));
        self.insert(id, Span { start, end, topics });
    }
    fn insert(&mut self, id: Id, span: Span) {
        for topic in span.topics.iter() {
            if span.end == FOREVER {
                self.open.insert((*topic, span.start, id));
                continue;
            }
            for block in Block::cover(span.start, span.end) {
                self.sizes = self.sizes.max(block.size + 1);
                self.closed.insert((*topic, block, id));
            }
        }
        self.spans.insert((id, span.start), (span.end, span.topics));
    }
    fn remove(&mut self, id: Id, span: &Span) {
        self.spans.remove(&(id, span.start));
        for topic in span.topics.iter() {
            if span.end == FOREVER {
                self.open.remove(&(*topic, span.start, id));
                continue;
            }
            for block in Block::cover(span.start, span.end) {
                self.closed.remove(&(*topic, block, id));
            }
        }
    }
}
impl Span {
    fn new(start: u64, end: u64, topics: &Set) -> Self {
        Self {
            start,
            end,
            topics: topics.clone(),
        }
    }
    fn of(start: u64, (end, topics): &(u64, Set)) -> Self {
        Self::new(start, *end, topics)
    }
}
/// What one occurrence declares.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Declared {
    /// The longest delay of any of its uses.
    pub delay: u64,
    /// Where it is found.
    pub topics: BTreeSet<Topic>,
    /// What it depends on.
    pub watches: BTreeSet<Topic>,
}
impl Declared {
    /// Ask the consumer.
    pub fn of<O: Operations>(ops: &O, node: &Occurrence<'_>, uses: &[Outgoing<'_>]) -> Self {
        Self {
            delay: uses.iter().map(|u| ops.delay(u)).max().unwrap_or(0),
            topics: ops.topics(node, uses).into_iter().collect(),
            watches: ops.watches(node).into_iter().collect(),
        }
    }
}
/// How to undo one [`Topics::set`].
pub(super) struct Before {
    id: Id,
    ticks: Range<u64>,
    topics: Option<Vec<Span>>,
    watches: Option<Vec<Span>>,
}
/// Agrees at every tick with the commit that the tick runs on.
#[derive(Clone, Default)]
pub(super) struct Topics {
    /// The first tick that this knows.
    since: u64,
    found: Index,
    watchers: Index,
}
impl Topics {
    /// Returns None if there was nothing to change.
    pub fn set(&mut self, id: Id, ticks: &Range<u64>, declared: &Declared) -> Option<Before> {
        let topics = self.found.set(id, ticks, &declared.topics);
        let watches = self.watchers.set(id, ticks, &declared.watches);
        let is_changed = topics.is_some() || watches.is_some();
        is_changed.then_some(Before {
            id,
            ticks: ticks.clone(),
            topics,
            watches,
        })
    }
    pub fn restore(&mut self, before: Before) {
        let Before { id, ticks, .. } = before;
        if let Some(topics) = before.topics {
            self.found.restore(id, &ticks, topics);
        }
        if let Some(watches) = before.watches {
            self.watchers.restore(id, &ticks, watches);
        }
    }
    /// Nobody has told this of any tick before.
    pub fn known_since(&mut self, tick: u64) {
        self.since = tick;
    }
    /// The topics under which an occurrence is found.
    pub fn of(&self, id: Id, tick: u64) -> Past<impl Iterator<Item = Topic> + '_> {
        Past::at(tick, self.since, || self.found.of(id, tick))
    }
    pub fn watched_by(&self, id: Id, tick: u64) -> Past<impl Iterator<Item = Topic> + '_> {
        Past::at(tick, self.since, || self.watchers.of(id, tick))
    }
    /// Everyone found under a topic, each once, in no particular order.
    pub fn under(&self, topic: Topic, tick: u64) -> Past<impl Iterator<Item = Id> + '_> {
        Past::at(tick, self.since, || self.found.under(topic, tick))
    }
    /// Everyone who depends on what is under any of these.
    pub fn watchers(&self, topics: &BTreeSet<Topic>, tick: u64) -> Past<BTreeSet<Id>> {
        let watchers = |topic: &Topic| self.watchers.under(*topic, tick);
        Past::at(tick, self.since, || {
            topics.iter().flat_map(watchers).collect()
        })
    }
}
/// The topics where something else is found now. An occurrence shows what it
/// is and what it declares, so a new row alone changes nothing where it stays.
pub(super) fn moved(
    before: BTreeSet<Topic>,
    after: &BTreeSet<Topic>,
    is_rewritten: bool,
) -> BTreeSet<Topic> {
    match is_rewritten {
        true => &before | after,
        false => &before ^ after,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nobody told it of the ticks before, which is not that nothing was declared there.
    #[test]
    fn a_tick_that_nobody_went_over_has_no_empty_answer() {
        const SINCE: u64 = 5;
        let topic = Topic::new("test", &[1]);
        let declared = Declared {
            topics: BTreeSet::from([topic]),
            watches: BTreeSet::from([topic]),
            ..Declared::default()
        };
        let mut topics = Topics::default();
        topics.known_since(SINCE);
        topics.set(3, &(0..FOREVER), &declared);
        fn told<T>(past: Past<T>) -> bool {
            matches!(past, Past::Looked(_))
        }
        for tick in 0..2 * SINCE {
            let is_known = tick >= SINCE;
            assert_eq!(told(topics.of(3, tick)), is_known);
            assert_eq!(told(topics.of(4, tick)), is_known);
            assert_eq!(told(topics.watched_by(3, tick)), is_known);
            assert_eq!(told(topics.under(topic, tick)), is_known);
            assert_eq!(told(topics.watchers(&declared.topics, tick)), is_known);
        }
    }

    #[test]
    fn an_index_matches_a_plain_set_and_can_be_put_back() {
        const TICKS: u64 = 8;
        const IDS: u64 = 5;
        let all: Vec<Topic> = (0..4u8).map(|t| Topic::new("test", &[t])).collect();
        let (mut index, mut plain) = (Index::default(), BTreeSet::new());
        let mut x = 1u64;
        for _ in 0..3000 {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let (id, start) = ((x >> 40) % IDS, (x >> 45) % TICKS);
            let ticks = match (x >> 50) % 4 {
                0 => start..FOREVER,
                1 => start..start + 1,
                _ => start..start + 1 + (x >> 33) % (TICKS - start),
            };
            let chosen = all
                .iter()
                .enumerate()
                .filter(|(i, _)| x >> (52 + i) & 1 == 1);
            let topics: BTreeSet<Topic> = chosen.map(|(_, t)| *t).collect();
            let old = index.set(id, &ticks, &topics);
            if (x >> 60).is_multiple_of(4) {
                if let Some(old) = old {
                    index.restore(id, &ticks, old);
                }
            } else {
                for tick in ticks.start..ticks.end.min(TICKS) {
                    plain.retain(|(t, i, _)| (*t, *i) != (tick, id));
                    plain.extend(topics.iter().map(|topic| (tick, id, *topic)));
                }
            }
            for tick in 0..TICKS {
                for topic in &all {
                    let ids = plain.iter().filter(|(t, _, o)| (t, o) == (&tick, topic));
                    let mut found: Vec<Id> = index.under(*topic, tick).collect();
                    found.sort();
                    assert!(found.into_iter().eq(ids.map(|(_, id, _)| *id)));
                }
                for id in 0..IDS {
                    let topics = plain.iter().filter(|(t, i, _)| (*t, *i) == (tick, id));
                    assert!(index.of(id, tick).eq(topics.map(|(.., topic)| *topic)));
                }
            }
        }
    }

    /// Moving to and fro for long must not make a change or its undo dearer.
    #[test]
    fn a_long_history_costs_a_change_nothing() {
        let [here, there] = [0, 1].map(|t| BTreeSet::from([Topic::new("test", &[t])]));
        let mut index = Index::default();
        for tick in 0..1 << 12 {
            let topics = if tick % 2 == 0 { &here } else { &there };
            let old = index.set(1, &(tick..FOREVER), topics).unwrap();
            assert!(old.len() <= 1);
        }
        assert_eq!((index.open.len(), index.sizes), (1, 1));
        let old = index.set(1, &(100..101), &there).unwrap();
        assert_eq!(old.len(), 1);
        // Three spans have become one, of the blocks 99, 100 to 101.
        assert_eq!(index.spans[&(1, 99)].0, 102);
        assert_eq!(index.sizes, 2);
    }
    #[test]
    fn blocks_cover_exactly_their_ticks_and_are_few() {
        for start in 0..70u64 {
            for end in start..70 {
                let blocks: Vec<Block> = Block::cover(start, end).collect();
                assert!(blocks.len() <= 12);
                for tick in 0..70 {
                    let met = blocks.iter().filter(|b| **b == Block::around(tick, b.size));
                    assert_eq!(met.count(), usize::from((start..end).contains(&tick)));
                }
            }
        }
        assert!(Block::cover(1, FOREVER - 1).count() <= 128);
    }
}
