//! Leaving everything on disk and going on in another process.
use crate::{truth::State, Outcome, Qualification, Subject};
use knotrail::{
    compute::{Archive, Codec, Evaluation, Operations, Session},
    ordered2::{Durability, Graph, Repository, Store, Verify},
    snapshot::{pin, Id, Pin},
};
use std::{collections::BTreeMap, fmt::Debug, fmt::Write, fs, path::Path, sync::Arc};

const GRAPH: &str = "graph.db";
const RESULTS: &str = "results.db";
const EXPECTED: &str = "expected.txt";
const BRANCH: &str = "main";
const SESSION: &str = "qualified";
const RESULT: &str = "result";
const REPLACED: &str = "replaced";
/// Bytes of results that the archive may keep.
const CAPACITY: u64 = 1 << 32;

/// What going on from storage took.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Restart {
    /// Operations that ran again.
    pub ran: usize,
    /// Results that were read instead.
    pub reused: usize,
    /// Results, causes and provenances compared with those of the process
    /// before.
    pub compared: usize,
    /// How many of them were different.
    pub wrong: usize,
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}
fn unhex(text: &str) -> Option<Vec<u8>> {
    let digits = text.as_bytes().chunks(2);
    let byte = |pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok();
    digits.map(byte).collect()
}
fn pinned(pin: Option<Pin>) -> String {
    pin.map_or("none".into(), |pin| hex(&pin))
}
impl<'s, O, C> Qualification<'s, O, C>
where
    O: Operations,
    O::Value: Clone,
    O::Error: Debug,
    C: Codec<Value = O::Value> + 'static,
{
    /// Write the history of the graph, the session that stops early and what
    /// every result has to be to an empty directory.
    pub fn leave(&self, directory: &Path) -> Outcome<()> {
        let file = directory.join(GRAPH);
        let mut repository = Repository::create(&file, Durability::System)?;
        for commit in &self.kept {
            repository.publish(BRANCH, commit, &[])?;
        }
        let file = directory.join(RESULTS);
        let archive = Archive::open(&file, (self.subject.codec)(), CAPACITY)?;
        archive.save(SESSION, &self.early)?;
        let mut expected = String::new();
        for (id, bytes) in &self.truth.bytes {
            let cold = &self.truth.cold;
            let [cause, provenance] = [cold.cause(0, *id), cold.provenance(0, *id)].map(pinned);
            let bytes = hex(&pin(bytes));
            writeln!(expected, "{RESULT} {id} {bytes} {cause} {provenance}")?;
        }
        for (id, value) in &self.state.replaced {
            let bytes = hex(&self.subject.encode(value));
            writeln!(expected, "{REPLACED} {id} {bytes}")?;
        }
        Ok(fs::write(directory.join(EXPECTED), expected)?)
    }
    /// Go on from what [`Qualification::leave`] wrote, in a new process if it
    /// is to mean anything. Results are compared with those of the process
    /// before, and then as ever with new runs from nothing.
    ///
    /// A report starts anew. Leaving again from here is not supported.
    pub fn take_up(subject: Subject<'s, O, C>, directory: &Path) -> Outcome<(Self, Restart)> {
        let repository = Repository::open(&directory.join(GRAPH), Durability::Device)?;
        let store: Store<'static> = repository.load(Verify::Now)?;
        let tip = repository.head(BRANCH)?.ok_or("no graph was left here")?;
        let codec = (subject.codec)();
        let archive = Arc::new(Archive::open(&directory.join(RESULTS), codec, CAPACITY)?);
        let expected = fs::read_to_string(directory.join(EXPECTED))?;
        let resume = || -> Outcome<(Session<O>, usize, usize)> {
            let ops = (subject.operations)();
            let session = archive
                .resume(SESSION, ops, &store, subject.options.clone())
                .map_err(|e| format!("{e:?}"))?;
            let mut session = session.ok_or("no session was left here")?;
            let graph = Graph::open(&store, tip)?;
            let trace = session.settle(&graph).map_err(|e| format!("{e:?}"))?;
            session.change_options(|o| o.evaluation = Evaluation::Eager);
            Ok((session, trace.ran(), trace.reused()))
        };
        let (early, ran, reused) = resume()?;
        let (full, ..) = resume()?;
        let mut restart = Restart {
            ran,
            reused,
            compared: 0,
            wrong: 0,
        };
        let mut replaced = BTreeMap::new();
        for line in expected.lines() {
            let words: Vec<&str> = line.split(' ').collect();
            let id: Id = words.get(1).ok_or("an empty line")?.parse()?;
            match words[..] {
                [RESULT, _, bytes, cause, provenance] => {
                    let value = early.value(0, id).map(|v| pin(&subject.encode(v)));
                    let found = [value, early.cause(0, id), early.provenance(0, id)];
                    let pairs = found
                        .map(pinned)
                        .into_iter()
                        .zip([bytes, cause, provenance]);
                    restart.compared += 3;
                    restart.wrong += pairs.filter(|(a, b)| a != b).count();
                }
                [REPLACED, _, bytes] => {
                    let value = unhex(bytes).and_then(|b| (subject.codec)().decode(&b));
                    replaced.insert(id, value.ok_or("a damaged replacement")?);
                }
                _ => return Err("an unknown line".into()),
            }
        }
        let state = State { tip, replaced };
        let new = Self::follow(subject, store, vec![], state, early, full)?;
        Ok((new, restart))
    }
}
