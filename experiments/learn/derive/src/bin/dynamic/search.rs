//! Dynamic residual index over one through four distinct sites.
use super::*;
use induce::Rule;
use native::View;
type Signature = [i64; 4];
struct Evidence<'a> {
    v: &'a View,
    inputs: Vec<Vec<i64>>,
    original: Vec<Vec<i64>>,
    residual: Vec<i64>,
}
impl Evidence<'_> {
    fn delta(&self, (index, ports): Move, r: usize) -> i64 {
        self.v.single(index, ports, &self.inputs[r]) - self.original[r][index]
    }
    fn check(&self, actions: &[Move], start: usize, c: &mut Cost) -> bool {
        c.tested += 1;
        for r in start..self.residual.len() {
            c.compared_rows += 1;
            c.site_calls += actions.len();
            let total: i64 = actions.iter().map(|&action| self.delta(action, r)).sum();
            if total != self.residual[r] {
                return false;
            }
        }
        true
    }
    fn fresh(&self, c: &mut Cost, dimensions: usize) -> Option<Vec<Move>> {
        let n = self.residual.len().min(dimensions);
        let target: Signature = std::array::from_fn(|i| if i < n { self.residual[i] } else { 0 });
        let mut singles = vec![];
        for site in 0..self.v.sites.len() {
            for e in EDITS {
                let action = (site, e);
                let sig: Signature =
                    std::array::from_fn(|i| if i < n { self.delta(action, i) } else { 0 });
                c.projection_calls += n;
                c.raw_offers += 1;
                if sig == target && self.check(&[action], n, c) {
                    return Some(vec![action]);
                }
                singles.push((action, sig));
            }
        }
        let mut table = BTreeMap::<Signature, Vec<usize>>::new();
        for (i, &(_, sig)) in singles.iter().enumerate() {
            c.probes += 1;
            let required = std::array::from_fn(|j| target[j] - sig[j]);
            if let Some(candidates) = table.get(&required) {
                for &k in candidates {
                    let a = singles[k].0;
                    let b = singles[i].0;
                    if a.0 == b.0 {
                        c.conflicts += 1;
                        continue;
                    }
                    if self.check(&[a, b], n, c) {
                        return Some(vec![a, b]);
                    }
                }
            }
            table.entry(sig).or_default().push(i);
            c.index_entries += 1;
        }
        let mut pairs = BTreeMap::<Signature, Vec<(usize, usize)>>::new();
        for (i, &(a, s)) in singles.iter().enumerate() {
            for (j, &(b, t)) in singles.iter().enumerate().skip(i + 1) {
                if a.0 == b.0 {
                    continue;
                }
                let sum = std::array::from_fn(|k| s[k] + t[k]);
                c.probes += 1;
                if let Some(ids) = table.get(&std::array::from_fn(|k| target[k] - sum[k])) {
                    for &k in ids {
                        let last = singles[k].0;
                        if last.0 <= b.0 {
                            c.conflicts += 1;
                            continue;
                        }
                        if self.check(&[a, b, last], n, c) {
                            return Some(vec![a, b, last]);
                        }
                    }
                }
                pairs.entry(sum).or_default().push((i, j));
                c.index_entries += 1;
            }
        }
        for (sum, ids) in &pairs {
            c.probes += 1;
            if let Some(others) = pairs.get(&std::array::from_fn(|k| target[k] - sum[k])) {
                for &(i, j) in ids {
                    for &(k, l) in others {
                        if singles[j].0 .0 >= singles[k].0 .0 {
                            c.conflicts += 1;
                            continue;
                        }
                        let moves = [i, j, k, l].map(|h| singles[h].0);
                        if self.check(&moves, n, c) {
                            return Some(moves.to_vec());
                        }
                    }
                }
            }
        }
        None
    }
}
pub(super) fn plan(
    v: &View,
    case: &Case,
    policy: Policy,
    rules: &[Rule],
    mut seed: u64,
    c: &mut Cost,
) -> Result<(Option<Vec<Move>>, J)> {
    let mut ev = Evidence {
        v,
        inputs: vec![],
        original: vec![],
        residual: vec![],
    };
    for (p, &y) in case.points.iter().zip(&case.answers) {
        let values = v.inputs(p)?;
        c.input_ops += values.len();
        let outputs: Vec<_> = (0..v.sites.len())
            .map(|i| v.single(i, [0, 1], &values))
            .collect();
        c.site_calls += outputs.len();
        let delta = y.checked_sub(outputs.iter().sum::<i64>()).ok_or("delta")?;
        if delta.unsigned_abs() > 1_000_000_000_000 {
            return Err("output bounds".into());
        }
        ev.inputs.push(values);
        ev.original.push(outputs);
        ev.residual.push(delta);
    }
    if ev.residual.iter().all(|r| *r == 0) {
        return Ok((None, json!({"accepted":false,"reason":"unchanged"})));
    }
    let mut offer = vec![];
    let mut fired = BTreeSet::new();
    let mut conflict = false;
    let mut reason = "unknown";
    let mut hit = false;
    let mut accepted = None;
    if !matches!(policy, Policy::Teach | Policy::Fresh | Policy::Compact) {
        if rules.is_empty() {
            return Err("requires learned rules".into());
        }

        for (i, s) in v.sites.iter().enumerate() {
            let mut keys = BTreeSet::new();
            for rule in rules {
                c.predicate_checks += 1;
                if induce::bits(s) & rule.mask != rule.value {
                    continue;
                }
                if policy == Policy::Atomic && rule.program != rules[0].program {
                    continue;
                }
                if keys.insert(rule.key) {
                    fired.insert(rule.program);
                    if let Some(p) = rule.slots {
                        offer.push((i, p))
                    }
                }
            }
            conflict |= keys.len() > 1;
            if policy == Policy::Order {
                // A score bucket is an index into the primitive catalogue. Only
                // instantiate the highest tier, never read the acquired ports.
                for key in keys {
                    c.raw_offers += 1;
                    offer.push((i, EDITS[key]));
                }
            }
        }
        if policy == Policy::Random {
            let mut sites: Vec<_> = (0..v.sites.len()).collect();
            for (i, action) in offer.iter_mut().enumerate() {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let j = i + ((seed >> 32) as usize) % (sites.len() - i);
                sites.swap(i, j);
                *action = (sites[i], EDITS[(seed as usize >> 15) % 3]);
            }
        }
        if conflict {
            reason = "ambiguous"
        } else if offer.is_empty() {
            reason = "no_match"
        } else if offer.len() > 4 {
            reason = "budget"
        } else if !ev.check(&offer, 0, c) {
            reason = "contradicted"
        } else if policy == Policy::Global {
            // A shared edit changes the identical protected reduction by the
            // same delta. One counterexample is enough to refuse it.
            reason = "protected";
        } else {
            reason = "qualified";
            hit = true;
            accepted = Some(offer.clone())
        }
    }
    let fallback = accepted.is_none()
        && matches!(
            policy,
            Policy::Fresh | Policy::Compact | Policy::Teach | Policy::Repair
        );
    if fallback {
        accepted = ev.fresh(c, if policy == Policy::Compact { 1 } else { 4 });
        if policy != Policy::Repair {
            reason = if accepted.is_some() {
                "indexed"
            } else {
                "bounded_miss"
            }
        }
    }
    if let Some(a) = accepted.as_ref() {
        c.assignments += a.len() * 2;
    }
    let receipt = json!({"proposed":offer,"invoked":fired,"prior_pass":hit,"reason":reason,"indexed":fallback,"accepted":accepted.is_some(),"actions":accepted});
    Ok((accepted, receipt))
}
