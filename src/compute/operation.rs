//! What a consumer supplies.
use super::{cause::Source, meter::Meter, topics::Found};
use crate::{
    ordered2::{Occurrence, Outgoing},
    pin, Id, Pin,
};
use std::{
    collections::BTreeMap,
    fmt,
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        LazyLock,
    },
};

/// How single operations are carried out, where that can differ between them: a
/// kernel, a memory layout, a precision or a batch size. See [`Operations::methods`].
///
/// Two methods that agree on paper can differ in the last bits. A result is only
/// ever used again under the method that made it, so after a change here only the
/// operations concerned run again, and what follows from them. A new
/// [`version`](Operations::version) makes all of them run.
pub trait Methods {
    /// Names all of them together. **It has to change whenever [`Methods::of`] gives
    /// another answer for any occurrence,** also for one that is no longer there.
    ///
    /// Knotrail trusts it as it does the version. It is what a saved session is
    /// compared by, because opening one does not ask about every occurrence. If it
    /// stays the same by mistake, old results go on under the new methods.
    fn name(&self) -> Pin;
    /// Names the one of this occurrence, or None if it needs no name.
    fn of(&self, node: &Occurrence<'_>) -> Option<Pin>;
}
/// The name of all methods of these operations.
#[cfg(feature = "sqlite")]
pub(super) fn named<O: Operations>(ops: &O) -> Option<Pin> {
    ops.methods().map(|methods| methods.name())
}
/// Domain operations. Knotrail never interprets a value or a label.
///
/// Every method must be a deterministic function of its arguments. Anything
/// else it reads, such as a table or a random seed, must be covered by
/// [`Operations::version`].
pub trait Operations: Sync {
    /// A result, including any state that a later tick may read.
    type Value: Send + Sync;
    /// Why an operation refused.
    type Error: Send;

