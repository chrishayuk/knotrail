//! The formula of the trained learner, against differences of the loss itself.
#[path = "../examples/trained_learner/gradient.rs"]
#[allow(dead_code)]
mod gradient;
#[path = "../src/model.rs"]
#[allow(dead_code)]
mod model;
#[path = "../src/random.rs"]
#[allow(dead_code)]
mod random;
#[path = "../src/weights.rs"]
#[allow(dead_code)]
mod weights;

use knotrail_qualify::Outcome;
use model::{backend, Model};
use std::{env, fs, process};

/// The loss for a row, in 64 bits throughout and by the definition alone.
fn loss(model: &Model, x: &[f64], token: usize) -> f64 {
    let n = x.len() as f64;
    let mean = x.iter().sum::<f64>() / n;
    let variance = x.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n;
    let deviation = (variance + model.shape().epsilon).sqrt();
    let normed = |j: usize| f64::from(model.last_gain()[j]) * (x[j] - mean) / deviation;
    // The bias of the norm is what the model gives for a row that is all equal.
    let bias = model
        .norm(2 * model.shape().is_local.len(), &vec![0.0; x.len()])
        .unwrap();
    let lines = model.table().chunks(x.len());
    let score = |line: &[f32]| -> f64 {
        let each = line.iter().enumerate();
        each.map(|(j, w)| f64::from(*w) * (normed(j) + f64::from(bias[j])))
            .sum()
    };
    let scores: Vec<f64> = lines.map(score).collect();
    scores.iter().map(|s| s.exp()).sum::<f64>().ln() - scores[token]
}
#[test]
fn the_slope_is_that_of_the_loss() -> Outcome<()> {
    let directory = env::temp_dir().join(format!("knotrail-slope-{}", process::id()));
    fs::create_dir(&directory)?;
    let made = random::checkpoint(&directory, 32).and_then(|()| weights::read(&directory));
    fs::remove_dir_all(&directory)?;
    let (weights, bytes) = made?;
    let model = Model::new(weights, &bytes, backend("reference").ok_or("no backend")?);
    let parts: Vec<Vec<f32>> = (3..7)
        .map(|token| model.token(token))
        .collect::<Result<_, _>>()?;
    let parts: Vec<&[f32]> = parts.iter().map(Vec::as_slice).collect();
    let row = |scales: &[f64]| -> Vec<f64> {
        let at = |j| {
            scales
                .iter()
                .zip(&parts)
                .map(|(w, part)| w * f64::from(part[j]))
                .sum()
        };
        (0..model.shape().hidden).map(at).collect()
    };
    let (scales, token) = ([1.0, 0.5, -0.75, 1.25], 9);
    let x: Vec<f32> = row(&scales).iter().map(|x| *x as f32).collect();
    let scores = model.scores(&model.norm(2 * model.shape().is_local.len(), &x)?)?;
    let (found, slope) = gradient::error(&scores, token)?;
    assert!((found - loss(&model, &row(&scales), token)).abs() < 1e-4);
    let slopes = gradient::at_scales(&gradient::behind(&model, &x, &slope), &parts);
    for (n, slope) in slopes.iter().enumerate() {
        let near = |by: f64| {
            let mut scales = scales;
            scales[n] += by;
            loss(&model, &row(&scales), token)
        };
        let measured = (near(1e-5) - near(-1e-5)) / 2e-5;
        assert!(
            (slope - measured).abs() < 1e-4 * measured.abs().max(1.0),
            "{slope} is not {measured}"
        );
    }
    Ok(())
}
