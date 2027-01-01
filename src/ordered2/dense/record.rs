//! Declarations and uses as columns: those with one label together, and each property
//! that all of them have as a column.
use super::column::{In, Out};
use crate::{ordered2::wire::Reader, Error};
use std::collections::{BTreeMap, HashMap};

/// Entries of one block. A block ends with the chunk that reaches the lower number.
pub(super) const ENOUGH: usize = 128;
pub(super) const MOST: usize = 2 * ENOUGH;
/// Identity, target, weight and port.
const HEAD: usize = 4;
/// Marks a property that every record of a label has.
const COMMON: u8 = 128;
/// The fewest bytes of a property: a name of one letter, its length, a type and a value.
const PROPERTY: usize = 4;

/// Types of a value, as in a declaration.
mod kind {
    pub const BOOL: u8 = 0;
    pub const INT: u8 = 1;
    pub const FLOAT: u8 = 3;
    pub const TEXT: u8 = 4;
    pub const BYTES: u8 = 5;
    pub const RESOURCE: u8 = 6;
}
const RESOURCE: usize = 40;

type Property<'a> = (&'a [u8], u8);
/// One entry of a map, taken apart. `key` is its occurrence or owner.
pub(super) struct Parts<'a> {
    key: u64,
    head: [u64; HEAD],
    origin: u64,
    label: &'a [u8],
    properties: Vec<(Property<'a>, &'a [u8])>,
}
fn name<'a>(r: &mut Reader<'a>) -> Result<&'a [u8], Error> {
    let len = r.byte()?;
    r.raw(len.into())
}
impl<'a> Parts<'a> {
    pub fn of(key: u64, bytes: &'a [u8], is_use: bool) -> Result<Self, Error> {
        let mut r = Reader::new(bytes);
        let head = match is_use {
            true => [r.u64()?, r.u64()?, r.u64()?, r.u32()?.into()],
            false => [0; HEAD],
        };
        let (origin, label) = (r.u64()?, name(&mut r)?);
        let mut properties = vec![];
        while !r.is_empty() {
            let property = (name(&mut r)?, r.byte()?);
            let value = match property.1 {
                kind::BOOL => r.raw(1)?,
                kind::INT..=kind::FLOAT => r.raw(8)?,
                kind::TEXT | kind::BYTES => r.blob()?,
                kind::RESOURCE => r.raw(RESOURCE)?,
                _ => return Err(Error::Unsupported),
            };
            properties.push((property, value));
        }
        Ok(Self {
            key,
            head,
            origin,
            label,
            properties,
        })
    }
}
fn is_number(kind: u8) -> bool {
    kind <= kind::FLOAT
}
fn number(kind: u8, value: &[u8]) -> u64 {
    let mut word = [0; 8];
    word[..value.len()].copy_from_slice(value);
    let word = u64::from_le_bytes(word);
    match kind {
        // Small numbers of either sign are short then.
        kind::INT => word.rotate_left(1) ^ (((word as i64) >> 63) as u64 & !1),
        _ => word,
    }
}
fn put_number(out: &mut Vec<u8>, kind: u8, value: u64) {
    match kind {
        kind::BOOL => out.push(value as u8),
        kind::INT => {
            let sign = (value & 1).wrapping_neg();
            out.extend(((value ^ (sign & !1)).rotate_right(1)).to_le_bytes());
        }
        _ => out.extend(value.to_le_bytes()),
    }
}
fn put_values(out: &mut Out, kind: u8, values: &[&[u8]]) {
    if is_number(kind) {
        let numbers: Vec<_> = values.iter().map(|v| number(kind, v)).collect();
        return out.numbers(&numbers, &[]);
    }
    if kind != kind::RESOURCE {
        let sizes: Vec<_> = values.iter().map(|v| v.len() as u64).collect();
        out.numbers(&sizes, &[]);
    }
    values.iter().for_each(|v| out.raw(v));
}
/// Write entries of one map. There is at least one, and at most [`MOST`].
pub(super) fn put(out: &mut Out, records: &[Parts<'_>], is_use: bool) {
    let mut names: Vec<&[u8]> = vec![];
    let mut places = HashMap::new();
    for record in records {
        let used = record.properties.iter().map(|p| p.0 .0);
        for name in std::iter::once(record.label).chain(used) {
            places.entry(name).or_insert_with(|| {
                names.push(name);
                names.len() as u64 - 1
            });
        }
    }
    out.var(names.len() as u64);
    for name in &names {
        out.byte(name.len() as u8);
        out.raw(name);
    }
    let labels: Vec<_> = records.iter().map(|r| places[r.label]).collect();
    out.numbers(&labels, &[]);
    let mut groups: BTreeMap<u64, Vec<&Parts<'_>>> = BTreeMap::new();
    for (record, label) in records.iter().zip(&labels) {
        groups.entry(*label).or_default().push(record);
    }
    for group in groups.values() {
        put_group(out, group, &places, is_use);
    }
}
fn put_group(out: &mut Out, group: &[&Parts<'_>], places: &HashMap<&[u8], u64>, is_use: bool) {
    let column = |f: &dyn Fn(&Parts<'_>) -> u64| group.iter().map(|r| f(r)).collect::<Vec<_>>();
    let keys = column(&|r| r.key);
    out.numbers(&column(&|r| r.origin), &[&keys]);
    if is_use {
        let targets = column(&|r| r.head[1]);
        out.numbers(&targets, &[&keys]);
        out.numbers(&column(&|r| r.head[0]), &[&keys, &targets]);
        out.numbers(&column(&|r| r.head[2]), &[]);
        out.numbers(&column(&|r| r.head[3]), &[]);
    }
    // In the order of names, which is that of every declaration.
    let mut columns: BTreeMap<Property<'_>, Vec<&[u8]>> = BTreeMap::new();
    for (property, value) in group.iter().flat_map(|r| &r.properties) {
        columns.entry(*property).or_default().push(value);
    }
    out.var(columns.len() as u64);
    let mut rare = HashMap::new();
    for ((name, kind), values) in &columns {
        out.var(places[name]);
        if values.len() == group.len() {
            out.byte(kind | COMMON);
        } else {
            out.byte(*kind);
            rare.insert((*name, *kind), rare.len() as u64);
        }
    }
    for ((_, kind), values) in &columns {
        if values.len() == group.len() {
            put_values(out, *kind, values);
        }
    }
    if rare.is_empty() {
        return;
    }
    let (mut counts, mut which, mut numbers) = (vec![], vec![], vec![]);
    let mut others: Vec<&[u8]> = vec![];
    for record in group {
        let before = which.len();
        for (property, value) in &record.properties {
            if let Some(place) = rare.get(property) {
                which.push(*place);
                match is_number(property.1) {
                    true => numbers.push(number(property.1, value)),
                    false => others.push(value),
                }
            }
        }
        counts.push((which.len() - before) as u64);
    }
    out.numbers(&counts, &[]);
    out.numbers(&which, &[]);
    out.numbers(&numbers, &[]);
    let sizes: Vec<_> = others.iter().map(|v| v.len() as u64).collect();
    out.numbers(&sizes, &[]);
    others.iter().for_each(|v| out.raw(v));
}

/// Values of one column, given out in order.
enum Values<'a> {
    Numbers(Vec<u64>),
    Slices(Vec<&'a [u8]>),
}
fn slices<'a>(r: &mut In<'a>, sizes: Vec<u64>) -> Result<Vec<&'a [u8]>, Error> {
    let size = |n| usize::try_from(n).map_err(|_| Error::Invalid);
    sizes.into_iter().map(|n| r.raw(size(n)?)).collect()
}
fn values<'a>(r: &mut In<'a>, kind: u8, len: usize) -> Result<Values<'a>, Error> {
    Ok(match kind {
        ..=kind::FLOAT => Values::Numbers(r.numbers(len, &[])?),
        kind::RESOURCE => Values::Slices(slices(r, vec![RESOURCE as u64; len])?),
        kind::TEXT | kind::BYTES => {
            let sizes = r.numbers(len, &[])?;
            Values::Slices(slices(r, sizes)?)
        }
        _ => return Err(Error::Invalid),
    })
}
fn put_slice(out: &mut Vec<u8>, kind: u8, value: &[u8]) {
    if kind != kind::RESOURCE {
        out.extend((value.len() as u64).to_le_bytes());
    }
    out.extend_from_slice(value);
}
struct Column<'a> {
    name: &'a [u8],
    kind: u8,
    /// None if only some records have it.
    common: Option<Values<'a>>,
}
/// Take so many properties with this name from what the values may still have.
fn take(left: &mut usize, count: usize, name: &[u8]) -> Result<(), Error> {
    // The name, its length, a type and a value of one byte.
    let size = count.checked_mul(name.len() + 3).ok_or(Error::Invalid)?;
    *left = left.checked_sub(size).ok_or(Error::Invalid)?;
    Ok(())
}
/// What is behind one label, with a place in each list for whoever reads it in order.
struct Group<'a> {
    label: &'a [u8],
    origins: Vec<u64>,
    /// Identities, targets, weights and ports. Empty for declarations.
    heads: [Vec<u64>; HEAD],
    columns: Vec<Column<'a>>,
    counts: Vec<u64>,
    /// Places in `columns`.
    which: Vec<usize>,
    numbers: Vec<u64>,
    others: Vec<&'a [u8]>,
    /// The next record, and the next of the last three lists.
    at: [usize; 4],
}
impl<'a> Group<'a> {
    fn read(
        r: &mut In<'a>,
        names: &[&'a [u8]],
        (label, keys): (&'a [u8], &[u64]),
        (is_use, room, left): (bool, usize, &mut usize),
    ) -> Result<Self, Error> {
        let len = keys.len();
        let origins = r.numbers(len, &[keys])?;
        let heads = if is_use {
            let targets = r.numbers(len, &[keys])?;
            let ids = r.numbers(len, &[keys, &targets])?;
            [ids, targets, r.numbers(len, &[])?, r.numbers(len, &[])?]
        } else {
            Default::default()
        };
        let count = r.limited(room / PROPERTY)?;
        let mut listed = Vec::with_capacity(count);
        for _ in 0..count {
            let name = names.get(r.limited(names.len())?).ok_or(Error::Invalid)?;
            let kind = r.byte()?;
            if kind & !COMMON > kind::RESOURCE {
                return Err(Error::Invalid);
            }
            listed.push((*name, kind));
        }
        let mut columns = Vec::with_capacity(count);
        for (name, kind) in listed {
            if kind & COMMON != 0 {
                take(left, len, name)?;
            }
            let common = (kind & COMMON != 0).then(|| values(r, kind & !COMMON, len));
            columns.push(Column {
                name,
                kind: kind & !COMMON,
                common: common.transpose()?,
            });
        }
        let rare: Vec<_> = (0..count)
            .filter(|i| columns[*i].common.is_none())
            .collect();
        let mut group = Self {
            label,
            origins,
            heads,
            columns,
            counts: vec![],
            which: vec![],
            numbers: vec![],
            others: vec![],
            at: [0; 4],
        };
        if !rare.is_empty() {
            group.counts = r.numbers(len, &[])?;
            if group.counts.iter().any(|n| *n > rare.len() as u64) {
                return Err(Error::Invalid);
            }
            let all = group.counts.iter().try_fold(0u64, |n, c| n.checked_add(*c));
            let all = all.and_then(|n| usize::try_from(n).ok());
            let all = all
                .filter(|n| *n <= *left / (PROPERTY - 1))
                .ok_or(Error::Invalid)?;
            for place in r.numbers(all, &[])? {
                let place = usize::try_from(place).ok().and_then(|i| rare.get(i));
                let place = *place.ok_or(Error::Invalid)?;
                take(left, 1, group.columns[place].name)?;
                group.which.push(place);
            }
            let is_number = |i: &&usize| is_number(group.columns[**i].kind);
            let numbers = group.which.iter().filter(is_number).count();
            group.numbers = r.numbers(numbers, &[])?;
            let sizes = r.numbers(all - numbers, &[])?;
            group.others = slices(r, sizes)?;
            let kinds = group.which.iter().map(|i| group.columns[*i].kind);
            let others = kinds.filter(|kind| !self::is_number(*kind));
            let is_whole =
                |(kind, value): (u8, &&[u8])| kind != kind::RESOURCE || value.len() == RESOURCE;
            if !others.zip(&group.others).all(is_whole) {
                return Err(Error::Invalid);
            }
        }
        Ok(group)
    }
    /// Append the bytes of the next record.
    fn next(&mut self, out: &mut Vec<u8>) -> Result<(), Error> {
        let i = self.at[0];
        self.at[0] += 1;
        let [ids, targets, weights, ports] = &self.heads;
        if let Some(port) = ports.get(i) {
            for column in [ids, targets, weights] {
                out.extend(column[i].to_le_bytes());
            }
            let port = u32::try_from(*port).map_err(|_| Error::Invalid)?;
            out.extend(port.to_le_bytes());
        }
        out.extend(self.origins[i].to_le_bytes());
        out.push(self.label.len() as u8);
        out.extend_from_slice(self.label);
        let mut left = self.counts.get(i).copied().unwrap_or(0);
        for (place, column) in self.columns.iter().enumerate() {
            let is_here = left > 0 && self.which.get(self.at[1]) == Some(&place);
            if column.common.is_none() && !is_here {
                continue;
            }
            out.push(column.name.len() as u8);
            out.extend_from_slice(column.name);
            out.push(column.kind);
            match &column.common {
                Some(Values::Numbers(values)) => put_number(out, column.kind, values[i]),
                Some(Values::Slices(values)) => put_slice(out, column.kind, values[i]),
                None => {
                    left -= 1;
                    self.at[1] += 1;
                    if is_number(column.kind) {
                        let value = self.numbers.get(self.at[2]).ok_or(Error::Invalid)?;
                        self.at[2] += 1;
                        put_number(out, column.kind, *value);
                    } else {
                        let value = self.others.get(self.at[3]).ok_or(Error::Invalid)?;
                        self.at[3] += 1;
                        put_slice(out, column.kind, value);
                    }
                }
            }
        }
        // Some were listed out of order, or for a column that is not there.
        (left == 0).then_some(()).ok_or(Error::Invalid)
    }
}
/// Reads entries in the order in which they were written.
pub(super) struct Records<'a> {
    groups: Vec<Group<'a>>,
    /// Which group each entry is in.
    order: Vec<usize>,
    at: usize,
}
impl<'a> Records<'a> {
    /// `room` is the size of all chunks of the block, which limits what can be in them.
    pub fn read(r: &mut In<'a>, keys: &[u64], is_use: bool, room: usize) -> Result<Self, Error> {
        let count = r.limited(room)?;
        let mut names = vec![];
        for _ in 0..count {
            let len = r.byte()?;
            names.push(r.raw(len.into())?);
        }
        let labels = r.numbers(keys.len(), &[])?;
        let mut members: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
        for (label, key) in labels.iter().zip(keys) {
            members.entry(*label).or_default().push(*key);
        }
        let mut groups = Vec::with_capacity(members.len());
        let (mut places, mut left) = (HashMap::new(), room);
        for (label, keys) in &members {
            let name = usize::try_from(*label).ok().and_then(|i| names.get(i));
            let name = *name.ok_or(Error::Invalid)?;
            places.insert(*label, groups.len());
            groups.push(Group::read(
                r,
                &names,
                (name, keys),
                (is_use, room, &mut left),
            )?);
        }
        let order = labels.iter().map(|label| places[label]).collect();
        Ok(Self {
            groups,
            order,
            at: 0,
        })
    }
    pub fn next(&mut self, out: &mut Vec<u8>) -> Result<(), Error> {
        let group = *self.order.get(self.at).ok_or(Error::Invalid)?;
        self.at += 1;
        self.groups[group].next(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_numbers_come_back() {
        for value in [0, 1, -1, 63, -64, i64::MAX, i64::MIN] {
            let bytes = value.to_le_bytes();
            let folded = number(kind::INT, &bytes);
            assert!(value.unsigned_abs() > 64 || folded < 130);
            let mut out = vec![];
            put_number(&mut out, kind::INT, folded);
            assert_eq!(out, bytes);
        }
    }
}
