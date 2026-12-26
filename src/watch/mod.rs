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
//!
//! Each conclusion with its topics takes hundreds of bytes. If many of one kind
//! rest on topics that follow from the conclusion itself, [`Ruled`] works them
//! out from a rule and stores the conclusions alone.
mod ruled;

pub use ruled::{Before as Lost, Rule, Ruled};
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
/// How things were before a call: conclusions that held, with what they rested
/// on. Pass it to [`Watches::restore`] if the change is taken back.
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use = "conclusions that a change took away have to be reached again"]
pub struct Gone<C: Ord, T: Ord>(BTreeMap<C, Before<T>>);
/// None if the conclusion did not hold.
type Before<T> = Option<BTreeSet<T>>;
impl<C: Ord, T: Ord> Gone<C, T> {
    /// The conclusions that held, in order.
    pub fn conclusions(&self) -> impl Iterator<Item = &C> {
        let held = self.0.iter().filter(|(_, before)| before.is_some());
        held.map(|(conclusion, _)| conclusion)
    }
    /// Whether none of them held.
    pub fn is_empty(&self) -> bool {
        self.conclusions().next().is_none()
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
        // Collected first, so that a panic there changes nothing.
        let topics = topics.into_iter().collect();
        let before = self.take([conclusion.clone()]);
        self.put(conclusion, topics);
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
        // Nothing is taken until all are known, in case `causes` panics.
        let (mut affected, mut todo) = (BTreeSet::new(), vec![topic]);
        while let Some(topic) = todo.pop() {
            for conclusion in self.resting_on(&topic) {
                if affected.insert(conclusion.clone()) {
                    todo.extend(causes(conclusion));
                }
            }
        }
        self.take(affected)
    }
    /// A conclusion is no longer of interest. This says nothing about others.
    /// If some rest on it, end them first with
    /// [`changed_through`](Self::changed_through). Later changes no longer find
    /// them through this one.
    pub fn forget(&mut self, conclusion: &C) -> Gone<C, T> {
        self.take([conclusion.clone()])
    }
    fn take(&mut self, conclusions: impl IntoIterator<Item = C>) -> Gone<C, T> {
        let mut gone = BTreeMap::new();
        for conclusion in conclusions {
            let topics = self.topics.remove(&conclusion);
            for topic in topics.iter().flatten() {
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
    fn put(&mut self, conclusion: C, topics: BTreeSet<T>) {
        for topic in &topics {
            let watching = self.conclusions.entry(topic.clone()).or_default();
            watching.insert(conclusion.clone());
        }
        self.topics.insert(conclusion, topics);
    }
    /// Undo the call that returned this, exactly if later calls were undone
    /// first. Conclusions that it took away hold again, and one that it reached
    /// for the first time no longer does.
    pub fn restore(&mut self, gone: Gone<C, T>) {
        for (conclusion, before) in gone.0 {
            _ = self.take([conclusion.clone()]);
            if let Some(topics) = before {
                self.put(conclusion, topics);
            }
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
