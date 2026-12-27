//! What this consumer calls close enough: no number of a row is further from the
//! original's than a tolerance. The arithmetic is here, not in the engine.
use crate::ops::Wider;
use knotrail::substitution::{Agreement, Panel, Terms, Tolerant};

/// Changes whenever the comparison below does.
const VERSION: u64 = 1;

type Row = Vec<f32>;
/// The same for every point: scores and rows inside the model alike.
fn apart(a: &Row, b: &Row) -> Option<f64> {
    let pairs = a.iter().zip(b);
    let most = pairs.map(|(a, b)| (f64::from(*a) - f64::from(*b)).abs());
    // Not a number stays that, where a maximum would drop it.
    let most = most.fold(0.0, |most: f64, next| match next > most || next.is_nan() {
        true => next,
        false => most,
    });
    (a.len() == b.len()).then_some(most)
}
/// The panel, with a tolerance for every row that it compares.
pub fn within<F: Fn() -> Wider>(
    panel: Panel<Wider, F>,
    tolerance: f64,
) -> Tolerant<Wider, F, impl Fn(&Row, &Row) -> Agreement> {
    Tolerant {
        panel,
        terms: Terms {
            name: format!("every number of every row within {tolerance}"),
            version: VERSION,
        },
        agree: move |a: &Row, b: &Row| {
            let difference = apart(a, b);
            Agreement {
                is_within: difference.is_some_and(|by| by <= tolerance),
                difference,
            }
        },
    }
}
