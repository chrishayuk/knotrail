//! The first graph, and what can be read from any of them.
use super::{
    feed::NAMES,
    operations::{
        adds, could_add, kind, learns, plain, role, weighs, LEARNER, MODEL, TERMS, TRUTH,
    },
};
use knotrail::{
    ordered2::{load, Body, Commit, Declared, Graph, Store, Value},
    snapshot::{pin, Error, Id},
};
use knotrail_qualify::Outcome;

const FIRST_STATION: Id = 1_000;
/// A station and its nine sensors have IDs in a row.
const STATION: Id = 10;
const NAME: &str = "name";

/// The sensor of each name, far apart from each other.
fn sensor(name: usize, stations: u64) -> Id {
    let station = name as u64 * stations / NAMES.len() as u64;
    FIRST_STATION + station * STATION + 1 + name as u64
}
fn station(number: u64, stations: u64) -> impl Iterator<Item = Result<Declared, Error>> {
    let id = FIRST_STATION + number * STATION;
    let sensors = id + 1..id + STATION;
    let station = (|| {
        let uses = sensors
            .clone()
            .map(|sensor| plain(sensor, sensor, role::ADDS));
        let uses = uses.collect::<Result<_, _>>()?;
        Ok((id, Body::new(kind::STATION, 1, &[])?, uses))
    })();
    let sensors = sensors.map(move |id| {
        let name = (0..NAMES.len()).find(|name| sensor(*name, stations) == id);
        let name = name.map_or(format!("silent {id}"), |name| NAMES[name].into());
        let body = Body::new(kind::SENSOR, 1, &[(NAME, Value::Text(&name))])?;
        Ok((id, body, vec![]))
    });
    [station].into_iter().chain(sensors)
}
/// About so many occurrences. The model starts with the first sensor only.
pub fn first(size: u64) -> Outcome<Commit> {
    let stations = (size / STATION).max(1);
    let names = 0..NAMES.len();
    let known = sensor(0, stations);
    let mut watched = vec![
        plain(1, TRUTH, role::COMPARES)?,
        plain(2, MODEL, role::COMPARES)?,
        plain(3, LEARNER, role::BEFORE)?,
        learns(known)?,
    ];
    for name in names.skip(1) {
        watched.push(could_add(sensor(name, stations))?);
    }
    let body = |label| Body::new(label, 1, &[]);
    let start = [
        Ok((TRUTH, body(kind::TRUTH)?, vec![])),
        Ok((MODEL, body(kind::MODEL)?, vec![adds(known)?])),
        Ok((LEARNER, body(kind::LEARNER)?, watched)),
    ];
    let term = (TERMS + known, body(kind::TERM)?, vec![weighs(known, 0.0)?]);
    let stations = (0..stations).flat_map(|number| station(number, stations));
    let rows = start.into_iter().chain(stations).chain([Ok(term)]);
    Ok(load(&Store::new(), pin(b"knotrail.qualify.learner"), rows)?)
}
fn name<'a>(graph: &Graph<'a>, sensor: Id) -> Outcome<&'a str> {
    match graph.get(sensor)?.record.get(NAME) {
        Some(Value::Text(name)) => Ok(name),
        _ => Err("a sensor without a name".into()),
    }
}
/// The sensors that the learner knows of, by their place in [`NAMES`].
pub fn sensors(graph: &Graph<'_>) -> Outcome<Vec<Id>> {
    let mut found = vec![];
    for edge in graph.row(LEARNER)?.uses() {
        found.extend(match edge.record.label {
            role::LEARNS => Some(edge.target - TERMS),
            role::COULD_ADD => Some(edge.target),
            _ => None,
        });
    }
    for (sensor, expected) in found.iter().zip(NAMES) {
        if name(graph, *sensor)? != expected {
            return Err(format!("{sensor} is not {expected}").into());
        }
    }
    Ok(found)
}
/// Every input of the model in its order, with its weight.
pub fn inputs(graph: &Graph<'_>) -> Outcome<String> {
    let mut inputs = vec![];
    for term in graph.row(MODEL)?.uses() {
        let row = graph.row(term.target)?;
        let [read] = row.uses() else {
            return Err("a term reads one sensor".into());
        };
        let weight = read.weight.to_bits();
        inputs.push(format!("{}:{weight:016x}", name(graph, read.target)?));
    }
    Ok(inputs.join(","))
}
