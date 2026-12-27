//! The same learner on ordinary vectors. It uses nothing of the engine and
//! repeats every rule and constant on purpose.
use crate::feed::{readings, truth, NAMES};
use std::collections::{BTreeMap, BTreeSet};

/// One tick and what the learner is after it.
#[derive(Clone)]
struct Step {
    prediction: f64,
    error: f64,
    large_in_a_row: u64,
    /// Sensors in the order in which they were added, with their weights.
    inputs: Vec<(usize, f64)>,
}
/// What somebody changed at a tick: the truth, or what one input contributed.
type Changes = BTreeMap<(u64, String), f64>;

fn step(before: &Step, tick: u64, changes: &Changes) -> Step {
    let changed = |what: &str| changes.get(&(tick, what.to_string())).copied();
    let read = readings(tick);
    let mut prediction = 0.0;
    for (sensor, weight) in &before.inputs {
        prediction += changed(NAMES[*sensor]).unwrap_or(weight * read[*sensor]);
    }
    let error = changed("truth").unwrap_or(truth(tick)) - prediction;
    let mut large_in_a_row = match error.abs() > 0.5 {
        true => before.large_in_a_row + 1,
        false => 0,
    };
    let mut inputs = before.inputs.clone();
    for (sensor, weight) in &mut inputs {
        *weight += 0.25 * error * read[*sensor];
    }
    if large_in_a_row == 3 {
        let is_used = |sensor: &usize| inputs.iter().any(|(used, _)| used == sensor);
        if let Some(next) = (0..NAMES.len()).find(|sensor| !is_used(sensor)) {
            inputs.push((next, 0.0));
        }
        large_in_a_row = 0;
    }
    Step {
        prediction,
        error,
        large_in_a_row,
        inputs,
    }
}
fn bits(value: f64) -> String {
    format!("{:016x}", value.to_bits())
}
impl Step {
    fn result(&self) -> String {
        let [prediction, error] = [self.prediction, self.error].map(bits);
        format!("{prediction} {error} {}", self.large_in_a_row)
    }
    fn graph(&self) -> String {
        let inputs = self.inputs.iter();
        let inputs = inputs.map(|(sensor, weight)| format!("{}:{}", NAMES[*sensor], bits(*weight)));
        inputs.collect::<Vec<_>>().join(",")
    }
}
/// One line of learning, computed as far as it was asked for.
#[derive(Default)]
struct Course {
    changes: Changes,
    /// What the learner is before each tick. The first has no results.
    states: Vec<Step>,
    steps: BTreeSet<u64>,
    graphs: BTreeSet<u64>,
    lines: u64,
}
impl Course {
    fn state(&mut self, ticks: u64) -> &Step {
        if self.states.is_empty() {
            self.states.push(Step {
                prediction: 0.0,
                error: 0.0,
                large_in_a_row: 0,
                inputs: vec![(0, 0.0)],
            });
        }
        while self.states.len() as u64 <= ticks {
            let tick = self.states.len() as u64 - 1;
            let next = step(&self.states[tick as usize], tick, &self.changes);
            self.states.push(next);
        }
        &self.states[ticks as usize]
    }
}
/// Compare what learners printed, in the order it happened, with what this one
/// gets. Returns a line for each course, or the first difference.
///
/// Every tick and every graph up to the last must have been printed.
pub fn compare(lines: impl Iterator<Item = String>) -> Result<Vec<String>, String> {
    let mut courses: BTreeMap<String, Course> = BTreeMap::new();
    for line in lines {
        let words: Vec<&str> = line.split(' ').collect();
        let number = |text: &str| text.parse::<u64>().map_err(|_| format!("bad line: {line}"));
        let (expected, found) = match words[..] {
            ["change", course, tick, what, value] => {
                let value = u64::from_str_radix(value, 16);
                let value = value.map_err(|_| format!("bad line: {line}"))?;
                let course = courses.entry(course.into()).or_default();
                let place = (number(tick)?, what.to_string());
                course.changes.insert(place, f64::from_bits(value));
                course.states.clear();
                continue;
            }
            ["step", course, tick, prediction, error, in_a_row] => {
                let course = courses.entry(course.into()).or_default();
                course.steps.insert(number(tick)?);
                course.lines += 1;
                let expected = course.state(number(tick)? + 1).result();
                (expected, format!("{prediction} {error} {in_a_row}"))
            }
            ["graph", course, ticks, inputs] => {
                let course = courses.entry(course.into()).or_default();
                course.graphs.insert(number(ticks)?);
                course.lines += 1;
                (course.state(number(ticks)?).graph(), inputs.to_string())
            }
            _ => continue,
        };
        if expected != found {
            return Err(format!("{line}\nshould have {expected}"));
        }
    }
    if courses.is_empty() {
        return Err("nothing to compare".into());
    }
    let mut out = vec![];
    for (name, course) in courses {
        let ticks = course.steps.len() as u64;
        let is_whole = course.steps.iter().copied().eq(0..ticks)
            && course.graphs.iter().copied().eq(0..=ticks);
        if !is_whole {
            return Err(format!("{name} is not there from beginning to end"));
        }
        out.push(format!(
            "{name} agrees ticks={ticks} compared={}",
            course.lines
        ));
    }
    Ok(out)
}
