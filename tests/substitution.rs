#![cfg(all(feature = "compute", feature = "sqlite"))]
//! Replacing part of a graph, checked against graphs built from nothing.
use knotrail::{
    compute::{Call, Operations, Options, Refusal as Stopped, Session},
    ordered2::*,
    pin,
    substitution::*,
    Error, Id, Pin,
};
use std::{collections::BTreeSet, path::Path};

const MAIN: &str = "main";
const LIMITS: Options = Options {
    operations: 1000,
    workers: 1,
    remembered: 0,
    ..Options::DEFAULT
};
/// Reads its first input of the tick before.
const BEFORE: &str = "Before";
/// Refuses this number.
const UNLUCKY: i64 = 13;
struct Sheet;
impl Operations for Sheet {
    type Value = i64;
    type Error = ();
    fn version(&self) -> Pin {
        pin(b"test/sheet/1")
    }
    fn identity(&self, value: &i64) -> Pin {
        pin(&value.to_le_bytes())
    }
    fn delay(&self, edge: &Outgoing<'_>) -> u64 {
        (edge.record.label == BEFORE).into()
    }
    fn run(&self, call: Call<'_, i64>) -> Result<i64, ()> {
        let values = || call.inputs.iter().filter_map(|input| input.value());
        let result = match call.node.record.label {
            "Input" => call.observed.copied().unwrap_or(0),
            "Sum" => values().sum(),
            "Twice" => values().sum::<i64>() * 2,
            "Negative" => -values().sum::<i64>(),
            // Looks at how its input came about and not at the value.
            "Audit" => {
                let histories = call.inputs.iter().filter_map(|input| input.history());
                histories
                    .map(|h| i64::from(h[0]) << 8 | i64::from(h[1]))
                    .sum()
            }
            _ => return Err(()),
        };
        (result != UNLUCKY).then_some(result).ok_or(())
    }
}
fn node(id: Id, label: &str) -> Edit {
    Edit::PutNode(id, Body::new(label, id, &[]).unwrap())
}
fn wire(id: Id, target: Id, role: &str) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.,
        body: Body::new(role, id, &[]).unwrap(),
    }
}
fn row(owner: Id, uses: &[(Id, Id)]) -> Edit {
    let uses = uses.iter().map(|(id, target)| wire(*id, *target, "Input"));
    Edit::SetRow(owner, uses.collect())
}
/// Two inputs, 3 = 1 + 1, 4 = 3 + 2, and a reader of each of those.
fn sheet() -> Vec<Edit> {
    vec![
        node(1, "Input"),
        node(2, "Input"),
        node(3, "Sum"),
        node(4, "Sum"),
        node(5, "Sum"),
        node(6, "Negative"),
        row(3, &[(10, 1), (11, 1)]),
        row(4, &[(12, 3), (13, 2)]),
        row(5, &[(14, 4)]),
        row(6, &[(15, 4)]),
    ]
}
fn stored() -> (Repository, Pin) {
    let mut db = Repository::create(Path::new(":memory:"), Durability::Device).unwrap();
    let first = commit(&Store::new(), &[], &sheet()).unwrap();
    let root = db.publish(MAIN, &first, &[]).unwrap();
    (db, root)
}
fn panel(ticks: &[(i64, i64)]) -> Panel<Sheet, impl Fn() -> Sheet> {
    Panel {
        operations: || Sheet,
        options: LIMITS,
        observations: ticks.iter().map(|(a, b)| vec![(1, *a), (2, *b)]).collect(),
        from: 0,
        scope: Scope::Readers,
        watched: BTreeSet::new(),
        needed: 1,
    }
}
const TICKS: &[(i64, i64)] = &[(0, 0), (7, 1), (-4, 2)];
type Tried = Result<Trial<Behaviour>, Refusal<Stopped<()>>>;
fn propose(db: &mut Repository, original: Pin, region: &[Id], edits: &[Edit]) -> Tried {
    let proposal = Proposal {
        original,
        region: &region.iter().copied().collect(),
        edits,
    };
    substitute(db, MAIN, proposal, &panel(TICKS))
}
fn misfit(db: &mut Repository, root: Pin, region: &[Id], edits: &[Edit]) -> Misfit {
    let refused = propose(db, root, region, edits);
    let Err(Refusal::Misfit(misfit)) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(db.head(MAIN).unwrap(), Some(root));
    misfit
}
fn state(store: &Store<'_>, commit: Pin) -> Pin {
    Graph::open(store, commit).unwrap().state()
}
#[test]
fn one_occurrence_replaces_two_and_two_replace_one() {
    let (mut db, root) = stored();
    // Many to one: 4 = 2 * 1 + 2 becomes 7 = 1 + 1 + 2.
    let merged = [
        node(7, "Sum"),
        row(7, &[(20, 1), (21, 1), (22, 2)]),
        row(4, &[]),
        row(3, &[]),
        Edit::RemoveNode(3),
        Edit::RemoveNode(4),
        Edit::ReplaceEdge(wire(14, 7, "Input")),
        Edit::ReplaceEdge(wire(15, 7, "Input")),
    ];
    let one = propose(&mut db, root, &[3, 4], &merged).unwrap();
    assert_eq!(*one.verdict(), Verdict::Accepted);
    assert_eq!(one.candidate.part.region, [7].into());
    assert!(one.unused.is_empty());
    let uses = |side: &Side<Behaviour>| -> Vec<_> {
        let outputs = side.part.boundary.outputs.iter();
        outputs.map(|e| (e.owner, e.edge, e.target)).collect()
    };
    assert_eq!(uses(&one.original), [(5, 14, 4), (6, 15, 4)]);
    assert_eq!(uses(&one.candidate), [(5, 14, 7), (6, 15, 7)]);
    let tip = one.receipt.candidate;
    assert_eq!(db.head(MAIN).unwrap(), Some(tip));

    // One to many, with a part that nothing needs.
    let split = [
        node(8, "Twice"),
        node(9, "Twice"),
        row(8, &[(23, 1)]),
        row(9, &[(24, 2)]),
        row(7, &[(20, 8), (22, 2)]),
    ];
    let two = propose(&mut db, tip, &[7], &split).unwrap();
    assert_eq!(*two.verdict(), Verdict::Accepted);
    assert_eq!(two.candidate.part.region, [7, 8, 9].into());
    assert_eq!(two.unused, [9].into());

    // Both versions of every step can still be run, and give the same.
    let store = db.load(Verify::Now).unwrap();
    let run = |commit| {
        let g = Graph::open(&store, commit).unwrap();
        let mut s = Session::new(Sheet, &g, LIMITS).unwrap();
        let ticks = TICKS.iter().zip(0..);
        let results = ticks.map(|((a, b), tick)| {
            s.observe(&g, [(1, *a), (2, *b)]).unwrap();
            [5, 6].map(|id| *s.value(tick, id).unwrap())
        });
        results.collect::<Vec<_>>()
    };
    let expected = [[0, 0], [15, -15], [-6, 6]];
    for commit in [root, tip, two.receipt.candidate] {
        assert_eq!(run(commit), expected);
    }
}
#[test]
fn a_proposal_may_change_its_region_and_nothing_else() {
    let (mut db, root) = stored();
    let mut try_it = |region: &[Id], edits: &[Edit]| misfit(&mut db, root, region, edits);
    assert_eq!(try_it(&[4], &[node(4, "Sum")]), Misfit::Unchanged);
    assert_eq!(try_it(&[4], &[node(3, "Twice")]), Misfit::Occurrence(3));
    let gone = [Edit::RemoveNode(5), row(5, &[])];
    assert_eq!(try_it(&[4], &gone), Misfit::Occurrence(5));
    // The reader of the region may read another part of it, and only that.
    let reader = |edge| [node(4, "Twice"), Edit::ReplaceEdge(edge)];
    assert_eq!(try_it(&[4], &reader(wire(14, 2, "Input"))), Misfit::Use(14));
    assert_eq!(try_it(&[4], &reader(wire(14, 4, BEFORE))), Misfit::Use(14));
    let heavier = EdgeDecl {
        weight: 2.,
        ..wire(14, 4, "Input")
    };
    assert_eq!(try_it(&[4], &reader(heavier)), Misfit::Use(14));
    let edits = [node(4, "Twice"), Edit::RemoveEdge(15)];
    assert_eq!(try_it(&[4], &edits), Misfit::Use(15));
    let edits = [Edit::InsertEdge(5, 0, wire(30, 4, "Input"))];
    assert_eq!(try_it(&[4], &edits), Misfit::Use(14));
    // A region must say so if it starts to depend on something else. Here it
    // would even depend on itself.
    for (target, edge) in [(1, 12), (5, 12)] {
        let edits = [Edit::ReplaceEdge(wire(edge, target, "Input"))];
        assert_eq!(try_it(&[4], &edits), Misfit::Input(edge));
    }
}
#[test]
fn a_port_that_changes_is_a_difference_the_panel_cannot_judge() {
    let (mut db, root) = stored();
    let other_port = EdgeDecl {
        port: 1,
        ..wire(14, 4, "Input")
    };
    let trial = propose(&mut db, root, &[4], &[Edit::ReplaceEdge(other_port)]).unwrap();
    assert_eq!(*trial.verdict(), Verdict::Rejected);
    let (a, b) = (&trial.original.evidence, &trial.candidate.evidence);
    assert_eq!(a.first_difference(b), Some((0, Point::Use(14))));
}
#[test]
fn a_replacement_that_agreed_can_differ_later_and_be_taken_back() {
    let (mut db, root) = stored();
    // Reads the second 1 one tick late. Equal inputs hide it.
    let late = [
        row(3, &[(10, 1)]),
        Edit::InsertEdge(3, 1, wire(11, 1, BEFORE)),
    ];
    let propose = |db: &mut Repository, ticks: &[(i64, i64)]| {
        let proposal = Proposal {
            original: root,
            region: &[3].into(),
            edits: &late,
        };
        substitute(db, MAIN, proposal, &panel(ticks)).unwrap()
    };
    let short = [(0, 0), (0, 5)];
    let accepted = propose(&mut db, &short);
    assert_eq!(*accepted.verdict(), Verdict::Accepted);
    let bad = accepted.receipt.candidate;

    // Work goes on elsewhere.
    let mut store = db.load(Verify::Now).unwrap();
    let later = commit(&store, &[bad], &[node(6, "Twice")]).unwrap();
    db.publish(MAIN, &later, &[]).unwrap();
    let tip = later.pin();
    later.admit(&mut store).unwrap();

    // The receipt is found again, reproduced, and fails a longer panel.
    let kept = receipts(&db, bad).unwrap();
    assert_eq!(kept, std::slice::from_ref(&accepted.receipt));
    let same = requalify(&mut store, &kept[0], &panel(&short)).unwrap();
    assert_eq!(same.is_reproduced, Some(true));
    let longer = [short[0], short[1], (7, 5)];
    let again = requalify(&mut store, &kept[0], &panel(&longer)).unwrap();
    assert_eq!(again.is_reproduced, None);
    assert_eq!(*again.trial.verdict(), Verdict::Rejected);
    let (a, b) = (&again.trial.original, &again.trial.candidate);
    let difference = a.evidence.first_difference(&b.evidence);
    assert_eq!(difference, Some((2, Point::Use(12))));

    // Taking it back keeps the later work and all of the history.
    let Merged::Clean(back) = revert(&store, tip, bad, 10).unwrap() else {
        panic!("nothing else touched that row");
    };
    let pin = db.publish(MAIN, &back, &[]).unwrap();
    let store = db.load(Verify::Now).unwrap();
    let mut wanted = sheet();
    wanted.push(node(6, "Twice"));
    let fresh = Store::new();
    let wanted = commit(&fresh, &[], &wanted).unwrap();
    let mut fresh = fresh;
    let wanted = wanted.admit(&mut fresh).unwrap();
    assert_eq!(state(&store, pin), state(&fresh, wanted));
    assert_ne!(state(&store, bad), state(&store, root));
}
#[test]
fn taking_back_restores_the_exact_state_or_names_the_conflict() {
    let (mut db, root) = stored();
    let split = [
        node(7, "Sum"),
        row(7, &[(20, 2)]),
        row(4, &[(12, 3), (13, 7)]),
    ];
    let trial = propose(&mut db, root, &[4], &split).unwrap();
    let new = trial.receipt.candidate;
    let mut store = db.load(Verify::Now).unwrap();
    let undo = |store: &Store<'_>, tip| match revert(store, tip, new, 10).unwrap() {
        Merged::Clean(commit) => Ok(commit),
        Merged::Conflicts(conflicts) => Err(conflicts),
    };
    let back = undo(&store, new).unwrap();
    assert_eq!(back.parents(), [new]);
    let pin = back.admit(&mut store).unwrap();
    assert_eq!(state(&store, pin), state(&store, root));

    // The same row changed since.
    let same_row = commit(&store, &[new], &[Edit::RemoveEdge(12)]).unwrap();
    let same_row = same_row.admit(&mut store).unwrap();
    assert_eq!(undo(&store, same_row).unwrap_err(), [Conflict::Row(4)]);
    // Something else started to read what would go.
    let reader = commit(&store, &[new], &[row(5, &[(14, 4), (31, 7)])]).unwrap();
    let reader = reader.admit(&mut store).unwrap();
    let conflicts = undo(&store, reader).unwrap_err();
    assert_eq!(conflicts, [Conflict::Combined(Error::Missing)]);

    let refusal = |ours, undone| revert(&store, ours, undone, 10).unwrap_err();
    assert_eq!(refusal(root, new), Error::Missing);
    assert_eq!(refusal(new, root), Error::Unsupported);
}
#[test]
fn a_verdict_and_its_receipt_are_published_together_or_not_at_all() {
    let (mut db, root) = stored();
    let count = |db: &Repository| receipts(db, root).unwrap().len();
    let rejected = propose(&mut db, root, &[3], &[node(3, "Negative")]).unwrap();
    assert_eq!(*rejected.verdict(), Verdict::Rejected);
    assert_eq!((db.head(MAIN).unwrap(), count(&db)), (Some(root), 0));

    // A rejected trial can be kept, and its candidate built again.
    rejected.receipt.keep(&mut db).unwrap();
    rejected.receipt.keep(&mut db).unwrap();
    assert_eq!(count(&db), 1);
    let store = db.load(Verify::Now).unwrap();
    assert!(Graph::open(&store, rejected.receipt.candidate).is_err());
    let kept = receipts(&db, rejected.receipt.candidate).unwrap();
    let rebuilt = kept[0].rebuild(&store).unwrap();
    assert_eq!(rebuilt.pin(), rejected.receipt.candidate);

    // An operation refuses. There is no verdict then.
    let unlucky = [node(3, "Unknown")];
    let refused = propose(&mut db, root, &[3], &unlucky).unwrap_err();
    let Refusal::Contract(Stopped::Operation { node: 3, .. }) = refused else {
        panic!("{refused:?}");
    };
    // The branch moves before the proposal.
    let store = db.load(Verify::Now).unwrap();
    let next = commit(&store, &[root], &[node(6, "Twice")]).unwrap();
    db.publish(MAIN, &next, &[]).unwrap();
    let stale = propose(&mut db, root, &[3], &[node(3, "Negative")]).unwrap_err();
    assert!(matches!(
        stale,
        Refusal::Failed(Failure::Graph(Error::Stale))
    ));
    assert_eq!((db.head(MAIN).unwrap(), count(&db)), (Some(next.pin()), 1));
}
/// Lets somebody else publish while it looks.
struct Raced<'a> {
    file: &'a Path,
    next: Commit,
}
impl Contract for Raced<'_> {
    type Evidence = ();
    type Error = Failure;
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn span(&self) -> Span {
        Span {
            from: 0,
            judged: 0..0,
        }
    }
    fn observe(&self, _: &mut Version<'_>) -> Result<(), Failure> {
        let mut other = Repository::open(self.file, Durability::Device)?;
        if other.head(MAIN)? != Some(self.next.pin()) {
            other.publish(MAIN, &self.next, &[])?;
        }
        Ok(())
    }
    fn judge(&self, _: &(), _: &()) -> Verdict {
        Verdict::Accepted
    }
    fn encode(&self, _: &()) -> Vec<u8> {
        vec![]
    }
}
#[test]
fn a_branch_that_moves_during_the_trial_wins() {
    let dir = std::env::temp_dir().join(format!("knotrail-raced-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("db");
    let mut db = Repository::create(&file, Durability::Device).unwrap();
    let store = Store::new();
    let first = commit(&store, &[], &sheet()).unwrap();
    let root = db.publish(MAIN, &first, &[]).unwrap();
    let store = db.load(Verify::Now).unwrap();
    let next = commit(&store, &[root], &[node(6, "Twice")]).unwrap();
    let raced = Raced {
        file: &file,
        next: next.clone(),
    };
    let proposal = Proposal {
        original: root,
        region: &[3].into(),
        edits: &[node(3, "Negative")],
    };
    let lost = substitute(&mut db, MAIN, proposal, &raced).unwrap_err();
    assert!(matches!(
        lost,
        Refusal::Failed(Failure::Graph(Error::Stale))
    ));
    assert_eq!(db.head(MAIN).unwrap(), Some(next.pin()));
    // Neither the commit nor its receipt is there.
    assert!(receipts(&db, root).unwrap().is_empty());
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn receipts_survive_a_copy_and_refuse_damage() {
    let (mut db, root) = stored();
    let split = [row(3, &[(10, 1)]), node(3, "Twice")];
    let trial = propose(&mut db, root, &[3], &split).unwrap();
    assert_eq!(*trial.verdict(), Verdict::Accepted);
    let dir = std::env::temp_dir().join(format!("knotrail-receipts-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let copy = db.backup(&dir.join("copy")).unwrap();
    assert_eq!(
        receipts(&copy, root).unwrap(),
        std::slice::from_ref(&trial.receipt)
    );
    drop(copy);
    std::fs::remove_dir_all(dir).unwrap();

    let bytes = trial.receipt.encode().unwrap();
    assert_eq!(Receipt::decode(&bytes).unwrap(), trial.receipt);
    for len in 0..bytes.len() {
        assert!(Receipt::decode(&bytes[..len]).is_err());
    }
    let more = [&bytes[..], &[0]].concat();
    assert_eq!(Receipt::decode(&more), Err(Error::Invalid));
    // An occurrence that is listed twice.
    let both = Receipt {
        region: [3, 4].into(),
        ..Receipt::decode(&bytes).unwrap()
    };
    let (three, four) = (3u64.to_le_bytes(), 4u64.to_le_bytes());
    let listed = [three, four].concat();
    let mut damaged = both.encode().unwrap();
    let at = damaged.windows(16).position(|w| w == listed).unwrap();
    damaged[at..at + 8].copy_from_slice(&four);
    let content = damaged.len() - 32;
    let digest = pin(&damaged[..content]);
    damaged[content..].copy_from_slice(&digest);
    assert_eq!(Receipt::decode(&damaged), Err(Error::Invalid));

    let mut store = db.load(Verify::Now).unwrap();
    let kept = receipts(&db, root).unwrap().remove(0);
    let mut again = |receipt| {
        let again = requalify(&mut store, receipt, &panel(TICKS)).unwrap();
        again.is_reproduced
    };
    assert_eq!(again(&kept), Some(true));
    let opposite = Receipt {
        verdict: Verdict::Rejected,
        ..kept.clone()
    };
    assert_eq!(again(&opposite), Some(false));
}
#[test]
fn a_panel_needs_something_to_compare() {
    let mut store = Store::new();
    let root = commit(&store, &[], &sheet()).unwrap();
    let root = root.admit(&mut store).unwrap();
    // Nothing reads 6, so nothing at its boundary can differ.
    let region = [6].into();
    let edits = [node(6, "Twice")];
    let proposal = Proposal {
        original: root,
        region: &region,
        edits: &edits,
    };
    let blind = trial(&mut store, proposal, &panel(TICKS)).unwrap();
    let nothing = Verdict::Insufficient(Gap::Nothing.to_string());
    assert_eq!(*blind.verdict(), nothing);
    let mut watching = panel(TICKS);
    watching.watched.insert(6);
    let seen = trial(&mut store, proposal, &watching).unwrap();
    assert_eq!(*seen.verdict(), Verdict::Rejected);
    let (a, b) = (&seen.original.evidence, &seen.candidate.evidence);
    assert_eq!(a.first_difference(b), Some((1, Point::Occurrence(6))));
    assert_ne!(watching.version(), panel(TICKS).version());
}
#[test]
fn a_region_is_found_between_results_and_inputs() {
    let mut store = Store::new();
    let root = commit(&store, &[], &sheet()).unwrap();
    let root = root.admit(&mut store).unwrap();
    let g = Graph::open(&store, root).unwrap();
    let find = |results: &[Id], inputs: &[Id]| {
        between(&g, results.to_vec(), &inputs.iter().copied().collect())
    };
    assert_eq!(find(&[4], &[1, 2]), Ok([3, 4].into()));
    assert_eq!(find(&[5, 6], &[4]), Ok([5, 6].into()));
    assert_eq!(find(&[99], &[]), Err(Error::Missing));
    assert_eq!(boundary(&g, &BTreeSet::new()), Err(Error::Invalid));
}
#[test]
fn a_resource_is_needed_as_long_as_any_kept_commit_names_it() {
    const WEIGHTS: &str = "weights";
    let layer = |id: Id, weights: Option<&str>| {
        let named: Vec<_> = weights
            .map(|w| (WEIGHTS, Value::Text(w)))
            .into_iter()
            .collect();
        Edit::PutNode(id, Body::new("Layer", id, &named).unwrap())
    };
    let scaled = EdgeDecl {
        body: Body::new("Input", 1, &[(WEIGHTS, Value::Text("d"))]).unwrap(),
        ..wire(10, 1, "Input")
    };
    let mut store = Store::new();
    let mut tips: Vec<Pin> = vec![];
    for edits in [
        vec![
            layer(1, Some("a")),
            layer(2, Some("b")),
            layer(3, Some("b")),
        ],
        vec![layer(2, None)],
        vec![layer(1, Some("c")), layer(3, None)],
        vec![Edit::SetRow(3, vec![scaled])],
    ] {
        let parents: Vec<Pin> = tips.last().copied().into_iter().collect();
        let next = commit(&store, &parents, &edits).unwrap();
        tips.push(next.admit(&mut store).unwrap());
    }
    let needed = |commits: &[Pin]| {
        let weights = |record: &Record<'_>| match record.get(WEIGHTS) {
            Some(Value::Text(name)) => Some(name.to_string()),
            _ => None,
        };
        resources(&store, commits.to_vec(), weights)
    };
    let names = |names: &[&str]| Ok(names.iter().map(|n| n.to_string()).collect());
    assert_eq!(needed(&tips[2..3]), names(&["c"]));
    // A use can name one too, whether it is read first or as a difference.
    assert_eq!(needed(&tips[3..]), names(&["c", "d"]));
    assert_eq!(needed(&tips[2..]), names(&["c", "d"]));
    // The second still needs b for another layer.
    assert_eq!(needed(&tips[1..3]), names(&["a", "b", "c"]));
    assert_eq!(needed(&[tips[2], tips[0]]), names(&["a", "b", "c"]));
    assert_eq!(needed(&[tips[2], [9; 32]]), Err(Error::Missing));
}

/// Everything outside the region, read without the help of any difference.
/// Uses of the region are listed without what may change about them.
fn outside(g: &Graph<'_>, region: &BTreeSet<Id>) -> Vec<String> {
    let nodes = g.nodes().unwrap().into_iter();
    let mut seen = vec![];
    for node in nodes.filter(|node| !region.contains(&node.id)) {
        seen.push(format!("{node:?}"));
        for mut e in g.row(node.id).unwrap().uses().iter().copied() {
            let is_reader = region.contains(&e.target);
            if is_reader {
                (e.target, e.port) = (0, 0);
            }
            seen.push(format!("{is_reader} {e:?}"));
        }
    }
    seen
}
#[test]
fn random_proposals_fit_exactly_if_nothing_outside_differs() {
    let mut x = 1u64;
    let mut below = |n: u64| {
        x = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (x >> 33) % n
    };
    let (mut fits, mut misfits) = (0, 0);
    for _ in 0..4000 {
        let mut store = Store::new();
        let root = commit(&store, &[], &sheet()).unwrap();
        let root = root.admit(&mut store).unwrap();
        let region: BTreeSet<Id> = (0..1 + below(3)).map(|_| 3 + below(3)).collect();
        // Mostly inside, sometimes not.
        let mut some = |new: bool| match below(8) {
            0 => 1 + below(6),
            1..=3 if new => 7 + below(2),
            _ => *region
                .iter()
                .nth(below(region.len() as u64) as usize)
                .unwrap(),
        };
        let picks: Vec<[Id; 3]> = (0..3)
            .map(|_| [some(true), some(true), some(false)])
            .collect();
        let mut edits = vec![];
        for (i, [a, b, old]) in (0..).zip(picks) {
            edits.extend(match below(6) {
                0 => vec![node(a, "Twice")],
                1 => vec![node(a, "Sum"), row(a, &[(40 + i, b)])],
                2 => vec![Edit::ReplaceEdge(wire(10 + below(6), b, "Input"))],
                3 => vec![Edit::RemoveEdge(10 + below(6))],
                4 => vec![row(old, &[]), Edit::RemoveNode(old)],
                _ => vec![node(a, "Sum"), Edit::ReplaceEdge(wire(14, a, "Input"))],
            });
        }
        let Ok(next) = commit(&store, &[root], &edits) else {
            continue;
        };
        let new = next.clone().admit(&mut store).unwrap();
        let (old, new) = (
            Graph::open(&store, root).unwrap(),
            Graph::open(&store, new).unwrap(),
        );
        let ids =
            |g: &Graph<'_>| -> BTreeSet<Id> { g.nodes().unwrap().iter().map(|n| n.id).collect() };
        let added = &ids(&new) - &ids(&old);
        let left = &(&region & &ids(&new)) | &added;
        let inputs = |g: &Graph<'_>, region: &BTreeSet<Id>| -> BTreeSet<Id> {
            let uses = region.iter().flat_map(|id| {
                let row = g.row(*id).unwrap();
                row.uses().iter().map(|e| e.target).collect::<Vec<_>>()
            });
            uses.filter(|id| !region.contains(id)).collect()
        };
        let is_fit = old.state() != new.state()
            && outside(&old, &region) == outside(&new, &left)
            && inputs(&new, &left).is_subset(&inputs(&old, &region));
        let mut store = Store::new();
        let root = commit(&store, &[], &sheet()).unwrap();
        let root = root.admit(&mut store).unwrap();
        let proposal = Proposal {
            original: root,
            region: &region,
            edits: &edits,
        };
        let outcome = trial(&mut store, proposal, &Anything);
        assert_eq!(outcome.is_ok(), is_fit, "{region:?} {edits:?} {outcome:?}");
        match is_fit {
            true => fits += 1,
            false => misfits += 1,
        }
    }
    assert!(fits > 300 && misfits > 300, "{fits} {misfits}");
}
/// Accepts whatever fits.
struct Anything;
impl Contract for Anything {
    type Evidence = ();
    type Error = ();
    fn version(&self) -> Pin {
        [2; 32]
    }
    fn span(&self) -> Span {
        Span {
            from: 0,
            judged: 0..0,
        }
    }
    fn observe(&self, _: &mut Version<'_>) -> Result<(), ()> {
        Ok(())
    }
    fn judge(&self, _: &(), _: &()) -> Verdict {
        Verdict::Accepted
    }
    fn encode(&self, _: &()) -> Vec<u8> {
        vec![]
    }
}
#[test]
fn a_panel_over_the_graph_notices_what_one_over_the_readers_cannot() {
    let (db, root) = stored();
    let mut store = db.load(Verify::Now).unwrap();
    let audited = commit(&store, &[root], &[node(5, "Audit")]).unwrap();
    let original = audited.admit(&mut store).unwrap();
    let same_numbers = [node(3, "Twice"), row(3, &[(10, 1)])];
    let broken_spare = [node(8, "Unknown")];
    let spare_cycle = [
        node(8, "Sum"),
        node(9, "Sum"),
        row(8, &[(30, 9)]),
        row(9, &[(31, 8)]),
    ];
    let mut verdict = |edits: &[Edit], scope| {
        let proposal = Proposal {
            original,
            region: &[3].into(),
            edits,
        };
        let panel = Panel {
            scope,
            ..panel(TICKS)
        };
        trial(&mut store, proposal, &panel).map(|done| done.receipt.verdict)
    };
    assert!(matches!(
        verdict(&same_numbers, Scope::Readers),
        Ok(Verdict::Accepted)
    ));
    assert!(matches!(
        verdict(&same_numbers, Scope::Graph),
        Ok(Verdict::Rejected)
    ));
    for edits in [&broken_spare[..], &spare_cycle] {
        assert!(matches!(
            verdict(edits, Scope::Readers),
            Ok(Verdict::Accepted)
        ));
        assert!(matches!(
            verdict(edits, Scope::Graph),
            Err(Refusal::Contract(_))
        ));
    }
}
#[test]
fn a_tick_that_only_one_version_has_is_a_difference() {
    let seen = Seen {
        port: 0,
        value: None,
    };
    let tick = std::collections::BTreeMap::from([(Point::Use(1), seen)]);
    let (short, long) = (
        Behaviour(vec![tick.clone()]),
        Behaviour(vec![tick.clone(), tick]),
    );
    assert_eq!(short.first_difference(&long), Some((1, Point::Use(1))));
    assert_eq!(long.first_difference(&short), Some((1, Point::Use(1))));
    assert_eq!(long.first_difference(&long), None);
}
#[test]
fn an_occurrence_declared_again_keeps_its_empty_row() {
    let (db, root) = stored();
    let mut store = db.load(Verify::Now).unwrap();
    let mut put = |parent, edits: &[Edit]| {
        let next = commit(&store, &[parent], edits).unwrap();
        next.admit(&mut store).unwrap()
    };
    let gone = put(root, &[row(6, &[]), Edit::RemoveNode(6)]);
    // The same declaration comes back and reads nothing.
    let mut tip = put(gone, &[node(6, "Negative")]);
    let again = tip;
    // The newest commit is found at once, however long the history is.
    for label in ["Sum", "Negative", "Sum"] {
        tip = put(tip, &[node(5, label)]);
    }
    let taken_back = revert(&store, again, gone, 10).unwrap();
    let Merged::Conflicts(conflicts) = taken_back else {
        panic!("{taken_back:?}");
    };
    assert!(conflicts.contains(&Conflict::Row(6)), "{conflicts:?}");
    assert!(matches!(revert(&store, tip, tip, 1), Ok(Merged::Clean(_))));
    assert!(matches!(revert(&store, tip, gone, 2), Err(Error::Limit)));
}
#[test]
fn a_repository_without_notes_can_still_be_read() {
    use std::{fs, os::unix::fs::PermissionsExt};
    // Reading it leaves files beside it that nobody may write. In a directory of its own they
    // go with it, and no later process with the same number finds them.
    let dir = std::env::temp_dir().join(format!("knotrail-without-notes-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir).unwrap();
    let file = dir.join("graph");
    let mut db = Repository::create(&file, Durability::Device).unwrap();
    let first = commit(&Store::new(), &[], &sheet()).unwrap();
    let root = db.publish(MAIN, &first, &[]).unwrap();
    drop(db);
    // As written before notes existed, by somebody else.
    fs::set_permissions(&file, fs::Permissions::from_mode(0o444)).unwrap();
    let db = Repository::open(&file, Durability::Device).unwrap();
    assert_eq!(db.head(MAIN).unwrap(), Some(root));
    assert!(receipts(&db, root).unwrap().is_empty());
    fs::remove_dir_all(&dir).unwrap();
}
