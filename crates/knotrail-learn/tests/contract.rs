use knotrail_learn::*;
use serde_json::json;
use std::cell::Cell;

fn plan() -> Plan {
    serde_json::from_value(
        json!({"producer":"fixed","target":"parent","start":"checkpoint","panel":"population",
        "lessons":[{"id":"one","evidence":{"digest":"ordered","rows":2},"budget":{"work":2},
        "seed":[7],"scope":{"first":"parent","other":"different"}}]}),
    )
    .unwrap()
}

struct Fake {
    fault: &'static str,
    count: Cell<usize>,
}
struct Run {
    arm: usize,
    masked: bool,
    done: bool,
}
impl Fake {
    fn new(fault: &'static str) -> Self {
        Self {
            fault,
            count: Cell::new(0),
        }
    }
}
impl Subject for Fake {
    type Run = Run;
    fn reopen(&self, _: &Plan) -> Result<Run> {
        let arm = self.count.get() + 1;
        self.count.set(arm);
        Ok(Run {
            arm,
            masked: false,
            done: false,
        })
    }
    fn inspect(&self, r: &mut Run) -> Result<Observation> {
        let mut obs = Observation {
            eligible: !r.masked,
            pin: if r.done { "next" } else { "checkpoint" }.into(),
            panel: "population".into(),
            output: "same".into(),
            detail: json!(true),
            measures: vec![],
        };
        if !r.done {
            if self.fault == "shared-panel-drift" {
                obs.measures = vec![
                    ("replaced".into(), Some(0)),
                    ("b".into(), Some(1)),
                    ("c".into(), Some(0)),
                ];
            }
            if self.fault == "leak" && r.masked {
                obs.output = "changed".into();
            }
            if self.fault == "stale" {
                obs.pin = "other".into();
            }
            if self.fault == "initial" && r.arm == 2 {
                obs.detail = json!(false);
            }
        } else {
            obs.measures = vec![
                ("a".into(), Some(0)),
                ("b".into(), Some(1)),
                ("c".into(), Some(0)),
            ];
            match self.fault {
                "population" if r.masked => obs.measures.reverse(),
                "reinstated" if r.masked => obs.eligible = true,
                "wrong-tip" => obs.pin = "unrelated".into(),
                "wrong-panel" => obs.panel = "other".into(),
                "duplicate" => obs.measures[1].0 = "a".into(),
                "restore" if r.arm == 3 => obs.output = "diverged".into(),
                "mixed" if r.masked => {
                    obs.measures[0].1 = Some(4);
                    obs.measures[1].1 = Some(-1);
                    obs.measures[2].1 = None;
                }
                _ => {}
            }
        }
        Ok(obs)
    }
    fn withhold(&self, r: &mut Run, target: &str) -> Result<String> {
        r.masked = true;
        if self.fault == "wrong-target" {
            return Ok("different".into());
        }
        Ok(target.to_owned())
    }
    fn advance(&self, r: &mut Run, lesson: &Lesson) -> Result<Step> {
        r.done = true;
        let mut used = lesson.clone();
        if r.masked && self.fault != "ignored" {
            used.scope.remove("first");
        }
        match self.fault {
            "wrong-scope" if r.masked => used.scope.clear(),
            "evidence" => used.evidence["digest"] = json!("reordered"),
            "short" => used.evidence["rows"] = json!(1),
            "work" => used.budget.clear(),
            "seed" => used.seed[0] += 1,
            _ => {}
        }
        Ok(Step {
            used,
            result: json!({"pin":"next","choice":self.fault=="decision" && r.arm==4}),
        })
    }
}
#[test]
fn zero_effect_is_measured() {
    let f = Fake::new("");
    let c = compare(&f, &plan()).unwrap();
    assert_eq!(f.count.get(), 4);
    assert_eq!(c.withheld_minus_control.equal, 3);
}
#[test]
fn gross_changes_exclude_absences() {
    let m = compare(&Fake::new("mixed"), &plan())
        .unwrap()
        .withheld_minus_control;
    assert_eq!((m.improved, m.degraded, m.lost_coverage), (1, 1, 1));
    assert_eq!((m.gross_gain, m.gross_loss, m.net), (4, 2, 2));
}
#[test]
fn rejects_wrong_scope_or_exposure() {
    let mut p = plan();
    p.target = "absent".into();
    assert!(matches!(
        compare(&Fake::new(""), &p),
        Err(Failure::Inconclusive(_))
    ));
    p.target = "parent".into();
    p.lessons[0].scope.insert("again".into(), p.target.clone());
    assert!(matches!(
        compare(&Fake::new(""), &p),
        Err(Failure::Invalid(_))
    ));
}
#[test]
fn rejects_unmatched_runs() {
    for fault in [
        "stale",
        "initial",
        "leak",
        "ignored",
        "reinstated",
        "wrong-tip",
        "wrong-panel",
        "wrong-target",
        "wrong-scope",
        "evidence",
        "short",
        "work",
        "seed",
        "population",
        "shared-panel-drift",
        "duplicate",
        "restore",
        "decision",
    ] {
        assert!(
            matches!(
                compare(&Fake::new(fault), &plan()),
                Err(Failure::Invalid(_))
            ),
            "{fault}"
        );
    }
}

#[test]
fn missing_or_duplicate_inputs_fail_before_opening() {
    let subject = Fake::new("");
    let mut p = plan();
    p.lessons.push(p.lessons[0].clone());
    assert!(matches!(compare(&subject, &p), Err(Failure::Invalid(_))));
    p.lessons.pop();
    p.lessons[0].evidence["rows"] = json!(0);
    assert!(matches!(compare(&subject, &p), Err(Failure::Invalid(_))));
    p.lessons.clear();
    assert!(matches!(compare(&subject, &p), Err(Failure::Invalid(_))));
    assert_eq!(subject.count.get(), 0);
}

#[test]
fn lineage_preserves_order_and_unrelated_opportunities() {
    let mut p = plan();
    let mut second = p.lessons[0].clone();
    second.id = "two".into();
    second.scope.remove("first");
    p.lessons.push(second);
    let pair = compare(&Fake::new(""), &p).unwrap();
    let history = pair.withheld.history().collect::<Vec<_>>();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].0.id, "one");
    assert!(!history[0].0.offers("parent"));
    assert!(history[0].0.offers("different"));
    assert_eq!(history[1].0, &p.lessons[1]);
    assert!(pair.control.history().next().unwrap().0.offers("parent"));
}