    /// Names the implementation and every outside resource it reads.
    ///
    /// **It covers every answer that is given here, except what
    /// [`Operations::methods`] and [`Operations::numerics`] name.** That is `run`,
    /// `delay`, `dependence`, `is_candidate`, `select`, `waits`, `accepts_pending`,
    /// `topics`, `watches`, `identity`, `cost` and `size`, and for an evolution
    /// [`is_editor`](super::Evolve::is_editor) and [`edits`](super::Evolve::edits). If
    /// one of them changes under the same version, the engine cannot notice it:
    /// saved results that were made with the old answer are used as they are.
    ///
    /// A [`super::DeclaredIndex`] keeps what they said
    /// under this version, and a session that opens with one asks again only
    /// when an operation runs.
    fn version(&self) -> Pin;
    /// Names the numerical rules that every result is made under, such as the
    /// rounding, the order of a sum or what becomes of very small numbers.
    ///
    /// They are part of every cause, so a result is never used again under
    /// other rules. None means that nothing is declared. Then
    /// [`version`](Operations::version) has to cover them.
    ///
    /// Like the version they must not change while a session is open.
    fn numerics(&self) -> Option<Pin> {
        None
    }
    /// How single operations are carried out, if that can differ between them.
    /// See [`Methods`].
    ///
    /// Like the version they must not change while a session is open.
    fn methods(&self) -> Option<&dyn Methods> {
        None
    }
    /// Compute one result. Everything in [`Operations::waits`] has arrived.
    fn run(&self, call: Call<'_, Self::Value>) -> Result<Self::Value, Self::Error>;
    /// Names every bit of a value that any operation could read.
    fn identity(&self, value: &Self::Value) -> Pin;
    /// How many ticks back a use reads. Zero reads the current tick.
    fn delay(&self, _use: &Outgoing<'_>) -> u64 {
        0
    }
    /// Whether a use is read only if [`Operations::select`] picks it.
    fn is_candidate(&self, _use: &Outgoing<'_>) -> bool {
        false
    }
    /// Pick which candidate uses to read, by edge ID, once the other inputs
    /// are known. Candidates are [`Read::Blocked`] in this call.
    ///
    /// A result does not depend on candidates left out. If its other inputs
    /// change, this is asked again, so a blocked use can become eligible.
    fn select(&self, call: &Call<'_, Self::Value>) -> Result<Vec<Id>, Self::Error> {
        let candidates = call.inputs.iter().filter(|i| self.is_candidate(&i.edge));
        Ok(candidates.map(|i| i.edge.id).collect())
    }
    /// What this operation still waits for. It runs once this is empty. An error
    /// refuses the call, like one from [`Operations::run`].
    ///
    /// The engine asks again whenever anything the operation could read has
    /// changed, whatever is named here. The answer only explains the wait, so
    /// a wrong one cannot lose a wake-up. Keep this cheap. It does not count
    /// as a run and is never archived.
    fn waits(&self, _call: &Call<'_, Self::Value>) -> Result<Vec<Wait>, Self::Error> {
        Ok(vec![])
    }
    /// Whether the operation can go on while this input is pending, as
    /// [`Read::Pending`]. Otherwise it waits for the input by itself, and
    /// neither `select`, `waits` nor `run` is called.
    fn accepts_pending(&self, _use: &Outgoing<'_>) -> bool {
        false
    }
    /// What the reader takes from the target of a use. The default is
    /// everything, so any change behind the target runs the reader again.
    ///
    /// [`Dependence::Value`] is safe only if the identity of the target's
    /// value covers everything that the reader could take from it, hidden
    /// state for later ticks included.
    fn dependence(&self, _use: &Outgoing<'_>, _target: &Occurrence<'_>) -> Dependence {
        Dependence::History
    }
    /// Where an occurrence can be found, by its declaration and its uses. See
    /// [`Operations::watches`].
    fn topics(&self, _node: &Occurrence<'_>, _uses: &[Outgoing<'_>]) -> Vec<Topic> {
        vec![]
    }
    /// Topics that this operation depends on, whether or not anything is found
    /// there. [`Call::found`] shows what is.
    ///
    /// "Nothing blocks this release" holds until something does, and that need
    /// not be connected to the release. When a commit adds, changes or removes
    /// an occurrence under a topic, everyone who watches it is asked again.
    ///
    /// The operation sees which occurrences there are and what they declare,
    /// not their results. Read those through a use.
    fn watches(&self, _node: &Occurrence<'_>) -> Vec<Topic> {
        vec![]
    }
    /// How much a run costs, in units that the consumer chooses, for bounding
    /// it with a [`super::Budget`]. Asked before the run, and also when the
    /// result is reused, so like a result this may depend only on what the
    /// operation reads.
    fn cost(&self, _call: &Call<'_, Self::Value>) -> u64 {
        0
    }
    /// Approximate bytes a value occupies, for bounding memory. Override this
    /// for values that own heap memory.
    fn size(&self, value: &Self::Value) -> usize {
        size_of_val(value)
    }
}
/// What a use depends on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dependence {
    /// The value and how it came about, all the way back.
    #[default]
    History,
    /// The value alone. The reader is kept while the value's identity stays
    /// the same, and is not told how the value came about.
    Value,
}
/// A place to find occurrences without being connected to them, such as "blocks
/// release 7" or "refers to node 3".
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Topic(Pin);
impl Topic {
    /// The same kind and key always name the same topic, and others never do.
    pub fn new(kind: &str, key: &[u8]) -> Self {
        let length = (kind.len() as u64).to_le_bytes();
        Self(pin(&[&length[..], kind.as_bytes(), key].concat()))
    }
    pub(super) fn from_bytes(bytes: Pin) -> Self {
        Self(bytes)
    }
    /// One that was written as its bytes.
    #[cfg(feature = "sqlite")]
    pub(super) fn saved(bytes: Pin) -> Self {
        Self(bytes)
    }
    pub(super) fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}
