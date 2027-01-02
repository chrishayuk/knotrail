#![cfg(all(feature = "ordered2", feature = "sqlite"))]
//! Random histories in a repository, next to a plain model that remembers every
//! state. After each step all of them are read again from the files.
mod listing;
#[path = "random/xorshift.rs"]
mod random;
#[path = "stored/seal.rs"]
mod seal;
mod stored;

use knotrail::{ordered2::*, Error, Id, Pin};
use listing::{hex, list};
use random::Random;
use std::{
    collections::{btree_map::Entry, BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
};
use stored::*;

/// Set to a new directory to keep repositories, whole and damaged, for
/// scripts/check-repositories.py.
const EXPORT: &str = "KNOTRAIL_REPOSITORIES";
const IDS: u64 = 90;
const BRANCHES: usize = 4;
const NOTE: &str = "why";

impl Random {
    fn below(&mut self, n: usize) -> usize {
        ((self.draw() >> 20) % n as u64) as usize
    }
    fn pick<T: Clone>(&mut self, from: impl IntoIterator<Item = T>) -> Option<T> {
        let all: Vec<T> = from.into_iter().collect();
        (!all.is_empty()).then(|| all[self.below(all.len())].clone())
    }
}

// ---- The model ----

#[derive(Clone, Debug, PartialEq)]
struct Use {
    edge: Id,
    target: Id,
    weight: f64,
}
#[derive(Clone, Debug, Default, PartialEq)]
struct State {
    nodes: BTreeMap<Id, i64>,
    /// Never an empty row.
    rows: BTreeMap<Id, Vec<Use>>,
}
impl State {
    fn row(&self, owner: Id) -> &[Use] {
        self.rows.get(&owner).map_or(&[], Vec::as_slice)
    }
    fn set_row(&mut self, owner: Id, row: Vec<Use>) {
        match row.is_empty() {
            true => _ = self.rows.remove(&owner),
            false => _ = self.rows.insert(owner, row),
        }
    }
    fn is_valid(&self) -> bool {
        let uses = || self.rows.values().flatten();
        let edges: BTreeSet<_> = uses().map(|u| u.edge).collect();
        edges.len() == uses().count()
            && self.rows.keys().all(|id| self.nodes.contains_key(id))
            && uses().all(|u| self.nodes.contains_key(&u.target))
    }
    fn text(&self) -> String {
        let mut out = String::new();
        for (id, value) in &self.nodes {
            out += &format!("node {id} 1 Op\n  value int {value}\n");
            for (slot, u) in self.row(*id).iter().enumerate() {
                let weight = u.weight.to_bits();
                let (edge, target) = (u.edge, u.target);
                out += &format!("use {slot} {edge} {target} 0 {weight:016x} 1 FEEDS\n");
            }
        }
        out
    }
    /// What `theirs` changed since `base`, brought into this state. None if
    /// both changed the same place or the result is no graph.
    fn bring(&self, base: &State, theirs: &State) -> Option<State> {
        let mut out = self.clone();
        let ids = [base, self, theirs].map(|s| s.nodes.keys().chain(s.rows.keys()));
        for id in ids.into_iter().flatten().collect::<BTreeSet<_>>() {
            let [b, o, t] = [base, self, theirs].map(|s| s.nodes.get(id));
            if t != b && t != o {
                if o != b {
                    return None;
                }
                match t {
                    Some(value) => out.nodes.insert(*id, *value),
                    None => out.nodes.remove(id),
                };
            }
            let [br, or, tr] = [base, self, theirs].map(|s| s.row(*id));
            if tr != br && tr != or {
                // An owner that came or went counts as a changed row.
                if or != br || o.is_some() != b.is_some() {
                    return None;
                }
                out.set_row(*id, tr.to_vec());
            }
        }
        out.is_valid().then_some(out)
    }
}
fn declared(u: &Use) -> EdgeDecl {
    EdgeDecl {
        id: u.edge,
        target: u.target,
        port: 0,
        weight: u.weight,
        body: Body::new("FEEDS", 1, &[]).unwrap(),
    }
}
#[derive(Clone)]
struct Past {
    state: State,
    parents: Vec<Pin>,
}
#[derive(Clone, Default)]
struct Model {
    /// Published or not.
    commits: BTreeMap<Pin, Past>,
    heads: Heads,
    notes: Vec<Vec<u8>>,
}
impl Model {
    fn ancestors(&self, tips: impl IntoIterator<Item = Pin>) -> BTreeSet<Pin> {
        let (mut found, mut todo) = (BTreeSet::new(), Vec::from_iter(tips));
        while let Some(pin) = todo.pop() {
            if found.insert(pin) {
                todo.extend(&self.commits[&pin].parents);
            }
        }
        found
    }
    fn state(&self, pin: Pin) -> &State {
        &self.commits[&pin].state
    }
    /// All heads, and every state that can be reached from one.
    fn text(&self) -> String {
        let mut out = String::new();
        for (branch, tip) in &self.heads {
            out += &format!("head {branch} {}\n", hex(*tip));
        }
        for pin in self.ancestors(self.heads.values().copied()) {
            let parents = &self.commits[&pin].parents;
            out += &commit_line(pin, parents);
            out += &self.state(pin).text();
        }
        out
    }
}
fn commit_line(pin: Pin, parents: &[Pin]) -> String {
    let parents: String = parents.iter().map(|p| format!(" {}", hex(*p))).collect();
    format!("commit {}{parents}\n", hex(pin))
}

// ---- The repository ----

/// The same text as the model gives, from the files alone.
fn text_of(repo: &Repository, is_mapped: bool) -> Result<String, Failure> {
    let store = match is_mapped {
        true => repo.load_mapped(fs::read)?,
        false => repo.load(Verify::Now)?,
    };
    let mut out = String::new();
    let (mut seen, mut todo) = (BTreeMap::new(), vec![]);
    for (branch, tip) in repo.branches()? {
        out += &format!("head {branch} {}\n", hex(tip));
        todo.push(tip);
    }
    while let Some(pin) = todo.pop() {
        if let Entry::Vacant(new) = seen.entry(pin) {
            let graph = Graph::open(&store, pin)?;
            audit(&store, pin)?;
            let parents = graph.parents()?;
            new.insert(commit_line(pin, &parents) + &list(&graph));
            todo.extend(parents);
        }
    }
    out.extend(seen.into_values());
    Ok(out)
}
struct World {
    random: Random,
    scratch: Scratch,
    /// Its name changes when a backup takes over.
    name: String,
    repo: Repository,
    /// What this process has in memory. It can be older than a compaction and
    /// hold commits that were never published.
    store: Store<'static>,
    model: Model,
    next_edge: Id,
    next_name: usize,
    counts: BTreeMap<&'static str, usize>,
}
impl World {
    fn new(seed: u64) -> Self {
        let scratch = Scratch::new("history");
        let mut world = Self {
            random: Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1),
            repo: Repository::create(&scratch.file(), Durability::System).unwrap(),
            scratch,
            name: "graph".into(),
            store: Store::new(),
            model: Model::default(),
            next_edge: 1,
            next_name: 1,
            counts: BTreeMap::new(),
        };
        let nodes = (1..=IDS).map(|id| (id, 0));
        let state = State {
            nodes: nodes.collect(),
            rows: BTreeMap::new(),
        };
        let edits: Vec<_> = state.nodes.keys().map(|id| put(*id, 0)).collect();
        let first = commit(&world.store, &[], &edits).unwrap();
        world.publish(MAIN.into(), first, state);
        world
    }
    fn file(&self) -> PathBuf {
        self.scratch.0.join(&self.name)
    }
    fn count(&mut self, what: &'static str) {
        *self.counts.entry(what).or_default() += 1;
    }
    fn remember(&mut self, commit: Commit, state: State) -> Pin {
        let parents = commit.parents().to_vec();
        let pin = commit.admit(&mut self.store).unwrap();
        self.model.commits.insert(pin, Past { state, parents });
        pin
    }
    fn publish(&mut self, branch: String, commit: Commit, state: State) {
        match self.random.below(4) {
            0 => {
                self.count("packed");
                self.repo.publish_packed(&branch, &commit, &[]).unwrap();
            }
            1 => {
                let data = format!("{} on {branch}", self.model.commits.len());
                let note = Note {
                    kind: NOTE.into(),
                    data: data.into_bytes(),
                };
                self.model.notes.push(note.data.clone());
                self.repo.publish(&branch, &commit, &[note]).unwrap();
            }
            _ => _ = self.repo.publish(&branch, &commit, &[]).unwrap(),
        }
        let pin = self.remember(commit, state);
        self.model.heads.insert(branch, pin);
    }
    /// A few random changes to a state, as edits and in the model.
    fn change(&mut self, state: &mut State) -> Vec<Edit> {
        let mut edits = vec![];
        for _ in 0..=self.random.below(6) {
            let r = &mut self.random;
            let owner = r.pick(state.rows.keys().copied());
            let some = r.pick(state.nodes.keys().copied());
            let target = r.pick(state.nodes.keys().copied());
            let weight = [0.5, -0.0, 1e300, -3.25][r.below(4)];
            match (r.below(8), some, target, owner) {
                (0..=1, ..) => {
                    let id = 1 + r.below(2 * IDS as usize) as Id;
                    let value = r.below(5) as i64 - 2;
                    if r.below(4) == 0 {
                        // Only the second one is in the graph.
                        edits.push(put(id, value + 9));
                    }
                    state.nodes.insert(id, value);
                    edits.push(put(id, value));
                }
                (2..=3, Some(owner), Some(target), _) => {
                    let mut row = state.row(owner).to_vec();
                    let edge = self.next_edge;
                    self.next_edge += 1;
                    let u = Use {
                        edge,
                        target,
                        weight,
                    };
                    let slot = r.below(row.len() + 1);
                    edits.push(Edit::InsertEdge(owner, slot, declared(&u)));
                    row.insert(slot, u);
                    state.set_row(owner, row);
                }
                (4, _, Some(target), Some(owner)) => {
                    let mut row = state.row(owner).to_vec();
                    let slot = r.below(row.len());
                    (row[slot].target, row[slot].weight) = (target, weight);
                    edits.push(Edit::ReplaceEdge(declared(&row[slot])));
                    state.set_row(owner, row);
                }
                (5, _, _, Some(owner)) => {
                    let mut row = state.row(owner).to_vec();
                    let gone = row.remove(r.below(row.len()));
                    edits.push(Edit::RemoveEdge(gone.edge));
                    state.set_row(owner, row);
                }
                (6, _, _, Some(owner)) => {
                    let mut row = state.row(owner).to_vec();
                    row.reverse();
                    row.truncate(3);
                    edits.push(Edit::SetRow(owner, row.iter().map(declared).collect()));
                    state.set_row(owner, row);
                }
                (7, Some(gone), ..) => {
                    let mut without = state.clone();
                    without.nodes.remove(&gone);
                    without.set_row(gone, vec![]);
                    if without.is_valid() {
                        edits.push(Edit::SetRow(gone, vec![]));
                        edits.push(Edit::RemoveNode(gone));
                        *state = without;
                    }
                }
                _ => {}
            }
        }
        edits
    }
    #[cfg(feature = "dense")]
    fn is_dense(&self) -> bool {
        let is_dense = |pack: &Pack| {
            let bytes = fs::read(&pack.path).unwrap();
            bytes.starts_with(b"KTSEG004") || bytes.starts_with(b"KTSEG007")
        };
        self.repo.packs().unwrap().iter().any(is_dense)
    }
    fn step(&mut self) {
        let branch = self.random.pick(self.model.heads.keys().cloned()).unwrap();
        let head = self.model.heads[&branch];
        match self.random.below(20) {
            0..=6 => {
                let mut state = self.model.state(head).clone();
                let edits = self.change(&mut state);
                let next = commit(&self.store, &[head], &edits).unwrap();
                self.count("commit");
                self.publish(branch, next, state);
            }
            7 => {
                // Prepared, admitted to the store and dropped.
                let mut state = self.model.state(head).clone();
                let edits = self.change(&mut state);
                let trial = commit(&self.store, &[head], &edits).unwrap();
                self.count("trial");
                self.remember(trial, state);
            }
            8 => self.publish_late(branch, head),
            9..=10 if self.model.heads.len() < BRANCHES => {
                let name = format!("branch{}", self.next_name);
                self.next_name += 1;
                assert_eq!(self.repo.branch(&name, &branch).unwrap(), head);
                self.count("branch");
                self.model.heads.insert(name, head);
            }
            9..=12 => self.merge(branch, head),
            13..=14 => self.revert(branch, head),
            15 => {
                // Forth and back, so that every kind of step follows each of the two.
                #[cfg(feature = "dense")]
                if !self.is_dense() {
                    self.repo.compact_dense(&self.store, &[], LIMIT).unwrap();
                    self.count("compact dense");
                    return;
                }
                #[cfg(feature = "dense")]
                self.leave_indexes_out();
                self.repo.compact(&self.store, &[], LIMIT).unwrap();
                self.count("compact");
            }
            16 => {
                for path in self.repo.unreferenced().unwrap() {
                    fs::remove_file(path).unwrap();
                    self.count("removed file");
                }
            }
            17 => self.back_up(),
            18 => {
                self.repo = quick(&self.file()).unwrap();
                self.store = self.repo.load(Verify::OnRead).unwrap();
                self.count("reopen");
            }
            _ => {
                self.store = self.repo.load_mapped(fs::read).unwrap();
                self.count("reload");
            }
        }
    }
    /// Every graph is the same without its indexes, and has the same ones afterwards.
    #[cfg(feature = "dense")]
    fn leave_indexes_out(&mut self) {
        for derived in Derived::ALL {
            self.repo.drop_index(derived).unwrap();
        }
        let without = self.repo.load(Verify::OnRead).unwrap();
        for tip in self.model.heads.values() {
            verify_history(&without, *tip, LIMIT).unwrap();
        }
        for derived in Derived::ALL {
            self.repo.build_index(derived, LIMIT).unwrap();
        }
        assert_eq!(self.repo.without().unwrap(), []);
        self.store = self.repo.load(Verify::OnRead).unwrap();
        for tip in self.model.heads.values() {
            verify_history(&self.store, *tip, LIMIT).unwrap();
        }
        self.count("reindex");
    }
    /// A commit whose parent is no longer the head is refused.
    fn publish_late(&mut self, branch: String, head: Pin) {
        let past = &self.model.commits[&head];
        let Some(before) = past.parents.first().copied() else {
            return;
        };
        let late = commit(&self.store, &[before], &[put(1, 77)]).unwrap();
        let refused = match self.random.below(2) {
            0 => self.repo.publish(&branch, &late, &[]),
            _ => self.repo.publish_packed(&branch, &late, &[]),
        };
        assert!(matches!(refused, Err(Failure::Graph(Error::Stale))));
        self.count("refused");
    }
    fn merge(&mut self, branch: String, ours: Pin) {
        let theirs = self.random.pick(self.model.heads.values().copied());
        let theirs = theirs.unwrap();
        if ours == theirs {
            return;
        }
        let model = &self.model;
        let common = &model.ancestors([ours]) & &model.ancestors([theirs]);
        let parents = common.iter().flat_map(|pin| &model.commits[pin].parents);
        let covered: BTreeSet<Pin> = parents.copied().collect();
        let latest: Vec<Pin> = common.difference(&covered).copied().collect();
        let merged = merge(&self.store, ours, theirs, LIMIT);
        let &[base] = &latest[..] else {
            assert!(matches!(merged, Err(Error::Unsupported)), "{merged:?}");
            self.count("several bases");
            return;
        };
        let [base, mine, other] = [base, ours, theirs].map(|pin| model.state(pin));
        self.bring(branch, merged.unwrap(), mine.bring(base, other), "merge");
    }
    fn revert(&mut self, branch: String, head: Pin) {
        let undone = self.random.pick(self.model.ancestors([head])).unwrap();
        let reverted = revert(&self.store, head, undone, LIMIT);
        let Some(before) = self.model.commits[&undone].parents.first() else {
            assert!(matches!(reverted, Err(Error::Unsupported)));
            return;
        };
        let [base, mine, other] = [undone, head, *before].map(|pin| self.model.state(pin));
        self.bring(branch, reverted.unwrap(), mine.bring(base, other), "revert");
    }
    fn bring(&mut self, to: String, found: Merged, expected: Option<State>, what: &'static str) {
        match (found, expected) {
            (Merged::Clean(next), Some(state)) => {
                self.count(what);
                self.publish(to, next, state);
            }
            (Merged::Conflicts(_), None) => self.count("conflict"),
            (found, expected) => panic!("{what}: {found:?} but {expected:?}"),
        }
    }
    /// Continue with the copy or with the original.
    fn back_up(&mut self) {
        let name = format!("copy{}", self.next_name);
        self.next_name += 1;
        let copy = self.repo.backup(&self.scratch.0.join(&name)).unwrap();
        assert_eq!(text_of(&copy, false).unwrap(), self.model.text());
        self.count("backup");
        if self.random.below(2) == 0 {
            self.store = copy.load(Verify::Now).unwrap();
            self.repo = copy;
            self.name = name;
            self.count("restore");
        }
    }
    /// Everything, read by somebody who has nothing but the files.
    fn check(&self, is_mapped: bool) {
        let reader = quick(&self.file()).unwrap();
        let (found, expected) = (text_of(&reader, is_mapped).unwrap(), self.model.text());
        assert!(found == expected, "{found}\nexpected\n{expected}");
        assert_eq!(reader.notes(NOTE).unwrap(), self.model.notes);
        seal::check_file(&self.file());
    }
    /// Replay all recorded edits too.
    fn check_edits(&self) {
        let reader = quick(&self.file()).unwrap();
        let store = reader.load(Verify::Now).unwrap();
        for tip in self.model.heads.values() {
            let commits = self.model.ancestors([*tip]).len();
            assert_eq!(verify_history(&store, *tip, LIMIT), Ok(commits));
        }
    }
    fn check_elsewhere(&self) {
        let file = self.file();
        let out = again("a_reader_in_another_process", &[file.to_str().unwrap()]).output();
        let out = out.unwrap();
        assert!(out.status.success(), "{out:?}");
        let found = fs::read_to_string(self.scratch.0.join("found")).unwrap();
        assert!(found == self.model.text());
    }
}
#[test]
fn a_reader_in_another_process() {
    let Some(told) = told() else { return };
    let file = Path::new(&told[0]);
    let text = text_of(&quick(file).unwrap(), true).unwrap();
    fs::write(file.with_file_name("found"), text).unwrap();
}
#[test]
fn every_state_of_a_random_history_can_be_read_again() {
    let export = env::var_os(EXPORT).map(PathBuf::from);
    let (seeds, steps) = (amount(6, 60), amount(50, 160));
    let mut counts = BTreeMap::new();
    for seed in 0..seeds {
        let mut world = World::new(seed);
        for step in 0..steps {
            world.step();
            world.check(step % 2 == 0);
            if step % 10 == 9 {
                world.check_elsewhere();
                world.check_edits();
            }
            if step % 25 == 24 {
                if let Some(to) = &export {
                    world.export(to, &format!("{seed}-{step}"));
                }
            }
        }
        for (what, count) in world.counts {
            *counts.entry(what).or_insert(0) += count;
        }
    }
    println!("{counts:?}");
    for what in [
        "backup",
        "branch",
        "compact",
        "conflict",
        "merge",
        "packed",
        "refused",
        "reload",
        "removed file",
        "reopen",
        "restore",
        "revert",
        "trial",
    ] {
        assert!(counts.contains_key(what), "no {what}: {counts:?}");
    }
}

