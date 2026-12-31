//! Measurements of all alternatives are excluded from the primary decision.
use super::*;
pub(super) fn choose(
    e: &Episode,
    baseline: &[i64],
    lib: &library::Library,
    policy: Policy,
    limit: usize,
    mut seed: u64,
) -> Result<(Option<Wiring>, J)> {
    let mut probes = vec![0u64; 3];
    let mismatch = baseline
        .iter()
        .zip(&e.labels)
        .map(|(a, b)| a != b)
        .collect::<Vec<_>>();
    let errors = mismatch.iter().filter(|v| **v).count();
    for (&x, &wrong) in e.inputs.iter().zip(&mismatch) {
        if !wrong {
            continue;
        }
        for k in 0..3 {
            probes[k] += u64::from(x[k] == x[(k + 1) % 3]);
        }
    }
    let mut features = vec![e.cue, e.shared as u64, errors as u64];
    features.extend(probes);
    let catalogue = library::all();
    let mut order = (0..catalogue.len()).collect::<Vec<_>>();
    let rule = |key| lib.rules.iter().find(|r| r.key == key);
    if policy == Policy::Random {
        for i in (1..order.len()).rev() {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            order.swap(i, ((seed >> 32) as usize) % (i + 1));
        }
    } else if matches!(
        policy,
        Policy::Apply
            | Policy::Order
            | Policy::Frequency
            | Policy::Atomic
            | Policy::Fused
            | Policy::Guard
            | Policy::Global
    ) {
        if lib.rules.is_empty() {
            return Err("prior required".into());
        }
        order.sort_by_key(|&key| {
            let (matched, total) = rule(key).map_or((0, 0), |r| {
                (
                    *r.context.get(&e.cue).unwrap_or(&0),
                    r.context.values().sum::<usize>(),
                )
            });
            std::cmp::Reverse((
                if policy == Policy::Frequency {
                    0
                } else {
                    matched
                },
                total,
            ))
        });
    }
    let mut checks = 0;
    let mut pruned = vec![];
    if policy == Policy::Fast {
        // A permutation leaving an input unchanged cannot fix a mismatch.
        order.retain(|k| {
            for (row, &x) in e.inputs.iter().enumerate() {
                if mismatch[row] {
                    checks += 1;
                    if apply(catalogue[*k], x) == x {
                        pruned.push(*k);
                        return false;
                    }
                }
            }
            true
        });
    }
    if policy == Policy::Atomic {
        order.retain(|&k| rule(k).is_some_and(|r| r.parents.is_empty()));
    }
    let mut demand_order = (0..e.labels.len()).collect::<Vec<_>>();
    if policy == Policy::Fast {
        demand_order.sort_by_key(|&j| {
            (
                !mismatch[j],
                e.inputs[j].iter().collect::<BTreeSet<_>>().len() != 3,
            )
        });
    }
    let mut work = baseline.len();
    let mut trials = vec![];
    let mut fits = 0;
    if policy == Policy::Guard && limit != 5 {
        return Err("guard requires all five offers".into());
    }
    let mut selected = J::Null;
    let mut chosen = None;
    let mut slots = 0;
    let mut executed = 0;
    let mut stopping = "budget";
    for &key in order.iter().take(limit) {
        let r = rule(key);
        let instructions = r.map_or(&[][..], |v| v.instructions.as_slice());
        let inherited = !instructions.is_empty();
        let mut w = SAME;
        let mut chain = vec![];
        if inherited {
            for &operation in instructions {
                w = apply(operation, w);
                chain.push(w);
                executed += 1;
                slots += 3;
            }
            if w != catalogue[key] {
                return Err("edit does not match stable offer identity".into());
            }
        } else {
            w = catalogue[key];
            slots += 3;
        }
        let mut n = 0;
        let mut pass = true;
        for &j in &demand_order {
            let output = compute(&e.vocabulary, apply(w, e.inputs[j]))?;
            n += 1;
            if output != e.labels[j] {
                pass = false;
                break;
            }
        }
        let collision = pass && policy == Policy::Global && e.shared;
        if collision {
            for (&x, &expected) in e.inputs.iter().zip(baseline) {
                n += 1;
                if compute(&e.vocabulary, apply(w, x))? != expected {
                    pass = false;
                    break;
                }
            }
        }
        work += n;
        let receipt = json!({"key":key,"program":if inherited{r.map(|v|v.program)}else{None},"wiring":w,"chain":chain,"work":n,"protected_conflict":collision,"pass":pass});
        trials.push(receipt.clone());
        if pass {
            fits += 1;
            selected = receipt;
            chosen = Some(w);
            stopping = "fit";
            if policy != Policy::Guard {
                break;
            }
        }
    }
    if chosen.is_none() && order.len() <= limit {
        stopping = "exhausted_offers";
    }
    if fits > 1 {
        stopping = "ambiguous";
        selected = J::Null;
        chosen = None;
    }
    // Separate exhaustive diagnostic, never visible during ranking or fitting.
    let mut offline = vec![];
    for (key, &w) in catalogue.iter().enumerate() {
        let mut good = 0;
        let mut bad = 0;
        for (j, &x) in e.inputs.iter().enumerate() {
            let fit = compute(&e.vocabulary, apply(w, x))? == e.labels[j];
            good += usize::from(fit && mismatch[j]);
            bad += usize::from(!fit && !mismatch[j]);
        }
        offline.push(json!({"arm":key,"success":good==errors&&bad==0,"gains":good,"losses":bad,"visits":e.inputs.len()}));
    }
    Ok((
        chosen,
        json!({"selected":selected,"features":features,"rank":order,"pruned":pruned,"filter_checks":checks,"work":work,"trials":trials,"executed":executed,"slots":slots,"reason":stopping,"diagnostics":offline}),
    ))
}
