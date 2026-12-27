//! The formula of the trained learner, against differences of the loss itself,
//! and its steps against the loss that they are taken to lower.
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
use std::{
    env, fs, process,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};

const SCALES: [f64; 4] = [1.0, 0.5, -0.75, 1.25];
const TOKEN: usize = 9;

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
/// A small model of random weights, and four rows that a readout adds up.
fn model_and_parts() -> Outcome<(Model, Vec<Vec<f32>>)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = format!(
        "knotrail-slope-{}-{}",
        process::id(),
        NEXT.fetch_add(1, Relaxed)
    );
    let directory = env::temp_dir().join(name);
    fs::create_dir(&directory)?;
    let made = random::checkpoint(&directory, 32).and_then(|()| weights::read(&directory));
    fs::remove_dir_all(&directory)?;
    let (weights, bytes) = made?;
    let model = Model::new(weights, &bytes, backend("reference").ok_or("no backend")?);
    let parts = (3..7)
        .map(|token| model.token(token))
        .collect::<Result<_, _>>()?;
    Ok((model, parts))
}
/// The sum of the parts, each times its scale.
fn row(model: &Model, parts: &[Vec<f32>], scales: &[f64]) -> Vec<f64> {
    let at = |j| {
        let terms = scales.iter().zip(parts);
        terms.map(|(w, part)| w * f64::from(part[j])).sum()
    };
    (0..model.shape().hidden).map(at).collect()
}
type Worked = (Vec<f32>, f64, Vec<f64>, Vec<f64>);
/// The scores at the scales of this test, their loss, the slope at every score
/// and the slope at every scale, all as the learner works them out.
fn learner(model: &Model, parts: &[Vec<f32>]) -> Outcome<Worked> {
    let x: Vec<f32> = row(model, parts, &SCALES)
        .iter()
        .map(|x| *x as f32)
        .collect();
    let scores = model.scores(&model.norm(2 * model.shape().is_local.len(), &x)?)?;
    let (found, slope) = gradient::error(&scores, TOKEN)?;
    let parts: Vec<&[f32]> = parts.iter().map(Vec::as_slice).collect();
    let slopes = gradient::at_scales(&gradient::behind(model, &x, &slope), &parts);
    Ok((scores, found, slope, slopes))
}
#[test]
fn the_slope_is_that_of_the_loss() -> Outcome<()> {
    let (model, parts) = model_and_parts()?;
    let (_, found, _, slopes) = learner(&model, &parts)?;
    assert!((found - loss(&model, &row(&model, &parts, &SCALES), TOKEN)).abs() < 1e-4);
    for (n, slope) in slopes.iter().enumerate() {
        let near = |by: f64| {
            let mut scales = SCALES;
            scales[n] += by;
            loss(&model, &row(&model, &parts, &scales), TOKEN)
        };
        let measured = (near(1e-5) - near(-1e-5)) / 2e-5;
        assert!(
            (slope - measured).abs() < 1e-4 * measured.abs().max(1.0),
            "{slope} is not {measured}"
        );
    }
    Ok(())
}
/// A learner that walks uphill agrees with a reference that does the same. So
/// the step itself is tried: after it the loss must be lower.
#[test]
fn a_step_of_the_scales_lowers_the_loss() -> Outcome<()> {
    let (model, parts) = model_and_parts()?;
    let (_, _, _, slopes) = learner(&model, &parts)?;
    let before: Vec<f32> = SCALES.iter().map(|scale| *scale as f32).collect();
    let after = gradient::moved(&before, &slopes);
    assert_ne!(before, after);
    let at = |scales: &[f32]| {
        let scales: Vec<f64> = scales.iter().map(|scale| f64::from(*scale)).collect();
        loss(&model, &row(&model, &parts, &scales), TOKEN)
    };
    assert!(
        at(&after) < at(&before),
        "{} is not below {}",
        at(&after),
        at(&before)
    );
    Ok(())
}
#[test]
fn a_step_of_the_bonus_lowers_the_loss() -> Outcome<()> {
    let (model, parts) = model_and_parts()?;
    let (scores, _, slope, _) = learner(&model, &parts)?;
    // The loss with a bonus on the score of the token that was recalled.
    let with = |bonus: f32, recalled: usize| {
        let mut scores: Vec<f64> = scores.iter().map(|score| f64::from(*score)).collect();
        scores[recalled] += f64::from(bonus);
        scores.iter().map(|s| s.exp()).sum::<f64>().ln() - scores[TOKEN]
    };
    // Recalled rightly, and wrongly.
    for recalled in [TOKEN, TOKEN + 1] {
        let before = 0.25;
        let after = gradient::moved_bonus(&[before], slope[recalled])[0];
        assert_ne!(before, after);
        let (was, is) = (with(before, recalled), with(after, recalled));
        assert!(is < was, "{is} is not below {was} for {recalled}");
    }
    Ok(())
}
