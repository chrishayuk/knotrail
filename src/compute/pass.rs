//! Runs one plan over a range of ticks without touching kept results.
use super::{
    cause::{Cause, Source},
    memo::Memo,
    plan::Plan,
    session::Supplied,
    timeline::{Kept, Timeline},
    trace::{Outcome, Trace},
    Call, Input, Limits, Operations, Refusal,
};
use crate::{
    ordered2::Graph,
    snapshot::{Error, Id},
};
use std::{ops::RangeInclusive, sync::Arc, thread};

/// Everything a pass reads. Nothing here changes while it runs.
pub(super) struct Pass<'p, 'g, O: Operations> {
    pub ops: &'p O,
    pub graph: &'p Graph<'g>,
    pub limits: Limits,
    pub kept: &'p Timeline<O::Value>,
    pub memo: &'p Memo<O::Value>,
    pub supplied: &'p Supplied<O::Value>,
}
/// Results to publish together, or not at all.
pub(super) struct Tentative<V> {
    pub results: Timeline<V>,
    pub trace: Trace,
}
type Step<O> = Result<(Kept<<O as Operations>::Value>, Outcome), Refusal<<O as Operations>::Error>>;

impl<O: Operations> Pass<'_, '_, O> {
    pub fn run(
        &self,
        plan: &Plan,
        ticks: RangeInclusive<u64>,
    ) -> Result<Tentative<O::Value>, Refusal<O::Error>> {
        let mut out = Tentative {
            results: Timeline::default(),
            trace: Trace::default(),
        };
        let mut examined = 0;
        for tick in ticks {
            for level in &plan.levels {
                // Counted before running, so reuse costs the same allowance
                // and the refusal point does not depend on what was kept.
                examined += level.len();
                if examined > self.limits.operations {
                    return Err(Refusal::Limit);
                }
                for (id, step) in level.iter().zip(self.level(&out.results, level, tick)) {
                    // The first refusal in occurrence order is reported.
                    let (kept, outcome) = step?;
                    out.results.push(*id, tick, kept);
                    out.trace.events.insert((tick, *id), outcome);
                }
            }
        }
        Ok(out)
    }
    /// Evaluate independent operations, in parallel if that was allowed.
    fn level(&self, done: &Timeline<O::Value>, level: &[Id], tick: u64) -> Vec<Step<O>> {
        let workers = self.limits.workers.clamp(1, level.len().max(1));
        if workers == 1 {
            return level.iter().map(|id| self.step(done, *id, tick)).collect();
        }
        thread::scope(|scope| {
            let parts = level.chunks(level.len().div_ceil(workers));
            let running: Vec<_> = parts
                .map(|part| {
                    scope.spawn(move || {
                        let steps = part.iter().map(|id| self.step(done, *id, tick));
                        steps.collect::<Vec<_>>()
                    })
                })
                .collect();
            running
                .into_iter()
                .flat_map(|r| r.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
                .collect()
        })
    }
    fn step(&self, done: &Timeline<O::Value>, id: Id, tick: u64) -> Step<O> {
        let node = self.graph.get(id)?;
        let mut cause = Cause::operation(&self.ops.version(), &node);
        if let Some(value) = self.supplied.replacement(tick, id) {
            let identity = self.ops.identity(value);
            let cause = cause.replaced(&identity);
            let kept = Kept {
                cause,
                identity,
                value: value.clone(),
            };
            return Ok((kept, Outcome::Replaced(cause)));
        }
        let row = self.graph.row(id)?;
        let mut sources = Vec::with_capacity(row.uses().len());
        for edge in row.uses() {
            let source = match tick.checked_sub(self.ops.delay(edge)) {
                // This pass covers its members completely from its first tick.
                Some(at) => Some(
                    done.at(edge.target, at)
                        .or_else(|| self.kept.at(edge.target, at))
                        .ok_or(Error::Missing)?,
                ),
                None => None,
            };
            let from = match source {
                None => Source::BeforeStart,
                Some(kept) => match self.ops.is_transparent(&self.graph.get(edge.target)?) {
                    true => Source::Identity(kept.identity),
                    false => Source::Cause(kept.cause),
                },
            };
            cause.input(edge, &from)?;
            sources.push((edge, source));
        }
        let observed = self.supplied.observation(tick, id);
        if let Some(value) = observed {
            cause.observed(&self.ops.identity(value));
        }
        let cause = cause.finish();
        if let Some(kept) = self.kept.at(id, tick).filter(|k| k.cause == cause) {
            return Ok((kept.clone(), Outcome::SameCause(cause)));
        }
        if let Some(kept) = self.memo.get(&cause) {
            return Ok((kept.clone(), Outcome::Remembered(cause)));
        }
        let inputs: Vec<_> = sources
            .iter()
            .map(|(edge, source)| Input {
                edge: **edge,
                value: source.map(|kept| &*kept.value),
            })
            .collect();
        let call = Call {
            node,
            inputs: &inputs,
            observed: observed.map(|v| &**v),
        };
        let value = self.ops.run(call).map_err(|error| Refusal::Operation {
            node: id,
            tick,
            error,
        })?;
        let kept = Kept {
            cause,
            identity: self.ops.identity(&value),
            value: Arc::new(value),
        };
        Ok((kept, Outcome::Ran(cause)))
    }
}
