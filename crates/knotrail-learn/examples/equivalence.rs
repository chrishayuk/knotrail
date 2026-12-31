//! A consumer exercise, deliberately outside Learn's public API.
//! Pass the directory containing the original INVENT-004 receipts.
use knotrail_learn::{qualify, Result};
use serde::Deserialize;
use std::path::Path;

#[derive(Debug, Clone, Copy)]
enum Question {
    Answers,
    Resources,
    Downstream,
    Acquisition,
    History,
}

#[derive(Debug, PartialEq)]
enum Finding {
    Equal,
    Different,
    Unknown,
}

// Each pair is either measured on both sides, or unavailable. A measured
// outcome may itself be an observed refusal. Only full coverage supports equality.
fn check<T: Eq>(
    scope: Question,
    panel: &[String],
    pairs: &[(String, Option<(T, T)>)],
) -> Result<Finding> {
    let expected: Vec<_> = panel.iter().map(|id| (id.clone(), Some(1))).collect();
    let observed: Vec<_> = pairs
        .iter()
        .map(|(id, pair)| (id.clone(), pair.as_ref().map(|(a, b)| i64::from(a == b))))
        .collect();
    let counts = qualify(&expected, &observed)?;
    let finding = if counts.degraded > 0 {
        Finding::Different
    } else if counts.lost_coverage > 0 {
        Finding::Unknown
    } else {
        Finding::Equal
    };
    println!(
        "{scope:?} {finding:?}  equal={} different={} unmeasured={}",
        counts.equal, counts.degraded, counts.lost_coverage
    );
    Ok(finding)
}

#[derive(Deserialize)]
struct Caller {
    point: [u64; 2],
    before: (Option<u64>, u64),
    failed: Option<Failure>,
    after: (u64, u64),
    larger_child_budget: (u64, u64),
}

#[derive(Deserialize)]
struct Failure {
    visits: u64,
}

impl Caller {
    fn id(&self) -> String {
        format!("{:?}", self.point)
    }
}

#[derive(Deserialize)]
struct Retry {
    pin: String,
    counterfactual: Vec<Caller>,
    retry: Trials,
}
#[derive(Deserialize)]
struct Trials {
    trials: Vec<Trial>,
}
#[derive(Deserialize)]
struct Trial {
    paired_grid_visits: Vec<(u64, u64)>,
}

#[derive(Deserialize)]
struct AuditFile {
    power: Audit,
}
#[derive(Deserialize)]
struct Audit {
    audit: Replay,
}
#[derive(Deserialize)]
struct Replay {
    pin: String,
    reports: Vec<Report>,
}
#[derive(Deserialize)]
struct Report {
    input: [u64; 2],
    answer: Option<u64>,
    visits: u64,
}

#[derive(Deserialize)]
struct Task {
    report: Schedule,
}
#[derive(Deserialize)]
struct Schedule {
    pins: Vec<String>,
    offers: Vec<Offer>,
}
#[derive(Deserialize)]
struct Offer {
    single: Search,
    share: Search,
}
#[derive(Deserialize)]
struct Search {
    signatures: usize,
    stats: Cost,
}
#[derive(Deserialize)]
struct Cost {
    candidates: u64,
}

