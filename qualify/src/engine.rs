//! Making a change to a session or within a probe, and what it took.
use crate::{Change, Meter};
use knotrail::{
    compute::{Operations, Probe, Refusal, Session, Spent, Trace},
    ordered2::Graph,
};
use std::time::{Duration, Instant};

/// What one contender took for one change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    /// Elapsed time.
    pub time: Duration,
    /// The most bytes in use at once on top of what was held before. Zero
    /// without the [`Meter`].
    pub peak: usize,
    /// Operations looked at.
    pub examined: u64,
    /// Operations that ran.
    pub ran: u64,
}
pub(crate) type Tried<E> = Result<(Trace, Cost), Refusal<E>>;

/// Calls that a session and a probe have in common.
pub(crate) trait Engine<O: Operations> {
    fn change(
        &mut self,
        graph: &Graph<'_>,
        change: Change<O::Value>,
    ) -> Result<Trace, Refusal<O::Error>>;
    fn took(&self) -> Spent;
}
macro_rules! engine {
    ($engine:ty) => {
        impl<O: Operations> Engine<O> for $engine {
            fn change(
                &mut self,
                graph: &Graph<'_>,
                change: Change<O::Value>,
            ) -> Result<Trace, Refusal<O::Error>> {
                match change {
                    Change::Edit(_) => self.revise(graph),
                    Change::Replace(id, value) => self.intervene(graph, 0, id, Some(value)),
                    Change::Restore(id) => self.intervene(graph, 0, id, None),
                }
            }
            fn took(&self) -> Spent {
                self.spent()
            }
        }
    };
}
engine!(Session<O>);
engine!(Probe<'_, O>);

/// Run something and note time and memory.
pub(crate) fn measured<T>(run: impl FnOnce() -> T) -> (T, Cost) {
    let ((out, time), peak) = Meter::peak(|| {
        let start = Instant::now();
        let out = run();
        (out, start.elapsed())
    });
    let cost = Cost {
        time,
        peak,
        ..Cost::default()
    };
    (out, cost)
}
/// The graph is the one after the change.
pub(crate) fn apply<O: Operations>(
    engine: &mut impl Engine<O>,
    graph: &Graph<'_>,
    change: Change<O::Value>,
) -> Tried<O::Error> {
    let (trace, cost) = measured(|| engine.change(graph, change));
    let trace = trace?;
    let spent = engine.took();
    let cost = Cost {
        examined: spent.logical.operations,
        ran: spent.physical.operations,
        ..cost
    };
    Ok((trace, cost))
}