// ---- For another reader ----

impl World {
    /// Keep this repository, and damaged copies of it, each with what this
    /// code says about it.
    fn export(&self, to: &Path, name: &str) {
        #[cfg(feature = "dense")]
        self.export_bare(&to.join(format!("{name}-bare")));
        let keep = |name: &str, damage: &mut dyn FnMut(&Path)| {
            let dir = to.join(name);
            fs::create_dir(&dir).unwrap();
            for path in fs::read_dir(&self.scratch.0).unwrap() {
                let path = path.unwrap().path();
                let file = path.file_name().unwrap().to_str().unwrap();
                let rest = file.strip_prefix(&self.name);
                // One of copy1 and copy10 is not a part of the other.
                let rest = rest.filter(|r| r.is_empty() || r.starts_with(['.', '-']));
                if let Some(rest) = rest.filter(|r| *r != "-shm") {
                    fs::copy(&path, dir.join(format!("graph{rest}"))).unwrap();
                }
            }
            damage(&dir);
            // On a copy, since opening a repository changes its log.
            let copy = Scratch::new("judged");
            copy_files(&dir, &copy.0);
            let found = quick(&copy.file()).and_then(|repo| {
                check_all(&repo)?;
                repo.notes(NOTE)?;
                repo.check_heads(&repo.load(Verify::Now)?, LIMIT)?;
                text_of(&repo, false)
            });
            let found = found.unwrap_or_else(|_| "refused\n".into());
            fs::write(dir.join("expected"), &found).unwrap();
            found
        };
        assert_eq!(keep(name, &mut |_| ()), self.model.text());
        let r = &mut Random(self.next_edge | 1);
        for (n, how) in [
            "pack byte",
            "pack cut",
            "pack gone",
            "row byte",
            "row gone",
            "head",
            "count",
            "meta",
            "feature",
            "feature gone",
            "branch renamed",
            "branch gone",
            "note gone",
        ]
        .into_iter()
        .cycle()
        .take(48)
        .enumerate()
        {
            keep(&format!("{name}-{n}"), &mut |dir| damage(how, dir, r));
        }
    }
}
#[cfg(feature = "dense")]
impl World {
    /// In the dense form and without its indexes. Another reader can follow every edit of
    /// it all the same.
    fn export_bare(&self, dir: &Path) {
        let bare = self.repo.backup(&self.scratch.0.join("bare")).unwrap();
        let mut bare = bare;
        let store = bare.load(Verify::Now).unwrap();
        bare.compact_dense(&store, &[], LIMIT).unwrap();
        for derived in Derived::ALL {
            assert_eq!(bare.drop_index(derived).unwrap().len(), 1);
        }
        for path in bare.unreferenced().unwrap() {
            fs::remove_file(path).unwrap();
        }
        let store = bare.load(Verify::Now).unwrap();
        for tip in self.model.heads.values() {
            verify_history(&store, *tip, LIMIT).unwrap();
        }
        drop(bare);
        fs::create_dir(dir).unwrap();
        for path in fs::read_dir(&self.scratch.0).unwrap() {
            let path = path.unwrap().path();
            let file = path.file_name().unwrap().to_str().unwrap();
            let rest = file.strip_prefix("bare").filter(|rest| *rest != "-shm");
            if let Some(rest) = rest {
                fs::rename(&path, dir.join(format!("graph{rest}"))).unwrap();
            }
        }
        fs::write(dir.join("expected"), self.model.text()).unwrap();
    }
}
fn damage(how: &str, dir: &Path, r: &mut Random) {
    let packs = fs::read_dir(dir).unwrap().map(|e| e.unwrap().path());
    let mut packs: Vec<_> = packs
        .filter(|p| p.extension().is_some_and(|e| e == "pack"))
        .collect();
    packs.sort();
    if let (Some(pack), Some(what)) = (r.pick(packs), how.strip_prefix("pack ")) {
        let mut bytes = fs::read(&pack).unwrap();
        let at = r.below(bytes.len());
        match what {
            "byte" => bytes[at] ^= 1 << r.below(8),
            "cut" => bytes.truncate(at),
            _ => return fs::remove_file(pack).unwrap(),
        }
        return fs::write(pack, bytes).unwrap();
    }
    let db = rusqlite::Connection::open(dir.join("graph")).unwrap();
    let sql = match how {
        "row byte" => {
            "UPDATE knotrail_part
             SET data=CAST(substr(data,1,?1%length(data)) || x'5a' || substr(data,?1%length(data)+2) AS BLOB)
             WHERE part=(SELECT part FROM knotrail_part ORDER BY (part*?1)%97 LIMIT 1)"
        }
        "row gone" => {
            "DELETE FROM knotrail_segment
             WHERE sequence=(SELECT sequence FROM knotrail_segment ORDER BY (sequence*?1)%97 LIMIT 1)"
        }
        "count" => "UPDATE knotrail_head SET commits=commits+?1%3-1 WHERE branch='main'",
        "meta" => "UPDATE knotrail_meta SET format=2+(?1%4=0), state=(?1%4<>1), copy=iif(?1%4=2,zeroblob(32),copy)",
        "feature" => {
            "INSERT INTO knotrail_feature VALUES
             ('later',1,CASE ?1%4 WHEN 0 THEN 'read' WHEN 1 THEN 'write' WHEN 2 THEN 'none' ELSE 'other' END)"
        }
        // Without such a list in it this does no harm.
        "feature gone" => "DELETE FROM knotrail_feature WHERE name='lists' AND ?1",
        "branch renamed" => "UPDATE knotrail_head SET branch=branch || ?1 WHERE branch='main'",
        "branch gone" => "DELETE FROM knotrail_head WHERE branch='main' AND ?1",
        "note gone" => {
            "DELETE FROM knotrail_note
             WHERE sequence=(SELECT sequence FROM knotrail_note ORDER BY (sequence*?1)%97 LIMIT 1)"
        }
        _ => {
            "UPDATE knotrail_head SET tip=CAST(substr(tip,1,?1%32) || x'5a' || substr(tip,?1%32+2) AS BLOB)
             WHERE branch='main'"
        }
    };
    db.execute(sql, [1 + r.below(1 << 20) as i64]).unwrap();
    // Whoever changes it on purpose can seal it. Then the rest has to be told apart
    // too.
    if r.below(2) == 0 {
        seal::seal(&db);
    }
}
