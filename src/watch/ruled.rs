//! Conclusions of one kind, whose topics follow from a rule.
use std::collections::{btree_map::Entry, BTreeMap, BTreeSet};

/// What conclusions of one kind rest on.
///
/// ```
/// use knotrail::watch::{Rule, Ruled};
///
/// /// A use from one node to another.
/// struct Use(u32, u32);
/// /// "Nothing refers to this node, and it refers to nothing."
/// struct Alone;
/// impl Rule for Alone {
///     type Conclusion = u32;
///     type Value = ();
///     type Topic = Use;
///     fn candidates(&self, topic: &Use) -> impl IntoIterator<Item = u32> {
///         [topic.0, topic.1]
///     }
/// }
/// let mut alone = Ruled::new(Alone);
/// (1..=3).for_each(|node| _ = alone.set(node, ()));
///
/// // A use appears where there was none.
/// let lost = alone.changed(&Use(1, 3));
/// assert!(lost.conclusions().eq(&[1, 3]) && alone.holds(&2));
/// alone.restore(lost);
/// assert!(alone.holds(&1));
/// ```
pub trait Rule {
    /// Names a conclusion, such as the node that it is about.
    type Conclusion: Ord + Clone;
    /// What was concluded, or `()` if holding is all there is to know.
    type Value;
    /// What a change is reported under.
    type Topic;
    /// **Every** conclusion that could rest on a topic, whether or not it holds.
    /// Leaving one out keeps a wrong conclusion. Repeats do no harm.
    fn candidates(&self, topic: &Self::Topic) -> impl IntoIterator<Item = Self::Conclusion>;
    /// Whether a candidate that holds does rest on the topic. Without this,
    /// every candidate does.
    fn rests_on(&self, _: &Self::Conclusion, _: &Self::Value, _: &Self::Topic) -> bool {
        true
    }
}
/// How things were before a call: conclusions that held, with their value, and
/// those that did not. Pass it to [`Ruled::restore`] if the change is taken
/// back.
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use = "conclusions that a change took away have to be reached again"]
pub struct Before<C: Ord, V>(BTreeMap<C, Option<V>>);
impl<C: Ord, V> Before<C, V> {
    /// The conclusions that held, in order.
    pub fn conclusions(&self) -> impl Iterator<Item = &C> {
        let held = self.0.iter().filter(|(_, value)| value.is_some());
        held.map(|(conclusion, _)| conclusion)
    }
    /// Whether none of them held.
    pub fn is_empty(&self) -> bool {
        self.conclusions().next().is_none()
    }
}
/// Conclusions of one kind that hold. Like [`Watches`](super::Watches), but the
/// [`Rule`] finds what rests on a topic, so no topic is stored.
#[derive(Clone, Debug)]
pub struct Ruled<R: Rule> {
    rule: R,
    held: BTreeMap<R::Conclusion, R::Value>,
}
type Taken<R> = Before<<R as Rule>::Conclusion, <R as Rule>::Value>;
impl<R: Rule> Ruled<R> {
    /// Nothing is concluded yet.
    pub fn new(rule: R) -> Self {
        Self {
            rule,
            held: BTreeMap::new(),
        }
    }
    /// The rule in use.
    pub fn rule(&self) -> &R {
        &self.rule
    }
    /// A conclusion holds now. Returns what was concluded before.
    pub fn set(&mut self, conclusion: R::Conclusion, value: R::Value) -> Taken<R> {
        let before = self.held.insert(conclusion.clone(), value);
        Before([(conclusion, before)].into())
    }
    /// Conclusions that hold and rest on a topic. One can be listed twice if the
    /// rule names it twice.
    pub fn resting_on<'a>(
        &'a self,
        topic: &'a R::Topic,
    ) -> impl Iterator<Item = R::Conclusion> + 'a {
        let candidates = self.rule.candidates(topic).into_iter();
        candidates.filter(move |conclusion| {
            let value = self.held.get(conclusion);
            value.is_some_and(|value| self.rule.rests_on(conclusion, value, topic))
        })
    }
    /// Whether a change under a topic would take any conclusion away.
    pub fn affects(&self, topic: &R::Topic) -> bool {
        self.resting_on(topic).next().is_some()
    }
    /// Something changed under a topic. Every conclusion that rests on it stops
    /// holding and is returned.
    pub fn changed(&mut self, topic: &R::Topic) -> Taken<R> {
        // Collected first, so that a panic in the rule changes nothing.
        let affected: Vec<_> = self.resting_on(topic).collect();
        self.take(affected)
    }
    /// Like [`changed`](Self::changed) for a topic and for all that follows.
    /// `causes` names the topics that change when a conclusion stops holding.
    /// Conclusions that rest on each other in a circle are found once.
    pub fn changed_through<I: IntoIterator<Item = R::Topic>>(
        &mut self,
        topic: R::Topic,
        mut causes: impl FnMut(&R::Conclusion) -> I,
    ) -> Taken<R> {
        let (mut affected, mut todo) = (BTreeSet::new(), vec![topic]);
        while let Some(topic) = todo.pop() {
            for conclusion in self.resting_on(&topic) {
                if !affected.contains(&conclusion) {
                    todo.extend(causes(&conclusion));
                    affected.insert(conclusion);
                }
            }
        }
        self.take(affected)
    }
    /// A conclusion is no longer of interest. This says nothing about others.
    /// If some rest on it, end them first with
    /// [`changed_through`](Self::changed_through). Later changes no longer find
    /// them through this one.
    pub fn forget(&mut self, conclusion: &R::Conclusion) -> Taken<R> {
        self.take([conclusion.clone()])
    }
    fn take(&mut self, conclusions: impl IntoIterator<Item = R::Conclusion>) -> Taken<R> {
        let mut before = BTreeMap::new();
        for conclusion in conclusions {
            // The first time counts if one is named twice.
            if let Entry::Vacant(entry) = before.entry(conclusion) {
                let value = self.held.remove(entry.key());
                entry.insert(value);
            }
        }
        Before(before)
    }
    /// Undo the call that returned this, exactly if later calls were undone
    /// first.
    pub fn restore(&mut self, before: Taken<R>) {
        for (conclusion, value) in before.0 {
            match value {
                Some(value) => _ = self.held.insert(conclusion, value),
                None => _ = self.held.remove(&conclusion),
            }
        }
    }
    /// What was concluded, or None if that does not hold.
    pub fn get(&self, conclusion: &R::Conclusion) -> Option<&R::Value> {
        self.held.get(conclusion)
    }
    /// Whether a conclusion holds.
    pub fn holds(&self, conclusion: &R::Conclusion) -> bool {
        self.held.contains_key(conclusion)
    }
    /// All that holds, in order.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&R::Conclusion, &R::Value)> {
        self.held.iter()
    }
    /// How many hold.
    pub fn len(&self) -> usize {
        self.held.len()
    }
    /// Whether nothing holds.
    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }
}
