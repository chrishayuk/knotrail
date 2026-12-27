//! The whole scenario on a model with random weights.
use super::*;
use crate::{
    random::{checkpoint, LAYERS},
    whole::Scratch,
};

const TOKENS: [usize; 9] = [5, 9, 700, 12, 5, 31, 700, 1_599, 0];

#[test]
fn a_small_model_goes_through_everything() -> Outcome<()> {
    let directory = Scratch::new("model")?;
    checkpoint(&directory.0, 32)?;
    let (weights, bytes) = weights::read(&directory.0)?;
    let backend = model::backend("reference").ok_or(USAGE)?;
    let model = Arc::new(Model::new(weights, &bytes, backend));
    let plan = Plan {
        layers: LAYERS,
        positions: TOKENS.len(),
    };
    assert_eq!([0, 1, 2].map(|layer| model.sees_from(layer, 7)), [0, 5, 0]);
    let make = || Program {
        model: model.clone(),
        dependence: Dependence::Value,
    };
    let subject = Subject {
        operations: &make,
        codec: &|| Rows,
        graph: plan.declare(&model, &TOKENS)?,
        observed: vec![],
        options: options(),
    };
    let mut all = Qualification::new(subject)?;
    let own = model::backend("reference").ok_or(USAGE)?;
    let (larql, _) = whole::run(&directory.0, &own, &TOKENS)?;
    for other in [straight(&model, &TOKENS)?, larql] {
        let (same, compared) = agree(&all, &plan, &other);
        assert_eq!(same, compared);
    }
    scenario::exchange_all(&mut all, &plan)?;
    scenario::hide_and_show(&mut all, &plan, &TOKENS)?;
    scenario::change_values(&mut all, &plan, &TOKENS)?;
    scenario::refuse(&mut all, &plan)?;
    scenario::audit(&mut all, &plan)?;
    scenario::intervene(&mut all, &plan, &mut Dice(SEED), 40)?;
    let report = all.finish()?;
    println!("{report}");
    assert!(report.is_clean(), "{:?}", report.findings.first());
    Ok(())
}
