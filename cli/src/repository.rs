//! Looks into a repository and never writes to it.
use crate::kind::Kind;
use crate::{
    answer::{declaration, number, summary, unreadable, usage},
    hex,
    reach::Reach,
    Result,
};
use knotrail::{
    compute::BaseTrust,
    ordered2::{
        audit, diff as differences, verify_history, Failure, Graph, Occurrence, Outgoing, Pack,
        Repository, Store, Verify,
    },
    Error, Id, Pin,
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs, io,
    path::Path,
};

/// Commits that a log lists unless told otherwise.
const LISTED: usize = 100;
/// The fewest digits that can stand for a commit.
const DIGITS: usize = 4;
/// All digits of a commit.
const WHOLE: usize = 2 * size_of::<Pin>();
/// Messages of SQLite about a damaged file that are repeated.
const REPEATED: usize = 5;
/// What helps with a damaged file, the best first.
const HELP: &str =
    "Write nothing more to this file, and copy it with its log and packs before anything else. \
    Then take the last good backup. Without one, Repository::recover makes a new repository if \
    only the order of rows, an index or saved results are wrong. That includes rows missing from \
    an index. It refuses if a page of an index or of saved results cannot be read. Otherwise \
    open a copy with Repository::open, load with Verify::OnRead and give \
    Repository::restore the branches that verify_history still accepts. That leaves out \
    sessions, commits that no branch reaches and every other branch";

/// Commits with their parents.
type History = BTreeMap<Pin, Vec<Pin>>;

/// A repository as it was at one moment, in memory and checked.
pub struct Opened {
    store: Store<'static>,
    branches: Vec<(String, Pin)>,
    /// How many commits each branch has, as it is written down.
    commits: Vec<Option<u64>>,
    packs: usize,
    /// What it says about each time that it was recovered, if that was asked.
    recovered: Vec<String>,
}
pub fn id(text: &str) -> Result<Id> {
    number(text, "an ID")
}
pub fn count(text: &str) -> Result<usize> {
    number(text, "a number of commits")
}
/// What is wrong with a pack, if anything is.
fn unsound(pack: &Pack) -> Option<Failure> {
    let name = pack.path.display();
    let what = match fs::read(&pack.path) {
        Err(e) => {
            // The kind tells `look` that a compaction may have come between.
            let what = format!("{name}, which this repository needs, cannot be read: {e}");
            return Some(io::Error::new(e.kind(), what).into());
        }
        Ok(bytes) => {
            let read = Store::new().attach(bytes, pack.pin, Verify::Now);
            format!("{name} is damaged: {}", read.err()?)
        }
    };
    Some(io::Error::other(what).into())
}

fn damaged(file: &str, found: &[String], also: Option<String>) -> String {
    let mut said = format!("{file} is damaged. SQLite finds:\n");
    for line in found.iter().take(REPEATED) {
        said += &format!("  {line}\n");
    }
    if let Some(more @ 1..) = found.len().checked_sub(REPEATED) {
        said += &format!("  and {more} more\n");
    }
    if let Some(also) = also {
        said += &format!("The rest of the audit: {also}\n");
    }
    said + HELP
}
/// Said of results that an older version left.
const UNUSED: &str =
    "left by v0.10.0 or v0.10.1 after a result was found to be wrong, and used by \
    no session, so nothing is shared. Sessions::forget_results drops them";
