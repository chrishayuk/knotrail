//! How wrong a prediction was, and which way to move the weights.
//!
//! With the scores s, p = softmax(s) and the token t that came, the loss is
//! -ln p[t], and its slope at score v is e[v] = p[v] - (v = t).
//!
//! The scores are E n, with the table of tokens E and the normed row
//! n = g (x - mean) / d + b, where d is the root of the variance plus epsilon.
//! With u[j] = g[j] sum over v of e[v] E[v, j] and z = (x - mean) / d, the slope at
//! x is (u - mean(u) - z mean(u z)) / d.
//!
//! x is the sum of w[i] c[i], so the slope at w[i] is that at x times c[i]. The
//! slope at the weight of the bonus is e at the token that was recalled.
use crate::model::Model;

/// How far one token moves the scales at most.
const SCALE_RATE: f64 = 0.02;
const BONUS_RATE: f64 = 1.0;

/// The loss, and its slope at every score.
pub fn error(scores: &[f32], token: usize) -> Result<(f64, Vec<f64>), String> {
    let most = f64::from(scores.iter().copied().fold(f32::MIN, f32::max));
    let mut slope: Vec<f64> = scores
        .iter()
        .map(|s| (f64::from(*s) - most).exp())
        .collect();
    let total: f64 = slope.iter().sum();
    slope.iter_mut().for_each(|p| *p /= total);
    let came = slope.get_mut(token).ok_or(format!("no token {token}"))?;
    *came -= 1.0;
    let loss = total.ln() - (f64::from(scores[token]) - most);
    Ok((loss, slope))
}
/// The slope of the loss at the row before the last norm.
pub fn behind(model: &Model, x: &[f32], slope: &[f64]) -> Vec<f64> {
    let width = x.len();
    let mut u = vec![0.0; width];
    for (e, line) in slope.iter().zip(model.table().chunks_exact(width)) {
        for (sum, w) in u.iter_mut().zip(line) {
            *sum += e * f64::from(*w);
        }
    }
    for (u, gain) in u.iter_mut().zip(model.last_gain()) {
        *u *= f64::from(*gain);
    }
    let mean = |of: &[f64]| of.iter().sum::<f64>() / width as f64;
    let x: Vec<f64> = x.iter().map(|x| f64::from(*x)).collect();
    let center = mean(&x);
    let square: Vec<f64> = x.iter().map(|x| (x - center) * (x - center)).collect();
    let deviation = (mean(&square) + model.shape().epsilon).sqrt();
    let z: Vec<f64> = x.iter().map(|x| (x - center) / deviation).collect();
    let along: Vec<f64> = u.iter().zip(&z).map(|(u, z)| u * z).collect();
    let (level, tilt) = (mean(&u), mean(&along));
    let out = u
        .iter()
        .zip(&z)
        .map(|(u, z)| (u - level - z * tilt) / deviation);
    out.collect()
}
/// The slope at each scale, from what each part had given.
pub fn at_scales(at_row: &[f64], parts: &[&[f32]]) -> Vec<f64> {
    let each = parts.iter().map(|part| {
        let products = at_row.iter().zip(*part).map(|(d, c)| d * f64::from(*c));
        products.sum()
    });
    each.collect()
}
/// One step downhill. A slope longer than one counts as one.
pub fn moved(scales: &[f32], slopes: &[f64]) -> Vec<f32> {
    let length = slopes.iter().map(|s| s * s).sum::<f64>().sqrt();
    let rate = SCALE_RATE / length.max(1.0);
    let moved = scales.iter().zip(slopes);
    moved
        .map(|(w, s)| (f64::from(*w) - rate * s) as f32)
        .collect()
}
pub fn moved_bonus(weights: &[f32], slope: f64) -> Vec<f32> {
    let moved = weights.iter().map(|w| f64::from(*w) - BONUS_RATE * slope);
    moved.map(|w| w as f32).collect()
}
