//! Objects that stay outside of a store until somebody asks for them.
use crate::{Error, Pin};
use std::sync::{
    atomic::{AtomicUsize, Ordering::Relaxed},
    Arc, OnceLock,
};

/// What [`Source::read`] gives for an object.
pub(crate) type Found = Result<Option<Vec<u8>>, Error>;

/// Where a store reads what it does not hold.
pub(crate) trait Source: Send + Sync {
    /// The length of an object, or None if it is not found. A damaged directory can hide it.
    fn length(&self, id: &Pin) -> Result<Option<usize>, Error>;
    /// Whether each of these is found, which are in order and each once. False and an error
    /// say nothing about any of them.
    #[cfg(feature = "compute")]
    fn lists(&self, ids: &[Pin]) -> Result<bool, Error> {
        for id in ids {
            if self.length(id)?.is_none() {
                return Ok(false);
            }
        }
        Ok(true)
    }
    /// The bytes of an object, compared with its digest, or None if it is not there.
    fn read(&self, id: &Pin) -> Result<Option<Vec<u8>>, Error>;
    /// The same for several, each with its own outcome. An error of the whole says nothing
    /// about any of them.
    fn read_each(&self, ids: &[Pin]) -> Result<Vec<Found>, Error> {
        Ok(ids.iter().map(|id| self.read(id)).collect())
    }
    /// Number of objects and total bytes of all segments.
    fn size(&self) -> (usize, usize);
    /// Keep about so many bytes of directories in memory from now on, or all that is read of
    /// them.
    fn hold_directories(&self, room: Option<usize>);
}
/// Two bits of the digest choose a branch.
const BRANCHES: usize = 4;
type Slots = [OnceLock<Box<Node>>; BRANCHES];

struct Node {
    id: Pin,
    body: Box<[u8]>,
    below: Slots,
}
/// What was read, until the store gives it up. Something that is kept never
/// moves, so a reader can borrow it while others add more. That is why this is
/// a tree that only grows, and not a map behind a lock.
#[derive(Default)]
struct Known(Slots);

