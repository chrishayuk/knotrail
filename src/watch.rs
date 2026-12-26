//! What each conclusion rests on, including things that are absent.
//!
//! A conclusion such as "nobody else refers to this node" holds until somebody
//! does. Nothing that it read changes at that moment, so it has to be told.
//! [`Watches`] lets a conclusion name topics when it is reached, whether or not
//! there is anything under them yet, and finds the conclusions to be reached
//! again when something changes there.
//!
//! What a topic is belongs to the application. It has to report **every**
//! change under a topic that it lets conclusions watch.
//!
//! ```
//! use knotrail::watch::Watches;
//!
//! #[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
//! enum Topic {
//!     /// The colour of a node.
//!     Colour(u32),
//!     /// Anything that refers to a node, now or later.
//!     Uses(u32),
//! }
//! let mut watches = Watches::new();
//! watches.set("7 is free to go", [Topic::Uses(7)]);
//! watches.set("7 is red", [Topic::Colour(7)]);
//!
//! // Something new refers to node 7.
//! let gone = watches.changed(&Topic::Uses(7));
//! assert_eq!(gone.conclusions().collect::<Vec<_>>(), [&"7 is free to go"]);
//! assert!(watches.holds(&"7 is red") && !watches.holds(&"7 is free to go"));
//!
//! // That was taken back, and with it what it had done here.
//! watches.restore(gone);
//! assert!(watches.holds(&"7 is free to go"));
//! ```
use std::collections::{BTreeMap, BTreeSet};

/// Conclusions and the topics that they rest on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Watches<C: Ord, T: Ord> {
    topics: BTreeMap<C, BTreeSet<T>>,
    /// The same pairs the other way round. No set is empty.
    conclusions: BTreeMap<T, BTreeSet<C>>,
}
impl<C: Ord, T: Ord> Default for Watches<C, T> {
    fn default() -> Self {
        Self {
            topics: BTreeMap::new(),
            conclusions: BTreeMap::new(),
        }
    }
}
/// Conclusions that no longer hold, with what they rested on. Pass it to
/// [`Watches::restore`] if the change is taken back.
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use = "these conclusions have to be reached again"]
pub struct Gone<C: Ord, T: Ord>(BTreeMap<C, BTreeSet<T>>);
impl<C: Ord, T: Ord> Gone<C, T> {
    /// The conclusions, in order.
    pub fn conclusions(&self) -> impl ExactSizeIterator<Item = &C> {
        self.0.keys()
    }
    /// Whether nothing rested on the change.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
impl<C: Ord + Clone, T: Ord + Clone> Watches<C, T> {
    /// Nothing is concluded yet.
    pub fn new() -> Self {
        Self::default()
    }
    /// A conclusion holds now and rests on these topics. This replaces what it
    /// rested on before, which is returned. Without topics it holds until it is
    /// [forgotten](Self::forget).
    pub fn set(&mut self, conclusion: C, topics: impl IntoIterator<Item = T>) -> Gone<C, T> {
        let before = self.take([conclusion.clone()]);
        let topics = topics.into_iter().collect();
        self.restore(Gone(BTreeMap::from([(conclusion, topics)])));
        before
    }
    /// Something changed under a topic. Every conclusion that rests on it stops
    /// holding and is returned.
    pub fn changed(&mut self, topic: &T) -> Gone<C, T> {
        let affected = self.conclusions.get(topic).cloned();
        self.take(affected.into_iter().flatten())
    }
    /// Like [`changed`](Self::changed) for a topic and for all that follows.
    /// `causes` names the topics that change when a conclusion stops holding.
    /// Conclusions that rest on each other in a circle are found once.
    pub fn changed_through<I: IntoIterator<Item = T>>(
        &mut self,
        topic: T,
        mut causes: impl FnMut(&C) -> I,
    ) -> Gone<C, T> {
        let (mut all, mut todo) = (BTreeMap::new(), vec![topic]);
        while let Some(topic) = todo.pop() {
            let Gone(gone) = self.changed(&topic);
            todo.extend(gone.keys().flat_map(&mut causes));
            all.extend(gone);
        }
        Gone(all)
    }
    /// A conclusion is no longer of interest. This says nothing about others.
    pub fn forget(&mut self, conclusion: &C) -> Gone<C, T> {
        self.take([conclusion.clone()])
    }
    fn take(&mut self, conclusions: impl IntoIterator<Item = C>) -> Gone<C, T> {
        let mut gone = BTreeMap::new();
        for conclusion in conclusions {
            let Some(topics) = self.topics.remove(&conclusion) else {
                continue;
            };
            for topic in &topics {
                if let Some(watching) = self.conclusions.get_mut(topic) {
                    watching.remove(&conclusion);
                    if watching.is_empty() {
                        self.conclusions.remove(topic);
                    }
                }
            }
            gone.insert(conclusion, topics);
        }
        Gone(gone)
    }
    /// Let conclusions hold again. After a change is taken back, this undoes
    /// the call that returned them exactly, if later calls were undone first.
    /// A conclusion that was reached again meanwhile is replaced.
    pub fn restore(&mut self, gone: Gone<C, T>) {
        for (conclusion, topics) in gone.0 {
            _ = self.take([conclusion.clone()]);
            for topic in &topics {
                let watching = self.conclusions.entry(topic.clone()).or_default();
                watching.insert(conclusion.clone());
            }
            self.topics.insert(conclusion, topics);
        }
    }
    /// Whether a conclusion holds.
    pub fn holds(&self, conclusion: &C) -> bool {
        self.topics.contains_key(conclusion)
    }
    /// What a conclusion rests on, in order, or nothing if it does not hold.
    pub fn topics(&self, conclusion: &C) -> impl Iterator<Item = &T> {
        self.topics.get(conclusion).into_iter().flatten()
    }
    /// Conclusions that rest on a topic, in order.
    pub fn resting_on(&self, topic: &T) -> impl Iterator<Item = &C> {
        self.conclusions.get(topic).into_iter().flatten()
    }
    /// Whether nothing holds.
    pub fn is_empty(&self) -> bool {
        self.topics.is_empty()
    }
}