fn read<T: serde::de::DeserializeOwned>(dir: &Path, name: &str, pin: &str) -> T {
    let bytes = std::fs::read(dir.join(name)).expect("read original receipt");
    let digest: String = knotrail::pin(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(digest, pin, "wrong receipt {name}");
    serde_json::from_slice(&bytes).expect("receipt schema")
}

fn main() -> Result<()> {
    let Some(path) = std::env::args_os().nth(1) else {
        eprintln!("Supply the original INVENT-004 results directory to run this optional audit.");
        return Ok(());
    };
    let dir = Path::new(&path);
    let retry: Retry = read(
        dir,
        "retry.json",
        "0877c2928aa982f7cdb03f332d62570cf589e9d77ceb7d29b7a18c58564f69b5",
    );
    let audit: AuditFile = read(
        dir,
        "audit.json",
        "a234c56748d8d72c97c25ba4f1c91e9688156949ef2bd15430ac617824e646cf",
    );
    let tasks: Vec<Task> = read(
        dir,
        "matrix.json",
        "ebbcbae761d0feb0abab9729725e103010866fbe822a1451bfac408bb38ed02a",
    );
    let reports = audit.power.audit;
    assert_eq!(retry.pin, reports.pin);
    let cases = retry.counterfactual;
    let mut matched = 0;
    for case in &cases {
        assert_eq!(case.before.0.is_none(), case.failed.is_some());
        if let Some(failure) = &case.failed {
            assert_eq!(failure.visits, 96);
        }
        if let Some(report) = reports.reports.iter().find(|r| r.input == case.point) {
            assert_eq!(
                (report.answer, report.visits),
                (Some(case.after.0), case.after.1)
            );
            matched += 1;
        }
    }
    assert_eq!(matched, 10);
    let ids: Vec<_> = (0..7)
        .flat_map(|i| (0..7).map(move |j| format!("{:?}", [i, j])))
        .collect();
    let grid = &retry.retry.trials[0].paired_grid_visits;
    assert_eq!(retry.retry.trials.len(), 1);
    assert_eq!(grid.len(), ids.len());
    assert_eq!(grid.iter().map(|(a, _)| a).sum::<u64>(), 490);
    assert_eq!(grid.iter().map(|(_, b)| b).sum::<u64>(), 490);
    // The helper receipt records paired costs by ordinal, without paired answers.
    let ordinals: Vec<_> = (0..49).map(|i| format!("row-{i}")).collect();
    let missing: Vec<_> = ordinals
        .iter()
        .map(|id| (id.clone(), None::<(u64, u64)>))
        .collect();
    println!("Helper grid");
    assert_eq!(
        check(Question::Answers, &ordinals, &missing)?,
        Finding::Unknown
    );
    let costs: Vec<_> = ordinals
        .iter()
        .cloned()
        .zip(grid.iter().copied().map(Some))
        .collect();
    assert_eq!(
        check(Question::Resources, &ordinals, &costs)?,
        Finding::Different
    );
    println!("Original caller versus repaired caller");
    let outcomes: Vec<_> = cases
        .iter()
        .map(|r| (r.id(), Some((r.before.0, Some(r.after.0)))))
        .collect();
    assert_eq!(
        check(Question::Downstream, &ids, &outcomes)?,
        Finding::Different
    );
    println!("Larger child budget versus repaired caller");
    let answers: Vec<_> = cases
        .iter()
        .map(|r| (r.id(), Some((r.larger_child_budget.0, r.after.0))))
        .collect();
    let visits: Vec<_> = cases
        .iter()
        .map(|r| (r.id(), Some((r.larger_child_budget.1, r.after.1))))
        .collect();
    assert_eq!(check(Question::Answers, &ids, &answers)?, Finding::Equal);
    assert_eq!(
        check(Question::Resources, &ids, &visits)?,
        Finding::Different
    );

    // This is a separate schedule contrast, never an inferred effect of repair.
    println!("Acquisition under single versus shared candidate allowances");
    let mut expected = vec![];
    let mut observed = vec![];
    assert_eq!(tasks.len(), 6);
    for (i, task) in tasks.iter().enumerate() {
        let schedule = &task.report;
        assert_eq!(schedule.pins.len(), 8);
        assert_eq!(schedule.offers.len(), 8);
        for (pin, offer) in schedule.pins.iter().zip(&schedule.offers) {
            assert_eq!(offer.single.stats.candidates, 415824);
            assert_eq!(offer.share.stats.candidates, 51978);
            let id = format!("{i}/{pin}");
            expected.push(id.clone());
            observed.push((id, Some((offer.single.signatures, offer.share.signatures))));
        }
    }
    assert_eq!(
        check(Question::Acquisition, &expected, &observed)?,
        Finding::Different
    );
    println!("Historical correction and continuation");
    assert_eq!(
        check(
            Question::History,
            &["correct-and-resume".into()],
            &[("correct-and-resume".into(), None::<(u64, u64)>)]
        )?,
        Finding::Unknown
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_data_cannot_certify_equality_or_hide_a_counterexample() {
        let panel = ["a".into(), "b".into()];
        let mut pairs = [("a".into(), None), ("b".into(), Some((3, 3)))];
        for scope in [
            Question::Answers,
            Question::Resources,
            Question::Downstream,
            Question::Acquisition,
            Question::History,
        ] {
            assert_eq!(check(scope, &panel, &pairs).unwrap(), Finding::Unknown);
        }
        pairs[1].1 = Some((3, 4));
        assert_eq!(
            check(Question::History, &panel, &pairs).unwrap(),
            Finding::Different
        );
        pairs.reverse();
        assert!(check(Question::Answers, &panel, &pairs).is_err());
        assert!(check(Question::Answers, &panel, &pairs[..1]).is_err());
    }
}
