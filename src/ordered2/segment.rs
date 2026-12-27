//! Immutable files of content-addressed objects.
use super::wire::{Reader, Writer, PIN, WORD};
use crate::snapshot::{pin, Error, Pin};
use std::{
    io::{self, Write},
    sync::{
        atomic::{AtomicU64, Ordering},
        OnceLock,
    },
};

const MAGIC: &[u8; 8] = b"KTSEG003";
/// Magic, object count, total length and one reserved word.
const HEADER: usize = MAGIC.len() + 3 * WORD;
/// Digest, offset and length.
const ENTRY: usize = PIN + 2 * WORD;
/// Probes guided by the digest value before plain bisection takes over.
const INTERPOLATIONS: usize = 8;

/// When the object bodies of a segment are hashed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verify {
    /// Hash every body before the segment is admitted.
    Now,
    /// Admit the directory only, then hash each body on every read.
    OnRead,
}
/// Position of one object inside a segment.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Entry {
    pub pin: Pin,
    pub offset: usize,
    pub len: usize,
}
impl Entry {
    fn read(r: &mut Reader<'_>) -> Result<Self, Error> {
        Ok(Self {
            pin: r.pin()?,
            offset: r.size()?,
            len: r.size()?,
        })
    }
    pub fn body<'a>(&self, segment: &'a [u8]) -> &'a [u8] {
        &segment[self.offset..self.offset + self.len]
    }
}
/// A sealed set of objects. The pin covers the directory, which names the
/// digest, position and length of every body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pin: Pin,
    bytes: Vec<u8>,
}
impl Segment {
    /// Identity to retain independently of the bytes.
    pub fn pin(&self) -> Pin {
        self.pin
    }
    /// The complete immutable file contents.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub(crate) fn from_parts(pin: Pin, bytes: Vec<u8>) -> Self {
        Self { pin, bytes }
    }
    pub(crate) fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
    /// Lay out objects in the given order.
    pub(crate) fn seal(objects: Vec<(Pin, Vec<u8>)>) -> Self {
        let sizes: Vec<_> = objects.iter().map(|(id, body)| (*id, body.len())).collect();
        let (mut bytes, total) = directory(&sizes);
        let id = pin(&bytes);
        bytes.reserve_exact(total - bytes.len());
        for (_, body) in objects {
            append(&mut bytes, &body).expect("memory accepts every write");
        }
        Self { pin: id, bytes }
    }
}
/// The prefix of a segment whose bodies follow in the given order, with the
/// total length of the finished segment. The directory is sorted by digest.
/// Keeping bodies in reading order puts related objects on the same pages.
pub(crate) fn directory(objects: &[(Pin, usize)]) -> (Vec<u8>, usize) {
    let mut end = HEADER + ENTRY * objects.len();
    let mut entries: Vec<_> = objects
        .iter()
        .map(|(pin, len)| {
            let offset = end;
            end += len.next_multiple_of(WORD);
            (*pin, offset, *len)
        })
        .collect();
    entries.sort_unstable();
    let mut w = Writer::new();
    w.raw(MAGIC);
    w.u64(entries.len() as u64);
    w.u64(end as u64);
    w.u64(0);
    for (pin, offset, len) in entries {
        w.raw(&pin);
        w.u64(offset as u64);
        w.u64(len as u64);
    }
    (w.finish(), end)
}
/// Write one body and its zero padding.
pub(crate) fn append(out: &mut impl Write, body: &[u8]) -> io::Result<()> {
    out.write_all(body)?;
    out.write_all(&[0; WORD][..body.len().next_multiple_of(WORD) - body.len()])
}
/// Check a segment against its pin and return its directory. Bodies must
/// fill the segment exactly, without gaps or overlaps.
pub(crate) fn open(bytes: &[u8], expected: Pin, verify: Verify) -> Result<Vec<Entry>, Error> {
    let mut r = Reader::new(bytes);
    let (count, start) = header(&mut r, bytes.len())?;
    if pin(&bytes[..start]) != expected {
        return Err(Error::Stale);
    }
    let mut entries: Vec<Entry> = Vec::with_capacity(count);
    for _ in 0..count {
        let entry = Entry::read(&mut r)?;
        if entries.last().is_some_and(|e| e.pin >= entry.pin) {
            return Err(Error::Invalid);
        }
        entries.push(entry);
    }
    let mut placed: Vec<_> = entries.iter().map(|e| (e.offset, e.len)).collect();
    placed.sort_unstable();
    let mut next = start;
    for (offset, len) in placed {
        let end = offset.checked_add(len).ok_or(Error::Invalid)?;
        let padded = end.checked_next_multiple_of(WORD).ok_or(Error::Invalid)?;
        let padding = bytes.get(end..padded).ok_or(Error::Invalid)?;
        if offset != next || padding.iter().any(|b| *b != 0) {
            return Err(Error::Invalid);
        }
        next = padded;
    }
    if next != bytes.len() {
        return Err(Error::Invalid);
    }
    if verify == Verify::Now && entries.iter().any(|e| pin(e.body(bytes)) != e.pin) {
        return Err(Error::Stale);
    }
    Ok(entries)
}
/// Object count and the position of the first body.
fn header(r: &mut Reader<'_>, size: usize) -> Result<(usize, usize), Error> {
    if r.raw(MAGIC.len()).ok() != Some(MAGIC) {
        return Err(Error::Unsupported);
    }
    let (count, total, reserved) = (r.size()?, r.size()?, r.u64()?);
    let start = count
        .checked_mul(ENTRY)
        .and_then(|n| n.checked_add(HEADER))
        .filter(|n| *n <= size)
        .ok_or(Error::Invalid)?;
    (total == size && reserved == 0)
        .then_some((count, start))
        .ok_or(Error::Invalid)
}
/// Bytes that a mounted segment reads from, such as a memory mapping.
type Backing<'b> = Box<dyn AsRef<[u8]> + Send + Sync + 'b>;