fn branch(id: &Pin, depth: usize) -> usize {
    usize::from(id[depth / 4] >> (2 * (depth % 4))) % BRANCHES
}
impl Known {
    fn get(&self, id: &Pin) -> Option<&[u8]> {
        let mut slots = &self.0;
        for depth in 0.. {
            let node = slots[branch(id, depth)].get()?;
            if node.id == *id {
                return Some(&node.body);
            }
            slots = &node.below;
        }
        None
    }
    fn keep(&self, id: &Pin, body: Vec<u8>) -> &[u8] {
        let mut new = Some(Box::new(Node {
            id: *id,
            body: body.into(),
            below: Slots::default(),
        }));
        let mut slots = &self.0;
        for depth in 0.. {
            let slot = &slots[branch(id, depth)];
            let node = slot.get_or_init(|| new.take().expect("it is placed once"));
            if node.id == *id {
                return &node.body;
            }
            slots = &node.below;
        }
        unreachable!("different digests part before their end")
    }
}
/// A source, and everything that was read from it.
pub(crate) struct Outside {
    source: Arc<dyn Source>,
    known: Known,
    /// Bytes of all bodies that are known. Two readers of the same one count it twice.
    known_bytes: AtomicUsize,
}
impl Outside {
    #[cfg(feature = "sqlite")]
    pub fn new(source: impl Source + 'static) -> Self {
        Self {
            source: Arc::new(source),
            known: Known::default(),
            known_bytes: AtomicUsize::new(0),
        }
    }
    /// The same source, with nothing read from it yet.
    #[cfg(feature = "compute")]
    pub fn anew(&self) -> Self {
        Self {
            source: self.source.clone(),
            known: Known::default(),
            known_bytes: AtomicUsize::new(0),
        }
    }
    /// Give up what was read, if that is more than so many bytes. All of it, as nobody
    /// knows which part is used. Nothing is borrowed from it while somebody has this for
    /// itself.
    pub fn forget_beyond(&mut self, bytes: usize) {
        if *self.known_bytes.get_mut() > bytes {
            self.known = Known::default();
            *self.known_bytes.get_mut() = 0;
        }
    }
    /// See [`Source::hold_directories`]. This counts for everybody who reads there.
    pub fn hold_directories(&self, room: Option<usize>) {
        self.source.hold_directories(room);
    }
    pub fn known_bytes(&self) -> usize {
        self.known_bytes.load(Relaxed)
    }
    /// Whether the source has an object now, and can give it whole.
    pub fn has_whole(&self, id: &Pin) -> bool {
        matches!(self.source.read(id), Ok(Some(_)))
    }
    /// What was read already.
    pub fn known(&self, id: &Pin) -> Option<&[u8]> {
        self.known.get(id)
    }
    /// Read what is not known.
    pub fn find(&self, id: &Pin) -> Result<Option<&[u8]>, Error> {
        let Some(body) = self.source.read(id)? else {
            return Ok(None);
        };
        self.known_bytes.fetch_add(body.len(), Relaxed);
        Ok(Some(self.known.keep(id, body)))
    }
    /// Read some objects and keep nothing.
    pub fn once(&self, ids: &[Pin]) -> Vec<Found> {
        match self.source.read_each(ids) {
            Ok(found) => found,
            // One at a time, so that each has the error that is its own.
            Err(_) => ids.iter().map(|id| self.source.read(id)).collect(),
        }
    }
    pub fn length(&self, id: &Pin) -> Result<Option<usize>, Error> {
        match self.known.get(id) {
            Some(body) => Ok(Some(body.len())),
            None => self.source.length(id),
        }
    }
    /// As [`Source::lists`].
    #[cfg(feature = "compute")]
    pub fn lists(&self, ids: &[Pin]) -> Result<bool, Error> {
        self.source.lists(ids)
    }
    pub fn size(&self) -> (usize, usize) {
        self.source.size()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pin;

    /// One object, and the name of a damaged one.
    #[cfg(all(feature = "compute", feature = "sqlite"))]
    struct Two(Vec<u8>, Pin);
    #[cfg(all(feature = "compute", feature = "sqlite"))]
    impl Source for Two {
        fn length(&self, id: &Pin) -> Result<Option<usize>, Error> {
            Ok(self.read(id)?.map(|body| body.len()))
        }
        fn read(&self, id: &Pin) -> Result<Option<Vec<u8>>, Error> {
            match *id == self.1 {
                true => Err(Error::Damaged),
                false => Ok((*id == pin(&self.0)).then(|| self.0.clone())),
            }
        }
        fn size(&self) -> (usize, usize) {
            (2, 0)
        }
        fn hold_directories(&self, _: Option<usize>) {}
    }
    struct Asked(std::sync::Mutex<Vec<Option<usize>>>);
    impl Source for Arc<Asked> {
        fn length(&self, _: &Pin) -> Result<Option<usize>, Error> {
            Ok(None)
        }
        fn read(&self, _: &Pin) -> Result<Option<Vec<u8>>, Error> {
            Ok(None)
        }
        fn size(&self) -> (usize, usize) {
            (0, 0)
        }
        fn hold_directories(&self, room: Option<usize>) {
            self.0.lock().unwrap().push(room);
        }
    }
    /// The directories get their part of the limit of the store, and all if it has none.
    #[cfg(feature = "sqlite")]
    #[test]
    fn a_limit_of_the_store_counts_for_directories_too() {
        let asked = Arc::new(Asked(std::sync::Mutex::new(vec![])));
        let mut store = crate::ordered2::Store::new();
        store.hold_at_most(1);
        store.read_from(Outside::new(asked.clone()));
        for most in [8_000, 0, usize::MAX] {
            store.hold_at_most(most);
        }
        let told = asked.0.lock().unwrap();
        assert_eq!(*told, [Some(0), Some(1_000), Some(0), None]);
    }
    /// A store aside tells what is there, what is not and what is damaged like the one
    /// behind it, and leaves nothing there of what it reads.
    #[cfg(all(feature = "compute", feature = "sqlite"))]
    #[test]
    fn a_store_aside_reads_the_same_and_keeps_it_to_itself() {
        use crate::ordered2::store::{Objects, Store};
        let (body, damaged, absent) = (vec![7; 100], pin(b"damaged"), pin(b"absent"));
        let there = pin(&body);
        let mut store = Store::new();
        store.read_from(Outside::new(Two(body.clone(), damaged)));
        assert!(store.aside().is_none(), "without a limit");
        store.hold_at_most(200);
        let aside = store.aside().unwrap();
        assert!(!aside.is_full());
        assert_eq!(aside.find(&there), Ok(Some(&body[..])));
        assert_eq!(aside.find(&absent), store.find(&absent));
        assert_eq!(aside.find(&absent), Ok(None));
        assert_eq!(aside.find(&damaged), Err(Error::Damaged));
        assert_eq!(store.find(&damaged), Err(Error::Damaged));
        assert_eq!((aside.in_memory(), store.in_memory()), (100, 0));
        assert!(aside.is_full());
        // What the one behind has already is not read again.
        assert_eq!(store.find(&there), Ok(Some(&body[..])));
        let again = store.aside().unwrap();
        assert_eq!(again.find(&there), Ok(Some(&body[..])));
        assert_eq!((again.in_memory(), store.in_memory()), (0, 100));
    }
    /// Threads that read the same objects at once get the same ones, and what
    /// was borrowed first stays where it is.
    #[test]
    fn what_is_known_stays_in_its_place() {
        let known = Known::default();
        let bodies: Vec<Vec<u8>> = (0..2000u32).map(|n| n.to_le_bytes().to_vec()).collect();
        let first = known.keep(&pin(&bodies[0]), bodies[0].clone());
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for body in &bodies {
                        assert_eq!(known.keep(&pin(body), body.clone()), body);
                    }
                });
            }
        });
        for body in &bodies {
            assert_eq!(known.get(&pin(body)), Some(&body[..]));
        }
        assert_eq!(known.get(&pin(b"never kept")), None);
        assert!(std::ptr::eq(first, known.get(&pin(&bodies[0])).unwrap()));
        assert_eq!(first, bodies[0]);
    }
}
