//! An opt-in typed profile of the QLMCSR01 experimental layout.
//! Opening borrows immutable bytes, checks a caller-held digest, then verifies
//! every forward and reverse use before returning any row. No scoring policy.
use crate::ScoredRow;
use sha2::{Digest, Sha256};
use std::{error, fmt};

/// Expected SHA-256 of an entire immutable publication.
pub type Pin = [u8; 32];
/// This profile uses positive 64-bit occurrence and evidence IDs.
pub type Id = u64;
/// Profile admission error. Callers must discard partial output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Required representation or operation unsupported.
    Unsupported,
    /// Incorrect expected identity.
    Stale,
    /// Malformed directory, value or directed use.
    Invalid,
    /// A required occurrence is unavailable.
    Missing,
    /// Declared bounds exhausted.
    Limit,
    /// Unsupported query syntax.
    Syntax,
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unsupported => "this representation or operation is not supported",
            Self::Stale => "the content does not have the expected identity",
            Self::Invalid => "a record, value or use is malformed",
            Self::Missing => "something required is not there",
            Self::Limit => "a declared bound is exceeded",
            Self::Syntax => "the query syntax is not supported",
        })
    }
}
impl error::Error for Error {}
/// A single directed relationship. Position within its owner's ordered
/// list is significant, even when every field compares equal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge<'a> {
    /// Stable logical destination within this graph.
    pub target: Id,
    /// Output port of the referenced occurrence.
    pub port: u32,
    /// Relationship type.
    pub role: &'a str,
    /// Finite binary64 multiplier.
    pub weight: f64,
    /// Source record identifier in the caller's provenance domain.
    pub origin: Id,
}
/// Stable occurrence declaration. This profile supports signed integer values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Node<'a> {
    /// Positive stable occurrence ID.
    pub id: Id,
    /// Domain label.
    pub label: &'a str,
    /// Signed integer value.
    pub value: i64,
    /// Source record identifier.
    pub origin: Id,
}
/// Position-preserving use returned from a pinned snapshot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Use<'a> {
    /// Consumer or outgoing owner.
    pub source: Id,
    /// Ordinal in the unfiltered outgoing row.
    pub slot: usize,
    /// Exact relationship and referenced output.
    pub edge: Edge<'a>,
}
/// Content identity. Callers must obtain trusted expectations independently.
pub fn pin(bytes: &[u8]) -> Pin {
    Sha256::digest(bytes).into()
}
const MAGIC: &[u8] = b"QLMCSR01";
const KIND: &[u8] = b"ordered1";
const START: usize = 64;
const ITEM: usize = 48;
fn require(ok: bool) -> Result<(), Error> {
    if ok {
        Ok(())
    } else {
        Err(Error::Invalid)
    }
}
fn name(s: &str) -> Result<(), Error> {
    require(
        !s.is_empty()
            && s.len() <= 32
            && s.bytes().enumerate().all(|(i, b)| {
                b == b'_' || b.is_ascii_alphabetic() || (i > 0 && b.is_ascii_digit())
            }),
    )
}
fn put(out: &mut Vec<u8>, tag: &str, origin: Id, bits: u64) -> Result<(), Error> {
    name(tag)?;
    require(origin != 0)?;
    out.extend(tag.as_bytes());
    out.resize(out.len() + 32 - tag.len(), 0);
    out.extend(origin.to_le_bytes());
    out.extend(bits.to_le_bytes());
    Ok(())
}
fn size(n: usize, e: usize) -> Result<usize, Error> {
    let body = ITEM as u128 * (n as u128 + e as u128);
    let len = START as u128 + 12 + 20 * n as u128 + 16 * e as u128 + body;
    if body > u32::MAX as u128 || len > isize::MAX as u128 {
        return Err(Error::Limit);
    }
    Ok(len as usize)
}
/// Encode sorted nodes and their ordered slots deterministically. The caller
/// provides an exact parent identity or all zeroes for the initial root.
pub fn encode(
    rows: &[(Node<'_>, &[Edge<'_>])],
    parent: Pin,
    limit: usize,
) -> Result<Vec<u8>, Error> {
    let n = rows.len();
    let e = rows.iter().try_fold(0usize, |acc, r| {
        acc.checked_add(r.1.len()).ok_or(Error::Limit)
    })?;
    let bytes = size(n, e)?;
    if bytes > limit {
        return Err(Error::Limit);
    }
    let mut out = Vec::with_capacity(bytes);
    out.extend(MAGIC);
    for x in [n, e, 40, (n + e) * ITEM] {
        out.extend((x as u32).to_le_bytes());
    }
    out.extend(KIND);
    out.extend(parent);
    let mut last = 0;
    for (node, _) in rows {
        require(node.id > last)?;
        last = node.id;
        out.extend(last.to_le_bytes());
    }
    for body in [true, false] {
        let mut end = 0;
        out.extend(0u32.to_le_bytes());
        for (_, uses) in rows {
            end += if body {
                ITEM * (1 + uses.len())
            } else {
                uses.len()
            };
            out.extend((end as u32).to_le_bytes());
        }
    }
    let rev = out.len();
    out.resize(rev + 4 * (n + 1), 0);
    let mut links = Vec::with_capacity(e);
    for (i, (_, uses)) in rows.iter().enumerate() {
        for (j, u) in uses.iter().enumerate() {
            let k = rows
                .binary_search_by_key(&u.target, |x| x.0.id)
                .map_err(|_| Error::Missing)?;
            out.extend((k as u32).to_le_bytes());
            out.extend(u.port.to_le_bytes());
            links.push((k as u32, i as u32, j as u32));
        }
    }
    links.sort_unstable();
    let mut pos = 0;
    for (k, i, j) in links {
        while pos < k as usize {
            pos += 1;
            let count = ((out.len() - rev - 4 * (n + 1) - 8 * e) / 8) as u32;
            out[rev + 4 * pos..rev + 4 * pos + 4].copy_from_slice(&count.to_le_bytes());
        }
        out.extend(i.to_le_bytes());
        out.extend(j.to_le_bytes());
    }
    for i in pos + 1..=n {
        out[rev + 4 * i..rev + 4 * i + 4].copy_from_slice(&(e as u32).to_le_bytes())
    }
    for (node, uses) in rows {
        put(&mut out, node.label, node.origin, node.value as u64)?;
        for u in *uses {
            require(u.weight.is_finite())?;
            put(&mut out, u.role, u.origin, u.weight.to_bits())?;
        }
    }
    Ok(out)
}
fn word(b: &[u8], i: usize) -> usize {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as usize
}
fn long(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}
fn field(b: &[u8]) -> Result<&str, Error> {
    let tag = std::str::from_utf8(&b[..32])
        .map_err(|_| Error::Invalid)?
        .trim_end_matches('\0');
    name(tag)?;
    require(long(b, 32) > 0)?;
    Ok(tag)
}
/// A validated, allocation-free read view. The backing bytes must stay immutable.
#[derive(Clone, Copy)]
pub struct Snapshot<'a> {
    bytes: &'a [u8],
    n: usize,
    e: usize,
    offsets: usize,
    forward: usize,
    root: Pin,
}
impl<'a> Snapshot<'a> {
    /// Verify the complete publication and inverse index under an explicit byte cap.
    pub fn open(bytes: &'a [u8], root: Pin, limit: usize) -> Result<Self, Error> {
        if bytes.len() > limit {
            return Err(Error::Limit);
        }
        if pin(bytes) != root {
            return Err(Error::Stale);
        }
        Self::admit(bytes, root)
    }
    /// Compute the root of observed bytes and verify their complete structure,
    /// hashing once. The root is a content identity. It is not evidence that
    /// these are the bytes a caller expected. Use [`Snapshot::open`] for that.
    pub fn identify(bytes: &'a [u8], limit: usize) -> Result<Self, Error> {
        if bytes.len() > limit {
            return Err(Error::Limit);
        }
        Self::admit(bytes, pin(bytes))
    }
    /// Structural admission. The caller has just derived or matched `root`
    /// from this same immutable borrow.
    fn admit(bytes: &'a [u8], root: Pin) -> Result<Self, Error> {
        require(bytes.len() >= START)?;
        if &bytes[..8] != MAGIC || word(bytes, 16) != 40 || &bytes[24..32] != KIND {
            return Err(Error::Unsupported);
        }
        let (n, e) = (word(bytes, 8), word(bytes, 12));
        require(size(n, e)? == bytes.len() && word(bytes, 20) == ITEM * (n + e))?;
        let offsets = START + n * 8;
        let s = Self {
            bytes,
            n,
            e,
            offsets,
            forward: offsets + 12 * (n + 1),
            root,
        };
        for (k, end) in [ITEM * (n + e), e, e].into_iter().enumerate() {
            require(s.off(k, 0) == 0 && s.off(k, n) == end)?;
            for i in 0..n {
                require(s.off(k, i) <= s.off(k, i + 1))?
            }
        }
        for i in 0..n {
            require(s.id(i) > 0 && (i == 0 || s.id(i - 1) < s.id(i)))?;
            let width = s.off(1, i + 1) - s.off(1, i);
            require(s.off(0, i + 1) - s.off(0, i) == (width + 1) * ITEM)?;
            field(s.item(i, 0))?;
            for slot in 0..width {
                require(word(bytes, s.pos(i, slot)) < n)?;
                let b = s.item(i, slot + 1);
                field(b)?;
                require(f64::from_bits(long(b, 40)).is_finite())?;
            }
            let mut last = None;
            for (src, slot) in s.inverse(i) {
                require(
                    src < n
                        && slot < s.off(1, src + 1) - s.off(1, src)
                        && word(bytes, s.pos(src, slot)) == i,
                )?;
                require(last.is_none_or(|prev| prev < (src, slot)))?;
                last = Some((src, slot));
            }
        }
        Ok(s)
    }
    fn id(&self, i: usize) -> Id {
        long(self.bytes, START + 8 * i)
    }
    fn off(&self, k: usize, i: usize) -> usize {
        word(self.bytes, self.offsets + 4 * (k * (self.n + 1) + i))
    }
    fn pos(&self, i: usize, j: usize) -> usize {
        self.forward + 8 * (self.off(1, i) + j)
    }
    fn item(&self, i: usize, j: usize) -> &'a [u8] {
        let p = self.forward + 16 * self.e + self.off(0, i) + ITEM * j;
        &self.bytes[p..p + ITEM]
    }
    fn inverse(&self, i: usize) -> impl Iterator<Item = (usize, usize)> + '_ {
        (self.off(2, i)..self.off(2, i + 1)).map(move |k| {
            let p = self.forward + 8 * (self.e + k);
            (word(self.bytes, p), word(self.bytes, p + 4))
        })
    }
    fn find(&self, id: Id) -> Result<usize, Error> {
        let (mut lo, mut hi) = (0, self.n);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.id(mid) < id {
                lo = mid + 1
            } else {
                hi = mid
            }
        }
        if lo < self.n && self.id(lo) == id {
            Ok(lo)
        } else {
            Err(Error::Missing)
        }
    }
    fn node(&self, i: usize) -> Node<'a> {
        let b = self.item(i, 0);
        Node {
            id: self.id(i),
            label: field(b).unwrap(),
            origin: long(b, 32),
            value: long(b, 40) as i64,
        }
    }
    fn link(&self, i: usize, j: usize) -> Use<'a> {
        let b = self.item(i, j + 1);
        let p = self.pos(i, j);
        Use {
            source: self.id(i),
            slot: j,
            edge: Edge {
                target: self.id(word(self.bytes, p)),
                port: word(self.bytes, p + 4) as u32,
                role: field(b).unwrap(),
                origin: long(b, 32),
                weight: f64::from_bits(long(b, 40)),
            },
        }
    }
    /// Create a complete child by changing one outgoing slot. Preserve all
    /// other uses, ports and origins. The limit caps the complete child bytes.
    pub fn repoint(
        &self,
        source: Id,
        slot: usize,
        target: Id,
        limit: usize,
    ) -> Result<Vec<u8>, Error> {
        if self.bytes.len() > limit {
            return Err(Error::Limit);
        }
        self.get(source)?;
        self.get(target)?;
        let mut rows = vec![];
        for n in self.nodes() {
            let mut edges: Vec<_> = self.row(n.id)?.uses().map(|u| u.edge).collect();
            if n.id == source {
                let edge = edges.get_mut(slot).ok_or(Error::Missing)?;
                require(edge.target != target)?;
                edge.target = target;
            }
            rows.push((n, edges));
        }
        let pairs: Vec<_> = rows.iter().map(|(n, e)| (*n, e.as_slice())).collect();
        encode(&pairs, self.root(), limit)
    }
    /// Revision identity to pair with every retained reference.
    pub fn root(&self) -> Pin {
        self.root
    }
    /// Required predecessor, all zeroes at genesis.
    pub fn parent(&self) -> Pin {
        self.bytes[32..64].try_into().unwrap()
    }
    /// Count of occurrences and ordered relationships.
    pub fn counts(&self) -> (usize, usize) {
        (self.n, self.e)
    }
    /// Immutable declaration by stable ID.
    pub fn get(&self, id: Id) -> Result<Node<'a>, Error> {
        Ok(self.node(self.find(id)?))
    }
    /// Iterate declarations in ascending ID order.
    pub fn nodes(&self) -> impl Iterator<Item = Node<'a>> + '_ {
        (0..self.n).map(|i| self.node(i))
    }
    /// All outgoing uses in original slot order.
    pub fn row(&self, id: Id) -> Result<Row<'a>, Error> {
        Ok(Row {
            view: *self,
            owner: self.find(id)?,
        })
    }
    /// Inverse uses in owner and slot order.
    pub fn incoming(&self, id: Id) -> Result<impl Iterator<Item = Use<'a>> + '_, Error> {
        Ok(self.inverse(self.find(id)?).map(|(i, j)| self.link(i, j)))
    }
}
/// A row borrowing its publication. A single slot is decoded on demand.
pub struct Row<'a> {
    view: Snapshot<'a>,
    owner: usize,
}
impl<'a> Row<'a> {
    /// Iterate original directed uses, including parallel occurrences.
    pub fn uses(&self) -> impl Iterator<Item = Use<'a>> + '_ {
        let owner = self.owner;
        (0..self.view.off(1, owner + 1) - self.view.off(1, owner))
            .map(move |slot| self.view.link(owner, slot))
    }
}
impl<'s> ScoredRow<Use<'s>> for Row<'s> {
    fn scored<'a>(&'a self) -> impl Iterator<Item = (Use<'s>, f64)> + 'a
    where
        Use<'s>: 'a,
    {
        self.uses().map(|u| (u, u.edge.weight))
    }
}
