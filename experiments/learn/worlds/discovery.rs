//! A bounded search over executable projections. Eligibility affects order only.
use super::{json, learn, lesson, Cases, Json, Row, Stream, WIDTH};
use knotrail_learn::{compare, qualify, Lesson, Observation, Plan, Result, Step, Subject};

pub struct Search {
    prior: usize,
    rows: [Row; 2],
    truth: usize,
    limit: usize,
    executable: bool,
    seed: u64,
}
pub struct Run {
    promoted: bool,
    acquired: Option<usize>,
}
impl Search {
    pub fn new(seed: u64, limit: usize, executable: bool, stale: bool) -> Self {
        let prior = learn(&lesson(3, seed % 100)).unwrap();
        Self {
            prior,
            rows: lesson(if stale { 0 } else { 3 }, 500),
            truth: if stale { 0 } else { 3 },
            limit,
            executable,
            seed,
        }
    }
    fn lesson(&self, promoted: bool) -> Lesson {
        let mut scope = std::collections::BTreeMap::new();
        if promoted {
            scope.insert("first".into(), format!("slot-{}", self.prior));
        }
        Lesson {
            id: "next".into(),
            seed: vec![self.seed],
            evidence: json!({"rows":self.rows.len(),"digest":super::hex(knotrail::pin(&serde_json::to_vec(&self.rows).unwrap()))}),
            scope,
            budget: [("candidates".into(), self.limit as u64)].into(),
        }
    }
    pub fn plan(&self) -> Plan {
        let lesson = self.lesson(true);
        Plan {
            producer: "projection-search/1".into(),
            start: self.pin(None),
            target: lesson.scope["first"].clone(),
            panel: "old-and-new/1".into(),
            lessons: vec![lesson],
        }
    }
    fn pin(&self, new: Option<usize>) -> String {
        format!("{}-{}-{}-{new:?}", self.seed, self.prior, self.executable)
    }
}

impl Subject for Search {
    type Run = Run;
    fn reopen(&self, _: &Plan) -> Result<Run> {
        Ok(Run {
            promoted: true,
            acquired: None,
        })
    }
    fn inspect(&self, r: &mut Run) -> Result<Observation> {
        let inputs = [41, 43, 47, 53];
        let old = self.executable.then_some(inputs[self.prior]);
        let new = r.acquired.map(|i| inputs[i]);
        let oracle = self.truth;
        Ok(Observation {
            eligible: r.promoted,
            pin: self.pin(r.acquired),
            panel: "old-and-new/1".into(),
            output: format!("{old:?}/{new:?}"),
            measures: vec![
                ("old".into(), old.map(|v| i64::from(v == 53))),
                ("new".into(), Some(i64::from(new == Some(inputs[oracle])))),
            ],
            detail: json!({"execution":self.executable,"prior":self.prior}),
        })
    }
    fn withhold(&self, r: &mut Run, target: &str) -> Result<String> {
        let actual = format!("slot-{}", self.prior);
        assert_eq!(target, actual);
        r.promoted = false;
        Ok(actual)
    }
    fn advance(&self, r: &mut Run, _: &Lesson) -> Result<Step> {
        let mut order = [0, 1, 2, 3];
        if r.promoted {
            order[..=self.prior].rotate_right(1);
        }
        let mut tried = Vec::new();
        for &candidate in order.iter().take(self.limit) {
            tried.push(candidate);
            // Every trial consumes the full ordered panel, even after a mismatch.
            let mut fits = true;
            for (xs, y) in &self.rows {
                fits &= xs[candidate] == *y;
            }
            if fits {
                r.acquired = Some(candidate);
                break;
            }
        }
        Ok(Step {
            used: self.lesson(r.promoted),
            result: json!({"pin":self.pin(r.acquired),
            "row_checks":tried.len()*self.rows.len(),"tried":tried,"selected":r.acquired}),
        })
    }
}