/// Nothing is added while no result was found to be wrong.
fn with_bases(file: &str, most: usize, mut said: Value) -> Result<Value> {
    let bases = Repository::check_bases(Path::new(file), most)
        .map_err(|e| format!("{file} cannot be read: {e}"))?;
    if !bases.is_empty() {
        let bases = bases.iter().map(|(session, trust)| base(session, trust));
        said["bases"] = bases.collect();
    }
    let is_unused = Repository::has_unused_results(Path::new(file))
        .map_err(|e| format!("{file} cannot be read: {e}"))?;
    if is_unused {
        said["results"] = json!(UNUSED);
    }
    Ok(said)
}
fn base(session: &str, trust: &BaseTrust) -> Value {
    let (answer, suspect) = match trust {
        BaseTrust::NoKnownIssue => ("no known issue", None),
        BaseTrust::Affected(suspect) => ("potentially affected", Some(suspect)),
        BaseTrust::Wrong(suspect) => ("confirmed wrong", Some(suspect)),
        BaseTrust::NotKnown(why) => {
            return json!({"session": session, "base": "not known", "why": why.to_string()});
        }
    };
    let mut said = json!({"session": session, "base": answer});
    if let Some(suspect) = suspect {
        let refuted = suspect.refuted.iter();
        let refuted = refuted.map(|one| json!({"session": one.session, "receipts": one.receipts}));
        said["commit"] = json!(hex(suspect.base));
        said["learned"] = json!(hex(suspect.learned));
        said["learned_by"] = json!(suspect.session);
        said["refuted"] = refuted.collect();
    }
    said
}
impl Opened {
    /// Audit what `read` says and every saved session, and let SQLite check the whole file, whatever came of that.
    /// Say too which graphs that sessions were given can come from a wrong result, looking at
    /// this many commits. That is no damage.
    pub fn audited(
        file: &str,
        most: usize,
        read: impl FnOnce(Self) -> Result<Value>,
    ) -> Result<Value> {
        if Kind::of(file).is_ok_and(|kind| kind != Kind::Repository) {
            return Self::check(file).and_then(read);
        }
        let said = Self::check(file).and_then(read).and_then(|said| {
            let sessions = Repository::check_sessions(Path::new(file));
            let sessions = sessions.map_err(|e| match e {
                // The kind says nothing here.
                Failure::Io(e) => format!("{file} is damaged: {e}"),
                e => format!("{file} is damaged: {e}"),
            });
            sessions.and_then(|()| with_bases(file, most, said))
        });
        match Repository::check_file(Path::new(file)) {
            Ok(found) if found.is_empty() => said,
            Ok(found) => Err(damaged(file, &found, said.err())),
            // Whatever kept it from the file has mostly been said already. If not, an audit
            // without this check must not pass. No test holds that, since what reads the
            // rest of the file can read all of it.
            Err(e) => said.and(Err(format!("{file} cannot be checked as a whole: {e}"))),
        }
    }
    /// Read everything.
    pub fn read(file: &str) -> Result<Self> {
        Self::read_and(file, |_, _| Ok(vec![]))
    }
    /// The same, and refuse lists that are damaged or out of order even if every commit
    /// can be read. What is wrong with a history is told by the audit itself.
    pub fn check(file: &str) -> Result<Self> {
        Self::read_and(file, |repository, store| {
            match repository.check_heads(store, usize::MAX) {
                Ok(recovered) => Ok(recovered),
                Err(e @ Failure::Damaged(_)) => Err(e),
                Err(_) => Ok(vec![]),
            }
        })
    }
    fn read_and(
        file: &str,
        check: impl Fn(&Repository, &Store<'_>) -> std::result::Result<Vec<String>, Failure>,
    ) -> Result<Self> {
        Kind::expect_repository(file)?;
        let read = Repository::look(Path::new(file), |repository| {
            let packs = repository.packs()?;
            // Loading does not say which pack it is.
            let store = repository
                .load(Verify::Now)
                .map_err(|e| packs.iter().find_map(unsound).unwrap_or(e))?;
            let recovered = check(repository, &store)?;
            let branches = repository.branches()?;
            let commits = branches.iter().map(|(name, _)| repository.commits(name));
            Ok(Self {
                store,
                commits: commits.collect::<std::result::Result<_, _>>()?,
                branches,
                packs: packs.len(),
                recovered,
            })
        });
        read.map_err(|e| match e {
            Failure::Graph(e) => format!("{file} is damaged: {e}"),
            e => format!("{file} cannot be read: {e}"),
        })
    }
    fn graph(&self, commit: Pin) -> Result<Graph<'_>> {
        Graph::open(&self.store, commit).map_err(unreadable(commit))
    }
    /// Some commits and all that came before them.
    fn history(&self, tips: impl IntoIterator<Item = Pin>, most: usize) -> Result<History> {
        let mut found = History::new();
        let mut todo: Vec<Pin> = tips.into_iter().collect();
        while let Some(commit) = todo.pop() {
            if found.contains_key(&commit) {
                continue;
            }
            if found.len() == most {
                return Err(format!("there are more than {most} commits"));
            }
            let parents = self.graph(commit)?.parents();
            let parents = parents.map_err(unreadable(commit))?;
            todo.extend(&parents);
            found.insert(commit, parents);
        }
        Ok(found)
    }
    /// A commit by a branch or by its first digits. Never a guess: whatever
    /// could mean two commits is refused.
    fn commit(&self, at: &str) -> Result<Pin> {
        let branch = self.branches.iter().find(|(name, _)| name == at);
        let mut meant: BTreeSet<Pin> = branch.map(|(_, tip)| *tip).into_iter().collect();
        if at.len() >= DIGITS && at.bytes().all(|b| b.is_ascii_hexdigit()) {
            let digits = at.to_ascii_lowercase();
            let all = self.history(self.tips(), usize::MAX)?.into_keys();
            meant.extend(all.filter(|commit| hex(*commit).starts_with(&digits)));
        }
        let mut meant = meant.into_iter();
        match (meant.next(), meant.next()) {
            (Some(commit), None) => Ok(commit),
            (None, _) => Err(format!(
                "there is no branch or commit {at}. A commit needs at least {DIGITS} digits"
            )),
            _ => Err(format!(
                "{at} means more than one commit. Give more digits, or all 64"
            )),
        }
    }
    fn tips(&self) -> impl Iterator<Item = Pin> + '_ {
        self.branches.iter().map(|(_, tip)| *tip)
    }
    fn summary(&self, commit: Pin) -> Result<Value> {
        summary(&self.graph(commit)?)
    }
    /// The graph of a commit that is named as on the command line.
    pub fn at(&self, at: &str) -> Result<Graph<'_>> {
        self.graph(self.commit(at)?)
    }
    /// The names of all branches.
    pub fn branches(&self) -> impl Iterator<Item = &str> {
        self.branches.iter().map(|(name, _)| name.as_str())
    }
    pub fn into_store(self) -> Store<'static> {
        self.store
    }
    pub fn store(&self) -> &Store<'static> {
        &self.store
    }
    /// The last commit of a branch, if there is that branch.
    pub fn tip(&self, branch: &str) -> Option<Pin> {
        let found = self.branches.iter().find(|(name, _)| name == branch);
        found.map(|(_, tip)| *tip)
    }
    /// One commit, whose graph is built again from its rows. It has to be named
    /// in full, because whatever a branch or a few digits lead to would hold.
    pub fn verify_one(&self, whole: &str) -> Result<Value> {
        let is_whole = whole.len() == WHOLE && whole.bytes().all(|b| b.is_ascii_hexdigit());
        if !is_whole {
            return Err(format!(
                "verify compares with a commit that you kept, so it needs all {WHOLE} digits and not {whole}"
            ));
        }
        let commit = self.commit(whole)?;
        // A branch can have a name that looks like a commit.
        if !hex(commit).eq_ignore_ascii_case(whole) {
            return Err(format!("there is no commit {whole}"));
        }
        let refused = |e| format!("commit {} does not hold: {e}", hex(commit));
        audit(&self.store, commit).map_err(refused)?;
        self.summary(commit)
    }
    /// All branches with their tips.
    pub fn inspect(&self) -> Result<Value> {
        let one = |(name, tip): &(String, Pin)| {
            let mut branch = self.summary(*tip)?;
            branch["name"] = json!(name);
            Ok(branch)
        };
        let branches: Vec<Value> = self.branches.iter().map(one).collect::<Result<_>>()?;
        let (objects, bytes) = self.store.size();
        Ok(json!({
            "profile": "ordered2",
            "branches": branches,
            "packs": self.packs,
            "objects": objects,
            "bytes": bytes,
        }))
    }
    /// A commit and those before it, each after all that continue it.
    pub fn log(&self, at: &str, most: Option<usize>) -> Result<Value> {
        let tip = self.commit(at)?;
        let history = self.history([tip], usize::MAX)?;
        let mut open: BTreeMap<Pin, usize> = BTreeMap::new();
        for parent in history.values().flatten() {
            *open.entry(*parent).or_default() += 1;
        }
        let (mut ready, mut log) = (VecDeque::from([tip]), vec![]);
        while let Some(commit) = ready.pop_front() {
            if log.len() == most.unwrap_or(LISTED) {
                break;
            }
            log.push(self.summary(commit)?);
            for parent in &history[&commit] {
                let left = open.entry(*parent).or_default();
                *left -= 1;
                if *left == 0 {
                    ready.push_back(*parent);
                }
            }
        }
        Ok(json!({"commit": hex(tip), "revisions": history.len(), "log": log}))
    }
    /// One occurrence with its declaration, what it reads and what reads it.
    pub fn show(&self, at: &str, node: &str) -> Result<Value> {
        let commit = self.commit(at)?;
        let (graph, id) = (self.graph(commit)?, id(node)?);
        let mut found = declaration(present(&graph, id)?.record);
        let reads = graph.row(id).map_err(unreadable(commit))?;
        // The readers come sorted by owner, so each row is read once.
        let mut read_by: Vec<Value> = vec![];
        let mut row: Vec<Outgoing<'_>> = vec![];
        for reader in graph.incoming(id).map_err(unreadable(commit))? {
            if row.first().is_none_or(|edge| edge.owner != reader.owner) {
                let read = graph.row(reader.owner).map_err(unreadable(commit))?;
                row = read.uses().to_vec();
            }
            let edge = row.iter().find(|edge| edge.id == reader.edge);
            read_by.push(usage(
                edge.ok_or_else(|| unreadable(commit)(Error::Invalid))?,
            ));
        }
        found["commit"] = json!(hex(commit));
        found["id"] = json!(id.to_string());
        found["reads"] = reads.uses().iter().map(usage).collect();
        found["read_by"] = json!(read_by);
        Ok(found)
    }
    /// What is declared differently in two commits.
    pub fn diff(&self, from: &str, to: &str) -> Result<Value> {
        let (from, to) = (self.commit(from)?, self.commit(to)?);
        let changes = differences(&self.graph(from)?, &self.graph(to)?);
        let changes = changes.map_err(unreadable(to))?;
        let nodes = changes.nodes.iter().map(|change| {
            let side = |node: Option<Occurrence<'_>>| node.map(|node| declaration(node.record));
            json!({"id": change.id.to_string(), "before": side(change.before), "after": side(change.after)})
        });
        let edges = changes.edges.iter().map(|change| {
            let side = |edge: &Option<Outgoing<'_>>| edge.as_ref().map(usage);
            json!({"id": change.id.to_string(), "before": side(&change.before), "after": side(&change.after)})
        });
        Ok(json!({
            "from": hex(from),
            "to": hex(to),
            "nodes": nodes.collect::<Vec<_>>(),
            "edges": edges.collect::<Vec<_>>(),
        }))
    }
    pub fn reach(&self, at: &str, node: &str) -> Result<Value> {
        let commit = self.commit(at)?;
        let (graph, id) = (self.graph(commit)?, id(node)?);
        present(&graph, id)?;
        let mut found = within(&graph)?.around(id)?;
        found["commit"] = json!(hex(commit));
        Ok(found)
    }
    pub fn why(&self, at: &str, from: &str, to: &str) -> Result<Value> {
        let commit = self.commit(at)?;
        let (graph, from, to) = (self.graph(commit)?, id(from)?, id(to)?);
        for id in [from, to] {
            present(&graph, id)?;
        }
        let mut found = within(&graph)?.why(from, to)?;
        found["commit"] = json!(hex(commit));
        Ok(found)
    }
    /// Rebuild a commit and all before it, and replay every change.
    pub fn audit(&self, at: &str, most: usize) -> Result<Value> {
        let tip = self.commit(at)?;
        let revisions = self.history([tip], most)?.len();
        self.verify(tip, revisions)?;
        self.counted(tip, revisions)?;
        Ok(self.with_origin(json!({"commit": hex(tip), "revisions": revisions})))
    }
    /// Say that a repository was recovered, if it was. That is no damage.
    fn with_origin(&self, mut said: Value) -> Value {
        if !self.recovered.is_empty() {
            said["recovered"] = json!(self.recovered);
        }
        said
    }
    /// The same for every branch.
    pub fn audit_all(&self, most: usize) -> Result<Value> {
        let all = self.history(self.tips(), most)?;
        let tips: BTreeSet<Pin> = self.tips().collect();
        // Another branch covers a tip that it has gone on from.
        for tip in tips {
            if !all.values().flatten().any(|parent| *parent == tip) {
                self.verify(tip, all.len())?;
            }
            self.counted(tip, self.history([tip], most)?.len())?;
        }
        Ok(self.with_origin(json!({"branches": self.branches.len(), "revisions": all.len()})))
    }
    /// Compare the number of commits with what is written down for branches.
    fn counted(&self, tip: Pin, revisions: usize) -> Result<()> {
        for ((branch, at), commits) in self.branches.iter().zip(&self.commits) {
            if *at == tip && *commits != Some(revisions as u64) {
                let said = commits.unwrap_or_default();
                return Err(format!(
                    "branch {branch} has {revisions} commits, and the repository says {said}"
                ));
            }
        }
        Ok(())
    }
    fn verify(&self, tip: Pin, most: usize) -> Result<()> {
        let refused = |e| format!("the history of commit {} does not hold: {e}", hex(tip));
        verify_history(&self.store, tip, most).map_err(refused)?;
        Ok(())
    }
}
pub fn present<'a>(graph: &Graph<'a>, id: Id) -> Result<Occurrence<'a>> {
    graph.get(id).map_err(|e| match e {
        Error::Missing => {
            let commit = hex(graph.commit());
            format!("there is no occurrence {id} in commit {commit}")
        }
        e => unreadable(graph.commit())(e),
    })
}
/// A search towards the readers reads each use twice.
fn within<'g, 'a>(graph: &'g Graph<'a>) -> Result<Reach<'g, 'a>> {
    let (_, edges) = graph.counts().map_err(unreadable(graph.commit()))?;
    Ok(Reach {
        graph,
        named: |node| json!({"id": node.id.to_string(), "label": node.record.label}),
        limit: edges.saturating_mul(2),
    })
}