/// A large segment read in place. Opening it reads only its header.
///
/// Every body is hashed on first use and compared with the digest its reader
/// asked for. A damaged directory can hide an object but never substitute one.
pub(crate) struct Mounted<'b> {
    backing: Backing<'b>,
    count: usize,
    /// Digest of the directory, once somebody has asked.
    pin: OnceLock<Pin>,
    /// One bit per object whose body has been hashed.
    checked: Vec<AtomicU64>,
}
impl<'b> Mounted<'b> {
    pub fn open(backing: Backing<'b>) -> Result<Self, Error> {
        let bytes = (*backing).as_ref();
        let (count, _) = header(&mut Reader::new(bytes), bytes.len())?;
        let words = count.div_ceil(u64::BITS as usize);
        Ok(Self {
            backing,
            count,
            pin: OnceLock::new(),
            checked: std::iter::repeat_with(AtomicU64::default)
                .take(words)
                .collect(),
        })
    }
    fn bytes(&self) -> &[u8] {
        (*self.backing).as_ref()
    }
    /// Whether these bytes are the segment of this pin. The first call reads the
    /// whole directory.
    pub fn is(&self, expected: &Pin) -> bool {
        let directory = || pin(&self.bytes()[..HEADER + ENTRY * self.count]);
        self.pin.get_or_init(directory) == expected
    }
    pub fn len(&self) -> usize {
        self.count
    }
    pub fn size(&self) -> usize {
        self.bytes().len()
    }
    fn entry(&self, i: usize) -> Result<Entry, Error> {
        Entry::read(&mut Reader::new(&self.bytes()[HEADER + ENTRY * i..]))
    }
    /// Digests are uniform, so interpolation finds one in very few probes.
    /// A directory that defeats it falls back to bisection.
    pub fn find(&self, id: &Pin) -> Option<(usize, Entry)> {
        let wanted = prefix(id);
        let (mut lo, mut hi) = (0, self.count);
        let (mut low, mut high) = (0, u64::MAX);
        let mut probes = 0;
        while lo < hi {
            let share = match probes < INTERPOLATIONS {
                true => wanted.saturating_sub(low) as f64 / high.saturating_sub(low).max(1) as f64,
                false => 0.5,
            };
            probes += 1;
            let at = (lo + (share * (hi - lo) as f64) as usize).min(hi - 1);
            let entry = self.entry(at).ok()?;
            match entry.pin.cmp(id) {
                std::cmp::Ordering::Equal => return Some((at, entry)),
                std::cmp::Ordering::Less => (lo, low) = (at + 1, prefix(&entry.pin)),
                std::cmp::Ordering::Greater => (hi, high) = (at, prefix(&entry.pin)),
            }
        }
        None
    }
    /// The body at a found position, hashed unless that was done before.
    pub fn body(&self, i: usize, entry: &Entry) -> Result<&[u8], Error> {
        let end = entry.offset.checked_add(entry.len).ok_or(Error::Invalid)?;
        let body = self.bytes().get(entry.offset..end).ok_or(Error::Invalid)?;
        let (word, bit) = (i / u64::BITS as usize, 1 << (i % u64::BITS as usize));
        if self.checked[word].load(Ordering::Relaxed) & bit == 0 {
            if pin(body) != entry.pin {
                return Err(Error::Stale);
            }
            self.checked[word].fetch_or(bit, Ordering::Relaxed);
        }
        Ok(body)
    }
}
fn prefix(id: &Pin) -> u64 {
    let (head, _) = id
        .split_first_chunk()
        .expect("a digest is longer than a word");
    u64::from_be_bytes(*head)
}