pub fn run(seed: u64) -> [Json; 5] {
    let run = |limit, authority, stale| {
        let s = Search::new(seed, limit, authority, stale);
        compare(&s, &s.plan()).unwrap()
    };
    let full = run(WIDTH, true, false);
    let short = run(1, true, false);
    let provisional = run(1, false, false);
    let stale = run(1, true, true);
    let recovered = run(2, true, true);
    let counts = |t: &knotrail_learn::Trace| t.steps[0].result["tried"].as_array().unwrap().len();
    assert_eq!((counts(&full.control), counts(&full.withheld)), (1, 4));
    assert_eq!(full.control.end, short.control.end);
    assert_eq!(full.control.end.output, full.withheld.end.output);
    assert_eq!(short.withheld_minus_control.degraded, 1);
    assert_eq!(short.withheld_minus_control.equal, 1);
    assert_eq!(stale.withheld_minus_control.improved, 1);
    assert_eq!(recovered.control.end.output, stale.withheld.end.output);
    let mut states = vec![];
    for pair in [&short, &provisional] {
        assert_eq!(pair.control.initial.output, pair.withheld.ready.output);
        assert_eq!(pair.withheld_minus_control.degraded, 1);
        for arm in [&pair.control, &pair.withheld] {
            let old = arm.ready.measures[0].1;
            assert_eq!(old.is_some(), arm.ready.detail["execution"]);
            assert_eq!(arm.end.measures[1].1, Some(i64::from(arm.ready.eligible)));
            states.push(
                json!({"executes":old.is_some(),"promoted":arm.ready.eligible,
                "new_hit":arm.end.measures[1].1}),
            );
        }
    }
    let mut acquired = 0;
    for i in 0..WIDTH {
        let slot = learn(&lesson(i, 11)).unwrap();
        let unseen = [103, 104, 105, 106];
        acquired += usize::from(unseen[slot] == unseen[i]);
    }
    assert_eq!(acquired, WIDTH);
    [
        json!({"identified":acquired,"observations_per_rule":2}),
        json!({"with_prior":counts(&full.control),"without":counts(&full.withheld),
            "saved":counts(&full.withheld)-counts(&full.control)}),
        json!(states),
        json!({"budget":1,"withheld_minus_control":short.withheld_minus_control,
            "restored":short.control_replay_exact,"repeated":short.withheld_replay_exact}),
        json!({"stale_minus_fresh":-stale.withheld_minus_control.net,
            "retry":recovered.control.steps[0].result["tried"],"recovered":recovered.control.end.measures[1].1}),
    ]
}

pub fn retention(rng: &mut Stream) -> [Json; 2] {
    // Distinct operating contexts. The new specialist is good globally but
    // overwriting the old one breaks an entire, less common context.
    let old = rng.index(WIDTH);
    let new = (old + 1 + rng.index(WIDTH - 1)) % WIDTH;
    let prior = learn(&lesson(old, 0)).unwrap();
    let acquired = learn(&lesson(new, 100)).unwrap();
    let panel: Vec<_> = (0..16)
        .map(|i| {
            let start = rng.next();
            let xs = [start, start + 1, start + 2, start + 3];
            (i < 5, xs, xs[if i < 5 { old } else { new }])
        })
        .collect();
    let score = |route: &dyn Fn(bool) -> usize| -> Cases {
        panel
            .iter()
            .enumerate()
            .map(|(i, (legacy, xs, y))| (i.to_string(), Some(i64::from(xs[route(*legacy)] == *y))))
            .collect()
    };
    let initial = score(&|_| prior);
    let replaced = score(&|_| acquired);
    let separate = score(&|legacy| if legacy { prior } else { acquired });
    let change = qualify(&initial, &replaced).unwrap();
    let protected = qualify(&initial, &separate).unwrap();
    assert_eq!((change.improved, change.degraded, change.net), (11, 5, 6));
    assert_eq!((protected.improved, protected.degraded), (11, 0));
    [json!(change), json!(protected)]
}
