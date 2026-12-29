//! Counts what a call spends and ends it in time.
use super::{
    budget::{Budget, Measure, Resource, Spent, Work},
    Options, Refusal,
};
use std::{
    fmt,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        Arc, Mutex, PoisonError,
    },
};

/// Workers share it to count reads and to stop. Everything else is counted
/// between their phases, so it does not depend on how many there are.
#[derive(Default)]
pub(super) struct Meter {
    budget: Budget,
    restoring: Work,
    /// All but physical reads.
    spent: Mutex<Spent>,
    /// Physical reads.
    reads: AtomicU64,
    is_over: AtomicBool,
    is_stopped: AtomicBool,
    /// What the call would have taken with what no longer fitted.
    lacked: Mutex<Work>,
    /// The first tick that is known, if not all are, and whether somebody needed one before
    /// it. See [`super::past`].
    since: Option<(u64, Arc<AtomicBool>)>,
}
impl fmt::Debug for Meter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.spent().fmt(f)
    }
}
impl Meter {
    pub fn set_limits(&mut self, options: &Options) {
        self.budget = options.budget.clone();
        self.restoring = options.restoring;
    }
    /// Start counting for another call.
    pub fn restart(&mut self) {
        let budget = std::mem::take(&mut self.budget);
        *self = Self {
            budget,
            restoring: self.restoring,
            since: self.since.take(),
            ..Self::default()
        };
    }
    /// Only what is from this tick on is known. Whoever needs more sets the flag.
    pub fn known_since(&mut self, tick: u64, asked: Arc<AtomicBool>) {
        self.since = Some((tick, asked));
    }
    /// Stands before everything that is computed at a tick.
    pub fn reaches<E>(&self, tick: u64) -> Result<(), Refusal<E>> {
        match self.since.as_ref().is_some_and(|(since, _)| tick < *since) {
            true => Err(self.lacks_past()),
            false => Ok(()),
        }
    }
    /// Something from before is needed. Whoever made the session throws away what it came
    /// to, whatever becomes of this refusal.
    pub fn lacks_past<E>(&self) -> Refusal<E> {
        if let Some((_, asked)) = &self.since {
            asked.store(true, Relaxed);
        }
        crate::Error::Unread.into()
    }
    pub fn spent(&self) -> Spent {
        let mut spent = *self.spent.lock().unwrap_or_else(PoisonError::into_inner);
        spent.physical.reads = self.reads.load(Relaxed);
        spent
    }
    /// Once stopped, a call stays stopped.
    pub fn is_stopped(&self) -> bool {
        if self.is_stopped.load(Relaxed) {
            return true;
        }
        let is_stopped = self.budget.stop.as_ref().is_some_and(|stop| stop());
        if is_stopped {
            self.is_stopped.store(true, Relaxed);
        }
        is_stopped
    }
    pub fn proceed<E>(&self) -> Result<(), Refusal<E>> {
        match self.is_stopped() {
            true => Err(Refusal::Stopped),
            false => Ok(()),
        }
    }
    /// Whether logical work can end a call.
    pub fn bounds_logical_work(&self) -> bool {
        self.budget.logical != Work::UNLIMITED
    }
    /// Whether physical reads can end a call.
    pub fn bounds_reads(&self) -> bool {
        self.budget.physical.reads != u64::MAX
    }
    /// Something did not fit that the call can do without. It was not counted.
    pub fn go_on(&self) {
        self.is_over.store(false, Relaxed);
    }
    /// Ask to look at some uses. Call this before looking.
    pub fn read<E>(&self, uses: usize) -> Result<(), Refusal<E>> {
        self.proceed()?;
        let most = self.budget.physical.reads;
        let mut spent = self.reads.load(Relaxed);
        loop {
            let sum = spent.checked_add(uses as u64);
            let Some(sum) = sum.filter(|sum| *sum <= most) else {
                self.lack(Work {
                    reads: spent.saturating_add(uses as u64),
                    ..self.spent().physical
                });
                self.is_over.store(true, Relaxed);
                break;
            };
            let swapped = self
                .reads
                .compare_exchange_weak(spent, sum, Relaxed, Relaxed);
            match swapped {
                Ok(_) => break,
                Err(now) => spent = now,
            }
        }
        self.within()
    }
    /// Whether every worker of a phase could go on. If not, this comes before
    /// anything else they report, which can depend on their order.
    pub fn check<E>(&self) -> Result<(), Refusal<E>> {
        match self.is_stopped.load(Relaxed) {
            true => Err(Refusal::Stopped),
            false => self.within(),
        }
    }
    fn within<E>(&self) -> Result<(), Refusal<E>> {
        match self.is_over.load(Relaxed) {
            true => Err(Refusal::Budget(Measure::Physical, Resource::Reads)),
            false => Ok(()),
        }
    }
    /// Count work before it is done. What does not fit is not counted.
    /// Physical reads go through [`Meter::read`].
    pub fn charge<E>(&self, logical: Work, physical: Work) -> Result<(), Refusal<E>> {
        let mut spent = self.spent.lock().unwrap_or_else(PoisonError::into_inner);
        let logical = spent.logical.plus(logical);
        if let Some(resource) = logical.excess(&self.budget.logical) {
            self.lack(logical);
            return Err(Refusal::Budget(Measure::Logical, resource));
        }
        let physical = spent.physical.plus(physical);
        if let Some(resource) = physical.excess(&self.budget.physical) {
            self.lack(physical);
            return Err(Refusal::Budget(Measure::Physical, resource));
        }
        spent.logical = logical;
        spent.physical = physical;
        Ok(())
    }
    /// The same for so many results that are due and that nothing has to run for.
    #[cfg(feature = "sqlite")]
    pub fn owed<E>(&self, operations: u64) -> Result<(), Refusal<E>> {
        let logical = Work {
            operations,
            ..Work::default()
        };
        self.charge(logical, Work::default())
    }
    /// The same for logical work that restores what was lost.
    pub fn restore<E>(&self, work: Work) -> Result<(), Refusal<E>> {
        let mut spent = self.spent.lock().unwrap_or_else(PoisonError::into_inner);
        let sum = spent.restoring.plus(work);
        if let Some(resource) = sum.excess(&self.restoring) {
            self.lack(sum);
            return Err(Refusal::Budget(Measure::Restoring, resource));
        }
        spent.restoring = sum;
        Ok(())
    }
    /// Refuse a pass that would examine more operations than one may.
    pub fn pass<E>(&self, examined: usize, most: usize) -> Result<(), Refusal<E>> {
        if examined <= most {
            return Ok(());
        }
        self.lack(Work {
            operations: examined as u64,
            ..Work::default()
        });
        Err(Refusal::Limit)
    }
    fn lack(&self, work: Work) {
        *self.lacked.lock().unwrap_or_else(PoisonError::into_inner) = work;
    }
    /// What the call needed at least, by the measure that refused it.
    pub fn lacked(&self) -> Work {
        *self.lacked.lock().unwrap_or_else(PoisonError::into_inner)
    }
    pub fn invalidated(&self, results: usize) {
        let mut spent = self.spent.lock().unwrap_or_else(PoisonError::into_inner);
        spent.invalidated += results as u64;
    }
    pub fn undid(&mut self, changes: usize) {
        let spent = self.spent.get_mut();
        spent.unwrap_or_else(PoisonError::into_inner).undone += changes as u64;
    }
}
