//! Objects that stay outside of a store until somebody asks for them.
use crate::{Error, Pin};
use std::sync::{
    atomic::{AtomicUsize, Ordering::Relaxed},
    OnceLock,
};

/// Where a store reads what it does not hold.
pub(crate) trait Source: Send + Sync {
    /// The length of an object, or None if it is not found. A damaged directory can hide it.
    fn length(&self, id: &Pin) -> Result<Option<usize>, Error>;
    /// The bytes of an object, compared with its digest, or None if it is not there.
    fn read(&self, id: &Pin) -> Result<Option<Vec<u8>>, Error>;
    /// Number of objects and total bytes of all segments.
    fn size(&self) -> (usize, usize);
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
    source: Box<dyn Source>,
    known: Known,
    /// Bytes of all bodies that are known. Two readers of the same one count it twice.
    known_bytes: AtomicUsize,
}
impl Outside {
    #[cfg(feature = "sqlite")]
    pub fn new(source: impl Source + 'static) -> Self {
        Self {
            source: Box::new(source),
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
    pub fn known_bytes(&self) -> usize {
        self.known_bytes.load(Relaxed)
    }
    /// Whether the source has an object now, and can give it whole.
    pub fn has_whole(&self, id: &Pin) -> bool {
        matches!(self.source.read(id), Ok(Some(_)))
    }
    pub fn find(&self, id: &Pin) -> Result<Option<&[u8]>, Error> {
        if let Some(body) = self.known.get(id) {
            return Ok(Some(body));
        }
        let Some(body) = self.source.read(id)? else {
            return Ok(None);
        };
        self.known_bytes.fetch_add(body.len(), Relaxed);
        Ok(Some(self.known.keep(id, body)))
    }
    pub fn length(&self, id: &Pin) -> Result<Option<usize>, Error> {
        match self.known.get(id) {
            Some(body) => Ok(Some(body.len())),
            None => self.source.length(id),
        }
    }
    pub fn size(&self) -> (usize, usize) {
        self.source.size()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pin;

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