/// Something that a pending operation waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Wait {
    /// A value supplied for the occurrence itself.
    Observation,
    /// The target of one of its uses, by edge ID.
    Use(Id),
    /// An edit to its own declaration or row, such as a use that is missing or
    /// one that must go.
    Declaration,
    /// Something to appear, change or go under a topic that it
    /// [watches](Operations::watches).
    Topic(Topic),
}
/// Everything an operation may read.
#[derive(Debug)]
pub struct Call<'c, V> {
    /// The operation's own declaration.
    pub node: Occurrence<'c>,
    /// Uses in slot order with the results they read.
    pub inputs: &'c [Input<'c, V>],
    /// A value supplied for this occurrence at this tick.
    pub observed: Option<&'c V>,
    pub(super) found: &'c Found<'c>,
    pub(super) meter: &'c Meter,
}
impl<'c, V> Call<'c, V> {
    /// A call outside any session, for example to test an operation. Nothing
    /// stops it.
    pub fn new(node: Occurrence<'c>, inputs: &'c [Input<'c, V>], observed: Option<&'c V>) -> Self {
        static UNLIMITED: LazyLock<Meter> = LazyLock::new(Meter::default);
        static NOTHING: Found<'static> = Found::new();
        Self {
            node,
            inputs,
            observed,
            found: &NOTHING,
            meter: &UNLIMITED,
        }
    }
    /// The same call with these occurrences found under the topics it watches,
    /// for example to test an operation.
    pub fn with_found(self, found: &'c BTreeMap<Topic, Vec<Occurrence<'c>>>) -> Self {
        Self { found, ..self }
    }
    /// The occurrences under a topic at this tick, by ascending ID. None if the
    /// operation does not [watch](Operations::watches) it.
    pub fn found(&self, topic: &Topic) -> Option<&'c [Occurrence<'c>]> {
        self.found.get(topic).map(Vec::as_slice)
    }
    /// Whether the caller wants the whole call to end. A long operation should
    /// ask now and then and return early, with any result or error. Nothing it
    /// returns is used after this was true.
    pub fn is_stopped(&self) -> bool {
        self.meter.is_stopped()
    }
}
/// One ordered input.
///
/// The engine notes whether an operation looks at it. As long as only inputs
/// that it did not look at change, its result is kept, because a deterministic
/// operation would do the same again.
#[non_exhaustive]
pub struct Input<'c, V> {
    /// The use, with its weight, port and properties.
    pub edge: Outgoing<'c>,
    read: Read<'c, V>,
    /// What the reader depends on. None outside a session.
    source: Option<Source>,
    is_read: AtomicBool,
}
impl<V: fmt::Debug> fmt::Debug for Input<'_, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Input")
            .field("edge", &self.edge)
            .field("read", &self.read())
            .field("history", &self.history())
            .finish_non_exhaustive()
    }
}
impl<'c, V> Input<'c, V> {
    /// An input outside any session, for example to test an operation.
    pub fn new(edge: Outgoing<'c>, read: Read<'c, V>, history: Option<Pin>) -> Self {
        Self::told(edge, read, history.map(Source::Provenance))
    }
    pub(super) fn told(edge: Outgoing<'c>, read: Read<'c, V>, source: Option<Source>) -> Self {
        Self {
            edge,
            read,
            source,
            is_read: AtomicBool::new(false),
        }
    }
    /// What it reads.
    pub fn read(&self) -> Read<'c, V> {
        self.is_read.store(true, Relaxed);
        self.read
    }
    /// The result read, if there is one.
    pub fn value(&self) -> Option<&'c V> {
        match self.read() {
            Read::Value(value) => Some(value),
            Read::BeforeStart | Read::Blocked | Read::Pending => None,
        }
    }
    /// How the target got where it is, as in [`super::Session::provenance`].
    /// Only for a use that depends on [`Dependence::History`] and reads a
    /// value or something pending.
    pub fn history(&self) -> Option<Pin> {
        self.is_read.store(true, Relaxed);
        match self.source {
            Some(Source::Provenance(pin)) => Some(pin),
            _ => None,
        }
    }
    /// What it reads, without counting as a look by the operation.
    pub(super) fn given(&self) -> Read<'c, V> {
        self.read
    }
    pub(super) fn source(&self) -> Option<Source> {
        self.source
    }
    pub(super) fn is_read(&self) -> bool {
        self.is_read.load(Relaxed)
    }
}
/// What a use reads.
#[derive(Debug)]
pub enum Read<'c, V> {
    /// A result.
    Value(&'c V),
    /// A tick before the first one.
    BeforeStart,
    /// Nothing, because the operation did not select this candidate.
    Blocked,
    /// An operation that still waits for something. Only uses for which
    /// [`Operations::accepts_pending`] holds ever read this.
    Pending,
}
impl<V> Clone for Read<'_, V> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<V> Copy for Read<'_, V> {}
