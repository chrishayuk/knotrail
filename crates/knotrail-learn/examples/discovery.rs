//! A consumer can still execute an existing rule after losing permission to
//! use it during discovery. Only the later capability changes in this fixture.
use knotrail_learn::{compare, Lesson, Observation, Plan, Result, Step, Subject};
use serde_json::json;

struct Fixture;
struct Run {
    offered: bool,
    learned: Option<bool>,
}

fn lesson() -> Lesson {
    Lesson {
        id: "extension".into(),
        seed: vec![7],
        evidence: json!({"rows":1,"digest":"example-row-1"}),
        budget: [("candidates".into(), 1)].into(),
        scope: [("slot-1".into(), "prior".into())].into(),
    }
}

impl Subject for Fixture {
    type Run = Run;
    fn reopen(&self, _: &Plan) -> Result<Run> {
        Ok(Run {
            offered: true,
            learned: None,
        })
    }
    fn inspect(&self, run: &mut Run) -> Result<Observation> {
        let extended = run.learned == Some(true);
        Ok(Observation {
            eligible: run.offered,
            pin: if extended { "r2" } else { "r1" }.into(),
            panel: "two-cases".into(),
            output: if extended { "11" } else { "10" }.into(),
            measures: vec![
                ("original".into(), Some(1)),
                ("extension".into(), Some(i64::from(extended))),
            ],
            detail: json!({"original_executable":true}),
        })
    }
    fn withhold(&self, run: &mut Run, _: &str) -> Result<String> {
        run.offered = false;
        Ok("prior".into())
    }
    fn advance(&self, run: &mut Run, _: &Lesson) -> Result<Step> {
        let mut used = lesson();
        if !run.offered {
            used.scope.clear();
        }
        run.learned = Some(used.offers("prior"));
        Ok(Step {
            used,
            result: json!({"pin":self.inspect(run)?.pin,"trials":1}),
        })
    }
}

fn main() -> Result<()> {
    let plan = Plan {
        producer: "fixture/1".into(),
        start: "r1".into(),
        panel: "two-cases".into(),
        target: "prior".into(),
        lessons: vec![lesson()],
    };
    let pair = compare(&Fixture, &plan)?;
    assert_eq!(pair.control.ready.output, pair.withheld.ready.output);
    assert_eq!(pair.control.history().count(), 1);
    let delta = pair.withheld_minus_control;
    assert_eq!((delta.equal, delta.degraded), (1, 1));
    println!("{} unchanged, {} degraded", delta.equal, delta.degraded);
    Ok(())
}
