//! A contract that allows results to differ a little, and says how much.
use crate::{check::Tick, ops::Wider};
use knotrail::{
    compute::{Limits, Operations, Session},
    ordered2::Graph,
    snapshot::{pin, Id, Pin},
    substitution::{Contract, Part, Verdict},
};

/// Leads what a version is the digest of.
const VERSION: &[u8] = b"knotrail/qualify/larql/within/1";

/// Accepts a replacement if no number of the named results is further from the
/// original's than the tolerance, after each observation.
pub struct Within<F> {
    pub operations: F,
    pub limits: Limits,
    pub observations: Vec<Tick>,
    /// Occurrences whose rows are compared.
    pub results: Vec<Id>,
    /// The largest difference allowed between two numbers.
    pub tolerance: f32,
}
/// The rows of the results, tick by tick.
pub type Rows = Vec<Vec<Vec<f32>>>;

/// The largest difference between two numbers at the same place. None if the
/// shapes differ or something is not a number.
pub fn furthest(a: &Rows, b: &Rows) -> Option<f32> {
    let rows = || [a, b].map(|side| side.iter().flatten());
    let is_same_shape = a.len() == b.len() && {
        let [a, b] = rows();
        a.map(Vec::len).eq(b.map(Vec::len))
    };
    let [a, b] = rows();
    let apart = a.flatten().zip(b.flatten()).map(|(a, b)| (a - b).abs());
    let most = apart.fold(0.0, |most: f32, next| match next.is_nan() {
        true => f32::NAN,
        false => most.max(next),
    });
    (is_same_shape && !most.is_nan()).then_some(most)
}
impl<F: Fn() -> Wider> Contract for Within<F> {
    type Evidence = Rows;
    type Error = String;
    fn version(&self) -> Pin {
        let ops = (self.operations)();
        let mut bytes = [VERSION, &ops.version()[..]].concat();
        bytes.extend(self.tolerance.to_bits().to_le_bytes());
        let number = |bytes: &mut Vec<u8>, n: u64| bytes.extend(n.to_le_bytes());
        number(&mut bytes, self.results.len() as u64);
        self.results.iter().for_each(|id| number(&mut bytes, *id));
        for tick in &self.observations {
            number(&mut bytes, tick.len() as u64);
            for (id, row) in tick {
                number(&mut bytes, *id);
                bytes.extend(ops.identity(row));
            }
        }
        pin(&bytes)
    }
    fn observe(&self, graph: &Graph<'_>, _: &Part) -> Result<Rows, String> {
        let said = |e: &dyn std::fmt::Debug| format!("{e:?}");
        let mut session =
            Session::new((self.operations)(), graph, self.limits).map_err(|e| said(&e))?;
        let mut seen = vec![];
        for (tick, values) in (0..).zip(&self.observations) {
            let values = values.iter().cloned();
            session.observe(graph, values).map_err(|e| said(&e))?;
            let row = |id: &Id| session.value(tick, *id).cloned().ok_or("no result");
            seen.push(self.results.iter().map(row).collect::<Result<_, _>>()?);
        }
        Ok(seen)
    }
    fn judge(&self, original: &Rows, candidate: &Rows) -> Verdict {
        if original.iter().flatten().next().is_none() {
            return Verdict::Insufficient("nothing was compared".into());
        }
        match furthest(original, candidate) {
            Some(most) if most <= self.tolerance => Verdict::Accepted,
            _ => Verdict::Rejected,
        }
    }
    fn encode(&self, evidence: &Rows) -> Vec<u8> {
        let mut bytes = vec![];
        for tick in evidence {
            bytes.extend((tick.len() as u64).to_le_bytes());
            for row in tick {
                bytes.extend((row.len() as u64).to_le_bytes());
                bytes.extend(row.iter().flat_map(|n| n.to_bits().to_le_bytes()));
            }
        }
        bytes
    }
}
