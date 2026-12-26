//! Numbers for names, and whether a number still means the same name.
//!
//! Graphs often store a small number in place of a name. After a copy went its
//! own way, or after new names were taken back, the same number can mean another
//! name. A [`Stamp`] tells, without comparing any names.
//!
//! ```
//! use knotrail::names::Names;
//!
//! let mut names = Names::new();
//! let red = names.number("red");
//! let stamp = names.stamp();
//! let mut copy = names.clone();
//! let (blue, green) = (names.number("blue"), copy.number("green"));
//!
//! // Both copies still know what was stamped, but not each other's names.
//! assert!(names.is_known(&stamp) && copy.is_known(&stamp));
//! assert_eq!(blue, green);
//! assert!(!copy.is_known(&names.stamp()));
//! assert_eq!((red, copy.name(green)), (0, Some("green")));
//! ```
use std::{collections::HashMap, sync::Arc};

/// Names with their numbers, counted from zero in order of arrival.
#[derive(Clone, Debug, Default)]
pub struct Names {
    names: Vec<Name>,
    numbers: HashMap<Arc<str>, usize>,
}
/// Every arrival is an allocation of its own, which copies share. So two
/// lists with the same arrival at some number agree on all numbers up to it.
type Name = Arc<str>;
/// What some numbers meant at one time.
#[derive(Clone, Debug)]
pub struct Stamp {
    count: usize,
    last: Option<Name>,
}
impl Names {
    /// No names yet.
    pub fn new() -> Self {
        Self::default()
    }
    /// The number of a name, which is a new one if the name is new.
    pub fn number(&mut self, name: &str) -> usize {
        if let Some(number) = self.get(name) {
            return number;
        }
        let (number, name) = (self.len(), Name::from(name));
        self.names.push(name.clone());
        self.numbers.insert(name, number);
        number
    }
    /// The number of a name that is known.
    pub fn get(&self, name: &str) -> Option<usize> {
        self.numbers.get(name).copied()
    }
    /// The name behind a number.
    pub fn name(&self, number: usize) -> Option<&str> {
        self.names.get(number).map(|name| &**name)
    }
    /// How many names there are.
    pub fn len(&self) -> usize {
        self.names.len()
    }
    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
    /// Forget the newest names until this many are left. Their numbers can be
    /// given to other names afterwards.
    pub fn truncate(&mut self, count: usize) {
        for name in self.names.drain(count.min(self.names.len())..) {
            self.numbers.remove(&name);
        }
    }
    /// Note what all numbers given so far mean.
    pub fn stamp(&self) -> Stamp {
        Stamp {
            count: self.len(),
            last: self.names.last().cloned(),
        }
    }
    /// Whether every number that the stamp covers still means the same here.
    /// Names that arrived later do not matter. A name that was forgotten and
    /// came back counts as another one.
    pub fn is_known(&self, stamp: &Stamp) -> bool {
        let Some(last) = &stamp.last else {
            return true;
        };
        let here = self.names.get(stamp.count - 1);
        here.is_some_and(|name| Arc::ptr_eq(name, last))
    }
}
