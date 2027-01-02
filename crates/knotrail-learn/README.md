# Knotrail Learn

This local 0.2 alpha adds [native decision history](HISTORY.md) and [computational diversity measurements](DIVERSITY.md). The following comparison examples also describe the released 0.1 API.

**Knotrail Learn is a free Rust library that tests how something a program already knows changes what it can learn next.**

It teaches a program the same lesson twice, from the same starting point. The second time, the program may not build on one thing it knows. It still knows that thing and can still use it. Then the library compares what was learned.

A test score tells you what a program knows today. It doesn't tell you which of the things it knows will help it learn tomorrow, or get in the way.

A **learner** is any program that gets better from examples, like one that spots spam, suggests films or plays a game. You don't need one to start: the first example below brings its own.

To see it work before you install anything, [run the experiment in your browser](https://knotrail.org/learn).

This is the local 0.2.0-alpha.1 engineering preview for Knotrail 0.10.2. Registry installation still uses the published version. For this preview, use a local path dependency.

The preview adds independent execution and promotion permissions, commit-scoped acquisition records, transitive evidence separation and paired outcomes in [evidence](crate::evidence). Incomplete information produces an unknown result. A disjoint result depends on truthful declarations of upstream dependencies and common origin IDs across folds. Use separate records for label-producing policies and deployed policies. Report permission, invocation, changed behaviour and both utility horizons independently. Execution dependencies remain available through Core.

[investigation](crate::investigation) indexes a finite candidate panel. Supply the panel identity, prior observations, permitted probes, prices and available budget. It reports candidate disagreements without choosing or authorising a question. Indexes are transient and must be rebuilt on panel changes. Limits are 4,096 candidates, 2,048 probes and 8,388,608 mask words. Agreement remains relative to the supplied vocabulary. Neither the arithmetic grammar nor contextual ranking policy ships here.

## Start here

```sh
cargo new first-experiment
cd first-experiment
cargo add knotrail-learn serde_json
```

Put this in `src/main.rs`. Its learner can double a number. The lesson is to double a number and add one.

```rust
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
```

```text
$ cargo run
May build on doubling: Some(["double", "add one"])
May not:               None
```

Both can still double a number. Only the one that may build on doubling learned the new rule. The same program is in [examples/first.rs](https://github.com/chrishayuk/knotrail/blob/main/crates/knotrail-learn/examples/first.rs).

## Use your own learner

It has to be a program that you can stop from building on one thing it knows. You write four functions for it.

| Function | What it does |
|---|---|
| `reopen` | Starts again from the same saved state, on its own |
| `inspect` | Asks it the same questions, without teaching it anything |
| `withhold` | Stops it building on one thing. It still knows that thing |
| `advance` | Teaches it one lesson, and reports what it really used |

`compare` does the rest. It runs both, checks that only one thing was different, and runs both again to be sure.

### The rules in full

1. Supply a `Plan` identifying the producer and protocol, immutable start, ordered panel, discovery source and ordered lessons. Each lesson specifies seeds, budget, evidence and offers. Scope keys identify offers, values identify sources. The target may occur once per lesson and must appear somewhere.
2. Implement `Subject` with an isolated session per `reopen`. Read actual observations in `inspect`. In `withhold`, remove only discovery eligibility for the designated source. All measured execution outputs and other starting observations must stay identical. The assigned eligibility must hold through the final observation. If baseline scores are available, preserve their ordered case identities through the final assessment. Use an empty baseline vector when only final scores are available.
3. In `advance`, return a `Step` describing consumed inputs, observed opportunities and deterministic results. Include ordered evidence identity in `evidence.digest`, a positive count in `evidence.rows`, and resulting revision in `result.pin`. Report actual work separately from budget limits in the decision record. Keep wall times outside the deterministic trace.
4. Call `compare(&subject, &plan)`. The coordinator runs control and withheld histories, reopens the original for an independent restoration run, then repeats the withheld arm. Each complete trace must match its replay. An absent target is inconclusive. Protocol drift fails the comparison.

Inspect acquisition lineage with `Trace::history()` and discovery eligibility with `Lesson::offers(source)`. Eligibility, execution authority and measured effect are independent. A source being offered alone establishes no causal contribution.

## Kinds of learning

Learning isn't one thing. These are kinds that you can test, with what small learners did in [Knotrail's own benchmark](https://github.com/chrishayuk/knotrail/blob/d2644a26/experiments/learn/BENCHMARKS.md).

| Kind | What it means | What happened |
|---|---|---|
| Finding a rule | Work it out from examples | Found 4 of 4, from two examples each |
| Building on it | Use something you know to learn the next thing sooner | 1 try with an earlier answer, 4 without |
| Learning without forgetting | Learn something new and keep what you could do before | Replacing a skill gained 11 cases and lost 5. Keeping both lost none, when told which to use |
| Changing your mind | Notice that an old favourite no longer works | Right on the second idea |
| Remembering the right things | Keep a short summary that still works when the facts change | Four totals got 0 of 400 later questions wrong. One total got 77 wrong |
| Using it somewhere new | Apply a rule in a place it has never seen | Right at 4,096 new places |

The learners did the learning, and they are small and made for these tests. This library compares runs. It doesn't supply a way to learn.

## Compare scores you already have

If you have already run your experiment, `qualify` compares two sets of scores case by case.

```rust
use knotrail_learn::qualify;

let control = vec![("one".into(), Some(1)), ("two".into(), None)];
let changed = vec![("one".into(), Some(0)), ("two".into(), Some(1))];
let report = qualify(&control, &changed).unwrap();
assert_eq!((report.degraded, report.gained_coverage), (1, 1));
```

Both `qualify` and `qualify_scores` require unique case IDs in identical order. Larger scores are better. Negate costs first. The first function uses exact integer differences and the second accepts finite real scores. Neither treats absence as a score. Read coverage alongside gross gains, losses and signed change. When no pairs have scores, net zero conveys no accuracy information. The consumer sets its acceptance criteria.

## What it can't tell you

It doesn't learn anything itself, and it doesn't say that building on old knowledge is always good. It checks what your learner reports, and can't see something that your learner read and didn't mention.

## Evidence and limits

The Knotrail engine doesn't depend on this crate. It has its own manifest, lockfile and releases, and uses the engine's public ordered graph API.

Use `replay::reopen` with a verified Knotrail store and the expected commit in canonical hex. It opens that exact revision through Core. A consumer using an external experiment ID must verify the identity at its own boundary. Experiment receipts carry observations, while the consumer owns its graph, persistence and execution semantics.

The coordinator checks reported evidence and decisions. It cannot verify undisclosed reads, enforce an adapter's work accounting or establish independence of its test population. Storage for the retained traces grows with steps and observations. Matching uses an ordered set of case IDs and takes O(n log n) time and O(n) extra space. Each successful comparison runs four sessions sequentially. Production cost qualification remains open.

The package includes two frozen discovery schedules and one historical measurement fixture. No production consumer, research algorithm, dataset or legacy database reader is required to run the tests. Run `cargo test --offline --locked` after caching dependencies.