use knotrail_learn::{compare, Lesson, Observation, Plan, Result, Step, Subject};
use serde_json::json;

// The lesson: double it and add one. The learner sees two examples.
const EXAMPLES: [(i64, i64); 2] = [(3, 7), (5, 11)];

// What the learner has right now.
struct Learner {
    may_build_on_double: bool,
    learned: Option<Vec<&'static str>>,
}

fn run(rule: &[&str], number: i64) -> i64 {
    rule.iter().fold(
        number,
        |n, step| if *step == "double" { n * 2 } else { n + 1 },
    )
}

// Try short rules first, then longer ones, until one fits or the ideas run out.
fn search(steps: &[&'static str], ideas: u64) -> Option<Vec<&'static str>> {
    let mut rules = std::collections::VecDeque::from([vec![]]);
    for _ in 0..ideas {
        let rule = rules.pop_front()?;
        if EXAMPLES.iter().all(|&(n, answer)| run(&rule, n) == answer) {
            return Some(rule);
        }
        for step in steps {
            rules.push_back([&rule[..], &[*step]].concat());
        }
    }
    None
}

struct Numbers;
impl Subject for Numbers {
    type Run = Learner;

    // 1. Start again from the same place.
    fn reopen(&self, _: &Plan) -> Result<Learner> {
        Ok(Learner {
            may_build_on_double: true,
            learned: None,
        })
    }

    // 2. Ask what it knows. 1 is a right answer, 0 a wrong one, None no answer.
    fn inspect(&self, learner: &mut Learner) -> Result<Observation> {
        let new = learner.learned.as_ref().map(|rule| run(rule, 10));
        Ok(Observation {
            eligible: learner.may_build_on_double,
            pin: format!("{:?}", learner.learned),
            panel: "two questions".into(),
            output: format!("{} {new:?}", run(&["double"], 4)),
            measures: vec![
                ("double 4".into(), Some((run(&["double"], 4) == 8).into())),
                (
                    "double 10 and add one".into(),
                    new.map(|n| (n == 21).into()),
                ),
            ],
            detail: json!(null),
        })
    }

    // 3. It can still double. It just can't use that to learn.
    fn withhold(&self, learner: &mut Learner, _: &str) -> Result<String> {
        learner.may_build_on_double = false;
        Ok("double".into())
    }

    // 4. Teach it, and say what it used.
    fn advance(&self, learner: &mut Learner, lesson: &Lesson) -> Result<Step> {
        let mut used = lesson.clone();
        let mut steps = vec!["add one", "double"];
        if !learner.may_build_on_double {
            used.scope.clear();
            steps.pop();
        }
        learner.learned = search(&steps, lesson.budget["ideas"]);
        Ok(Step {
            used,
            result: json!({ "pin": format!("{:?}", learner.learned) }),
        })
    }
}

fn main() -> Result<()> {
    let plan = Plan {
        producer: "my first experiment".into(),
        start: "None".into(),
        panel: "two questions".into(),
        target: "double".into(),
        lessons: vec![Lesson {
            id: "double and add one".into(),
            seed: vec![0],
            evidence: json!({ "rows": EXAMPLES.len(), "digest": format!("{EXAMPLES:?}") }),
            budget: [("ideas".into(), 20)].into(),
            scope: [("a step".into(), "double".into())].into(),
        }],
    };
    let result = compare(&Numbers, &plan)?;
    println!("May build on doubling: {}", result.control.end.pin);
    println!("May not:               {}", result.withheld.end.pin);
    Ok(())
}
