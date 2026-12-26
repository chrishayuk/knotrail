//! What was compared, found and spent.
use crate::{Cost, Finding};
use knotrail::snapshot::Id;
use std::{collections::BTreeSet, fmt, time::Duration};

/// What one step took. A change that was tried counts like one that was kept.
#[derive(Clone, Debug)]
pub struct Line {
    /// As in [`crate::Step::group`].
    pub group: &'static str,
    /// Stopping where values stay the same.
    pub early: Cost,
    /// Following everything.
    pub full: Cost,
    /// A new session, its creation and earlier replacements included.
    pub cold: Cost,
    /// The plain loop, reading the graph included.
    pub plain: Cost,
    /// Preparing the commit, which both sessions need. Next to nothing for a
    /// replacement.
    pub commit: Duration,
    /// Results with other bytes than before.
    pub changed: usize,
    /// Operations that the change can reach through the graph.
    pub behind: usize,
}
/// The account of a qualification.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// Operations at the start.
    pub operations: usize,
    /// Bytes of all results at the start, by the consumer's own measure.
    pub results: usize,
    /// One for each step that was not refused.
    pub lines: Vec<Line>,
    /// Everything wrong. Empty is what one hopes for.
    pub findings: Vec<Finding>,
    /// Results compared byte for byte with a plain run.
    pub values: u64,
    /// Causes compared with a cold run.
    pub causes: u64,
    /// Kept provenance compared with a cold run.
    pub provenances: u64,
    /// Skipped provenance that was worked out and compared.
    pub found: u64,
    /// Changes tried and taken back.
    pub probes: u64,
    /// Calls that were refused or stopped, after each of which everything was
    /// compared with the state before.
    pub refusals: u64,
    /// Working out all skipped provenance at the end.
    pub trace: Cost,
    pub(crate) seen: BTreeSet<Id>,
}
/// The value in the middle of some.
fn median<T: Ord + Copy + Default>(values: impl Iterator<Item = T>) -> T {
    let mut values: Vec<T> = values.collect();
    values.sort_unstable();
    values.get(values.len() / 2).copied().unwrap_or_default()
}
impl Report {
    pub(crate) fn new(operations: usize, results: usize) -> Self {
        Self {
            operations,
            results,
            ..Self::default()
        }
    }
    /// Whether nothing was wrong.
    pub fn is_clean(&self) -> bool {
        self.findings.is_empty()
    }
    /// Steps for which the session that may stop early examined more than the
    /// one that follows everything.
    pub fn costlier(&self) -> impl Iterator<Item = &Line> {
        let lines = self.lines.iter();
        lines.filter(|line| line.early.examined > line.full.examined)
    }
    /// Names of groups in order of appearance.
    fn groups(&self) -> Vec<&'static str> {
        let mut groups = vec![];
        for line in &self.lines {
            if !groups.contains(&line.group) {
                groups.push(line.group);
            }
        }
        groups
    }
}
fn micros(time: Duration) -> String {
    format!("{:.0}", time.as_secs_f64() * 1e6)
}
/// Medians for each group, and the largest peak.
impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "| Change | Steps | Behind | Changed | Examined, all | Early | Ran, all | Early \
             | µs, commit | All | Early | Cold | Plain | Peak KB, all | Early | Cold | Plain |"
        )?;
        writeln!(f, "|---|{}", "---:|".repeat(16))?;
        for group in self.groups() {
            let lines = || self.lines.iter().filter(|line| line.group == group);
            let count = |of: fn(&Line) -> u64| median(lines().map(of));
            let time = |of: fn(&Line) -> Duration| micros(median(lines().map(of)));
            let peak = |of: fn(&Line) -> usize| lines().map(of).max().unwrap_or(0) / 1000;
            write!(f, "| {group} | {} | ", lines().count())?;
            write!(f, "{} | ", count(|l| l.behind as u64))?;
            write!(f, "{} | ", count(|l| l.changed as u64))?;
            write!(f, "{} | ", count(|l| l.full.examined))?;
            write!(f, "{} | ", count(|l| l.early.examined))?;
            write!(f, "{} | ", count(|l| l.full.ran))?;
            write!(f, "{} | ", count(|l| l.early.ran))?;
            write!(f, "{} | ", time(|l| l.commit))?;
            write!(f, "{} | ", time(|l| l.full.time))?;
            write!(f, "{} | ", time(|l| l.early.time))?;
            write!(f, "{} | ", time(|l| l.cold.time))?;
            write!(f, "{} | ", time(|l| l.plain.time))?;
            write!(f, "{} | ", peak(|l| l.full.peak))?;
            write!(f, "{} | ", peak(|l| l.early.peak))?;
            write!(f, "{} | ", peak(|l| l.cold.peak))?;
            writeln!(f, "{} |", peak(|l| l.plain.peak))?;
        }
        writeln!(f)?;
        writeln!(
            f,
            "{} operations, {} KB of results. {} steps, {} of them tried and taken back, \
             and {} calls refused or stopped.",
            self.operations,
            self.results / 1000,
            self.lines.len(),
            self.probes,
            self.refusals
        )?;
        writeln!(
            f,
            "Compared: {} values byte for byte, {} causes, {} kept provenances and {} worked \
             out. Working out all at the end took {} µs.",
            self.values,
            self.causes,
            self.provenances,
            self.found,
            micros(self.trace.time)
        )?;
        let costlier: BTreeSet<_> = self.costlier().map(|line| line.group).collect();
        writeln!(
            f,
            "Steps that examined more with early stopping: {} {costlier:?}",
            self.costlier().count()
        )?;
        write!(f, "Findings: {}", self.findings.len())
    }
}
