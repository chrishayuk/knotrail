//! Conclusions about a graph whose edits are taken back and whose numbers are
//! given to other nodes. After every step, all that still holds is worked out
//! again from the whole graph.
use knotrail::{
    compact::keep,
    undo::{attempt, Edits, Full, Reversal, Work},
    watch::{Gone, Lost, Rule, Ruled, Watches},
};
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

type Node = usize;
type Kind = usize;
/// From one node to an older one.
type Use = (Node, Kind, Node);
const KINDS: Kind = 2;
const MOST_NODES: Node = 7;

#[derive(Clone, Debug, Default, PartialEq)]
struct Graph {
    /// What tells a node from every other one that has had its number.
    made: Vec<u64>,
    uses: BTreeSet<Use>,
}
impl Graph {
    fn first_user(&self, node: Node, kind: Kind) -> Option<Node> {
        let mut uses = self.uses.iter();
        uses.find(|u| (u.1, u.2) == (kind, node)).map(|u| u.0)
    }
    fn used_by(&self, node: Node) -> impl Iterator<Item = Node> + '_ {
        let uses = self.uses.iter().filter(move |u| u.0 == node);
        uses.map(|u| u.2)
    }
    /// Nothing of kind 0 uses it, and nothing it uses is free.
    fn is_free(&self, node: Node) -> bool {
        self.first_user(node, 0).is_none() && self.used_by(node).all(|n| !self.is_free(n))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Claim {
    /// The first user of this kind, or that there is none.
    User(Node, Kind, Option<Node>),
    Free(Node, bool),
}
impl Claim {
    fn is_true(self, graph: &Graph) -> bool {
        match self {
            Self::User(node, kind, user) => graph.first_user(node, kind) == user,
            Self::Free(node, free) => graph.is_free(node) == free,
        }
    }
    /// The nodes that it names, or None if one does not exist.
    fn named(self, graph: &Graph) -> Option<Vec<u64>> {
        let (node, other) = match self {
            Self::User(node, _, user) => (node, user),
            Self::Free(node, _) => (node, None),
        };
        let nodes = [node].into_iter().chain(other);
        nodes.map(|n| graph.made.get(n).copied()).collect()
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Topic {
    /// Which node has this number.
    Number(Node),
    /// Uses of one kind that lead to a node, present or not.
    Into(Node, Kind),
    OutOf(Node),
    /// What was concluded about whether a node is free.
    Free(Node),
}
/// What changes when a conclusion ends.
fn causes(claim: &Claim) -> Option<Topic> {
    match claim {
        Claim::Free(node, _) => Some(Topic::Free(*node)),
        Claim::User(..) => None,
    }
}
/// The first user of a node by kind, with its topics given by a rule.
#[derive(Clone, Debug)]
struct Users;
impl Rule for Users {
    type Conclusion = (Node, Kind);
    type Value = Option<Node>;
    type Topic = Topic;
    fn candidates(&self, topic: &Topic) -> impl IntoIterator<Item = (Node, Kind)> {
        let (node, kinds) = match *topic {
            Topic::Number(node) => (node, 0..KINDS),
            Topic::Into(node, kind) => (node, kind..kind + 1),
            Topic::OutOf(node) | Topic::Free(node) => (node, 0..0),
        };
        kinds.map(move |kind| (node, kind))
    }
}
#[derive(Clone, Debug)]
struct Network {
    graph: Graph,
    watches: Watches<Claim, Topic>,
    /// Every `Claim::User` once more.
    users: Ruled<Users>,
}
/// What one edit ended or replaced, in order.
#[derive(Default)]
struct Ended(
    Vec<Gone<Claim, Topic>>,
    Vec<Lost<(Node, Kind), Option<Node>>>,
);
impl Ended {
    fn count(&self) -> usize {
        let watched = self.0.iter().map(|gone| gone.conclusions().count());
        let ruled = self.1.iter().map(|lost| lost.conclusions().count());
        watched.chain(ruled).sum()
    }
}
impl Network {
    fn new() -> Self {
        Self {
            graph: Graph::default(),
            watches: Watches::new(),
            users: Ruled::new(Users),
        }
    }
    fn report(&mut self, topics: &[Topic]) -> Ended {
        let mut ended = Ended::default();
        for topic in topics {
            ended.0.push(self.watches.changed_through(*topic, causes));
            ended.1.push(self.users.changed(topic));
        }
        ended
    }
    #[track_caller]
    fn assert_same(&self, other: &Self) {
        assert_eq!(self.graph, other.graph);
        assert_eq!(self.watches, other.watches);
        assert!(self.users.iter().eq(other.users.iter()));
    }
}
struct Undo {
    /// The whole graph, if the edit changed it.
    graph: Option<Graph>,
    ended: Ended,
}
struct Restoring;
impl Reversal for Restoring {
    type Target = Network;
    type Undo = Undo;
    type Mark = ();
    fn mark(_: &Network) {}
    fn undo(network: &mut Network, undo: Undo) -> u64 {
        if let Some(graph) = undo.graph {
            network.graph = graph;
        }
        let Ended(gone, lost) = undo.ended;
        gone.into_iter()
            .rev()
            .for_each(|gone| network.watches.restore(gone));
        lost.into_iter()
            .rev()
            .for_each(|lost| network.users.restore(lost));
        1
    }
    fn reset(_: &mut Network, _: ()) -> u64 {
        0
    }
}
type Editing<'a> = Edits<'a, Restoring>;

/// Change the graph and report it, as one edit.
fn change(
    edits: &mut Editing<'_>,
    topics: &[Topic],
    edit: impl FnOnce(&mut Graph),
) -> Result<(), Full> {
    // Counted on a copy, since room is asked for before anything changes.
    let held = 1 + Network::clone(edits).report(topics).count() as u64;
    edits.apply(held, 1, |network| {
        let graph = Some(network.graph.clone());
        edit(&mut network.graph);
        let ended = network.report(topics);
        Ok(((), Some(Undo { graph, ended })))
    })
}
fn add(edits: &mut Editing<'_>, made: u64) -> Result<(), Full> {
    change(edits, &[], |graph| graph.made.push(made))
}
fn connect(edits: &mut Editing<'_>, new: Use) -> Result<(), Full> {
    change(edits, &about(new), |graph| _ = graph.uses.insert(new))
}
fn disconnect(edits: &mut Editing<'_>, old: Use) -> Result<(), Full> {
    change(edits, &about(old), |graph| _ = graph.uses.remove(&old))
}
fn retype(edits: &mut Editing<'_>, old: Use, kind: Kind) -> Result<(), Full> {
    let new = (old.0, kind, old.2);
    let topics = [about(old), about(new)].concat();
    change(edits, &topics, |graph| {
        graph.uses.remove(&old);
        graph.uses.insert(new);
    })
}
/// What a use changes by arriving or leaving.
fn about((from, kind, to): Use) -> [Topic; 2] {
    [Topic::Into(to, kind), Topic::OutOf(from)]
}
/// Keep some of the newest nodes, with what they reach, and renumber them.
fn close(edits: &mut Editing<'_>, start: Node, kept: &[Node]) -> Result<(), Full> {
    let graph = &edits.graph;
    let region = start..graph.made.len();
    let new = keep(region.clone(), kept, |node, reach| {
        graph.used_by(node).for_each(reach);
    });
    let new = new.unwrap();
    // Every number of the region, and every use that starts in it.
    let mut topics: Vec<_> = region.map(Topic::Number).collect();
    let moved = graph.uses.iter().filter(|u| u.0 >= start);
    topics.extend(moved.flat_map(|u| about(*u)));
    change(edits, &topics, |graph| {
        let made = std::mem::take(&mut graph.made).into_iter().enumerate();
        let kept = made.filter(|(node, _)| new.get(*node).is_some());
        graph.made = kept.map(|(_, made)| made).collect();
        let uses = std::mem::take(&mut graph.uses).into_iter();
        let uses = uses.filter_map(|(a, kind, b)| Some((new.get(a)?, kind, new.get(b)?)));
        graph.uses = uses.collect();
    })
}

/// What was concluded, kept apart from the code under test.
#[derive(Clone, Default)]
struct Plain {
    /// Which nodes each conclusion was about.
    named: BTreeMap<Claim, Vec<u64>>,
    /// The latest node with each number that anything was concluded about.
    latest: BTreeMap<Node, u64>,
    kept: usize,
    ended: usize,
    reused: usize,
}
impl Plain {
    #[track_caller]
    fn check(&mut self, network: &Network) {
        let (graph, mut users) = (&network.graph, 0);
        self.named.retain(|claim, named| {
            let holds = network.watches.holds(claim);
            if let Claim::User(node, kind, user) = claim {
                let ruled = network.users.get(&(*node, *kind)) == Some(user);
                assert_eq!(ruled, holds, "{claim:?}");
                users += usize::from(holds);
            }
            if holds {
                assert_eq!(claim.named(graph).as_ref(), Some(&*named), "{claim:?}");
                assert!(claim.is_true(graph), "{claim:?} {graph:?}");
            }
            self.kept += usize::from(holds);
            self.ended += usize::from(!holds);
            holds
        });
        assert_eq!(network.users.len(), users);
    }
}
fn conclude(
    edits: &mut Editing<'_>,
    plain: &mut Plain,
    claim: Claim,
    topics: Vec<Topic>,
) -> Result<(), Full> {
    edits.apply(1, 1, |network| {
        let mut ended = Ended::default();
        ended.0.push(network.watches.set(claim, topics));
        if let Claim::User(node, kind, user) = claim {
            ended.1.push(network.users.set((node, kind), user));
        }
        Ok(((), Some(Undo { graph: None, ended })))
    })?;
    let named = claim.named(&edits.graph).unwrap();
    let (Claim::User(node, ..) | Claim::Free(node, _)) = claim;
    plain.latest.insert(node, named[0]);
    plain.named.insert(claim, named);
    Ok(())
}
fn conclude_user(
    edits: &mut Editing<'_>,
    plain: &mut Plain,
    node: Node,
    kind: Kind,
) -> Result<(), Full> {
    let claim = Claim::User(node, kind, edits.graph.first_user(node, kind));
    let topics = vec![Topic::Number(node), Topic::Into(node, kind)];
    conclude(edits, plain, claim, topics)
}
fn conclude_free(edits: &mut Editing<'_>, plain: &mut Plain, node: Node) -> Result<(), Full> {
    let mut topics = vec![
        Topic::Number(node),
        Topic::Into(node, 0),
        Topic::OutOf(node),
    ];
    let others: Vec<_> = edits.graph.used_by(node).collect();
    for other in others {
        // What it rests on has to hold, or nobody would hear of its end.
        let claim = Claim::Free(other, edits.graph.is_free(other));
        if !edits.watches.holds(&claim) {
            conclude_free(edits, plain, other)?;
        }
        topics.push(Topic::Free(other));
    }
    let claim = Claim::Free(node, edits.graph.is_free(node));
    conclude(edits, plain, claim, topics)
}

struct Random(u64);
impl Random {
    fn next(&mut self, below: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.0 >> 33) as usize % below
    }
}
/// One random edit or conclusion.
fn step(edits: &mut Editing<'_>, plain: &mut Plain, r: &mut Random) -> Result<(), Full> {
    let nodes = edits.graph.made.len();
    let (choice, node, kind) = (r.next(12), r.next(nodes.max(1)), r.next(KINDS));
    match choice {
        _ if nodes < 2 => add(edits, r.0)?,
        0 | 1 if nodes < MOST_NODES => add(edits, r.0)?,
        0 => {
            let kept: Vec<_> = (node..nodes).filter(|_| r.next(3) == 0).collect();
            close(edits, node, &kept)?;
        }
        1 | 2 if !edits.graph.uses.is_empty() => {
            let place = r.next(edits.graph.uses.len());
            let old = *edits.graph.uses.iter().nth(place).unwrap();
            retype(edits, old, kind)?;
        }
        1..=5 => {
            let from = 1 + r.next(nodes - 1);
            let link = (from, kind, r.next(from));
            match edits.graph.uses.contains(&link) {
                true => disconnect(edits, link)?,
                false => connect(edits, link)?,
            }
        }
        6..=8 => conclude_free(edits, plain, node)?,
        _ => conclude_user(edits, plain, node, kind)?,
    }
    if edits.graph.made.len() > nodes {
        let before = plain.latest.get(&nodes);
        plain.reused += usize::from(before.is_some_and(|made| *made != edits.graph.made[nodes]));
    }
    plain.check(edits);
    Ok(())
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    Keep,
    Fail,
    Panic,
}
#[derive(Debug, PartialEq)]
enum Refused {
    Full,
    Asked,
}
impl From<Full> for Refused {
    fn from(_: Full) -> Self {
        Self::Full
    }
}
/// Some random steps in one attempt. None stands for a panic. Unless they are
/// kept, everything has to be as before.
fn run(
    network: &mut Network,
    plain: &mut Plain,
    (seed, steps): (u64, usize),
    limit: u64,
    end: End,
) -> (Option<Result<(), Refused>>, Work) {
    let (before, mut now, mut work) = (network.clone(), plain.clone(), Work::default());
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        attempt(network, limit, &mut work, |mut edits: Editing<'_>| {
            let mut r = Random(seed);
            (0..steps).try_for_each(|_| step(&mut edits, &mut now, &mut r))?;
            match end {
                End::Keep => Ok(()),
                End::Fail => Err(Refused::Asked),
                // Like a panic, without a message for each.
                End::Panic => resume_unwind(Box::new(())),
            }
        })
    }));
    let outcome = outcome.ok();
    if outcome == Some(Ok(())) {
        *plain = now;
    } else {
        network.assert_same(&before);
        assert_eq!(work.restored, work.changes);
    }
    plain.check(network);
    (outcome, work)
}
const UNLIMITED: u64 = u64::MAX;
const STEPS: usize = 40;
/// A network with some history and conclusions.
fn network(seed: u64) -> (Network, Plain) {
    let (mut network, mut plain) = (Network::new(), Plain::default());
    let steps = (seed, STEPS);
    let (outcome, _) = run(&mut network, &mut plain, steps, UNLIMITED, End::Keep);
    assert_eq!(outcome, Some(Ok(())));
    (network, plain)
}

#[test]
fn an_error_or_a_panic_after_any_step_brings_back_exactly_what_held() {
    for seed in 0..30 {
        let (mut network, mut plain) = network(seed);
        for steps in 0..=STEPS {
            for (end, expected) in [(End::Fail, Some(Err(Refused::Asked))), (End::Panic, None)] {
                let steps = (seed + 1000, steps);
                let (outcome, _) = run(&mut network, &mut plain, steps, UNLIMITED, end);
                assert_eq!(outcome, expected);
            }
        }
    }
}

#[test]
fn every_limit_either_suffices_or_brings_back_exactly_what_held() {
    for seed in 0..10 {
        let before = network(seed);
        let run = |limit| {
            let (mut network, mut plain) = before.clone();
            let steps = (seed + 1000, STEPS);
            let (outcome, work) = run(&mut network, &mut plain, steps, limit, End::Keep);
            (outcome, work, network)
        };
        let (outcome, full, after) = run(UNLIMITED);
        assert_eq!(outcome, Some(Ok(())));
        for limit in 0..full.held {
            assert_eq!(run(limit).0, Some(Err(Refused::Full)));
        }
        let (outcome, work, exact) = run(full.held);
        assert_eq!((outcome, work), (Some(Ok(())), full));
        exact.assert_same(&after);
    }
}

#[test]
fn histories_with_changes_taken_back_leave_no_wrong_conclusion() {
    let (mut kept, mut ended, mut reused, mut outcomes) = (0, 0, 0, [0; 4]);
    for seed in 0..200 {
        let (mut network, mut plain) = network(seed);
        let mut r = Random(seed + 5000);
        for _ in 0..30 {
            let end = [End::Keep, End::Keep, End::Fail, End::Panic][r.next(4)];
            let limit = [UNLIMITED, r.next(30) as u64][r.next(2)];
            let steps = (r.0, 1 + r.next(10));
            let (outcome, _) = run(&mut network, &mut plain, steps, limit, end);
            outcomes[match outcome {
                Some(Ok(())) => 0,
                Some(Err(Refused::Asked)) => 1,
                Some(Err(Refused::Full)) => 2,
                None => 3,
            }] += 1;
        }
        kept += plain.kept;
        ended += plain.ended;
        reused += plain.reused;
    }
    // All of this must be common, or it says little.
    let counts = (kept, ended, reused, outcomes);
    assert!(kept > 50_000 && ended > 5_000 && reused > 500, "{counts:?}");
    assert!(outcomes.iter().all(|count| *count > 500), "{counts:?}");
}

#[test]
fn an_attempt_that_goes_on_after_a_refusal_keeps_no_wrong_conclusion() {
    let mut refused = 0;
    for seed in 0..200 {
        let (mut network, mut plain) = network(seed);
        let done = attempt(&mut network, 20, &mut Work::default(), |mut edits| {
            let mut r = Random(seed + 1000);
            for _ in 0..STEPS {
                refused += usize::from(step(&mut edits, &mut plain, &mut r).is_err());
                plain.check(&edits);
            }
            Ok::<_, Full>(())
        });
        assert_eq!(done, Ok(()));
        plain.check(&network);
    }
    assert!(refused > 1000, "{refused}");
}

/// Three nodes without uses.
fn three() -> (Network, Plain) {
    let mut network = Network::new();
    network.graph.made = vec![10, 11, 12];
    (network, Plain::default())
}
fn edit<T>(network: &mut Network, body: impl FnOnce(&mut Editing<'_>) -> Result<T, Full>) -> T {
    let work = &mut Work::default();
    attempt(network, UNLIMITED, work, |mut edits| body(&mut edits)).unwrap()
}

#[test]
fn what_was_absent_ends_every_conclusion_on_it_and_no_other() {
    let (mut network, mut plain) = three();
    edit(&mut network, |e| {
        (0..3).try_for_each(|node| conclude_free(e, &mut plain, node))?;
        (0..3).try_for_each(|node| conclude_user(e, &mut plain, node, 0))?;
        conclude_user(e, &mut plain, 0, 1)
    });
    let held = |network: &Network| -> Vec<Claim> {
        let claims = plain.named.keys().copied();
        claims.filter(|c| network.watches.holds(c)).collect()
    };
    let all = held(&network);
    assert_eq!(all.len(), 7);
    let without = |gone: &[Claim]| -> Vec<Claim> {
        let left = all.iter().filter(|claim| !gone.contains(claim));
        left.copied().collect()
    };
    let (none, free) = (
        |node, kind| Claim::User(node, kind, None),
        |n| Claim::Free(n, true),
    );
    let before = network.clone();
    // Two conclusions rest on the topic itself, and one on where it starts.
    edit(&mut network, |e| connect(e, (2, 0, 0)));
    assert_eq!(held(&network), without(&[none(0, 0), free(0), free(2)]));
    // Taking the use away does not make them hold. They have to be reached again.
    edit(&mut network, |e| disconnect(e, (2, 0, 0)));
    assert_eq!(held(&network), without(&[none(0, 0), free(0), free(2)]));

    // A use that gets another kind leaves one and arrives at the other.
    let mut network = before;
    edit(&mut network, |e| connect(e, (2, 0, 1)));
    edit(&mut network, |e| {
        conclude_user(e, &mut Plain::default(), 1, 0)
    });
    edit(&mut network, |e| {
        conclude_user(e, &mut Plain::default(), 1, 1)
    });
    edit(&mut network, |e| retype(e, (2, 0, 1), 1));
    let holds = |claim| network.watches.holds(&claim);
    assert!(!holds(Claim::User(1, 0, Some(2))) && !holds(none(1, 1)));
    assert!(holds(none(0, 0)) && holds(none(0, 1)));
}

#[test]
fn a_number_given_again_starts_without_conclusions() {
    let (mut network, mut plain) = three();
    let before = network.clone();
    let mut work = Work::default();
    let outcome = attempt(&mut network, UNLIMITED, &mut work, |mut e: Editing<'_>| {
        add(&mut e, 13)?;
        conclude_user(&mut e, &mut plain, 3, 0)?;
        conclude_free(&mut e, &mut plain, 3)?;
        assert!(e.watches.holds(&Claim::Free(3, true)) && e.users.holds(&(3, 0)));
        Err::<(), _>(Full)
    });
    assert_eq!(outcome, Err(Full));
    network.assert_same(&before);
    // Both would be true of the new node as well, but nobody concluded it.
    edit(&mut network, |e| add(e, 14));
    assert!(network.watches.is_empty() && network.users.is_empty());
}

#[test]
fn closing_a_region_ends_what_was_concluded_about_its_numbers() {
    let (mut network, mut plain) = three();
    edit(&mut network, |e| {
        (13..16).try_for_each(|made| add(e, made))?;
        connect(e, (3, 0, 0))?;
        connect(e, (5, 0, 1))?;
        (0..6).try_for_each(|node| conclude_user(e, &mut plain, node, 0))
    });
    let before = network.clone();
    let closed = |network: &mut Network| {
        // Node 5 becomes node 3, and nodes 3 and 4 are released.
        edit(network, |e| close(e, 3, &[5]));
        assert_eq!(network.graph.made, [10, 11, 12, 15]);
        assert_eq!(network.graph.uses, [(3, 0, 1)].into());
        // Only node 2 has nothing to do with the region.
        assert!(network.users.iter().eq([(&(2, 0), &None)]));
    };
    closed(&mut network);
    plain.check(&network);
    edit(&mut network, |e| add(e, 16));
    plain.check(&network);

    // Closing can be taken back like any other edit.
    let mut network = before.clone();
    let outcome = attempt(&mut network, UNLIMITED, &mut Work::default(), |mut e| {
        close(&mut e, 3, &[5])?;
        add(&mut e, 16)?;
        Err::<(), _>(Full)
    });
    assert_eq!(outcome, Err(Full));
    network.assert_same(&before);
    closed(&mut network);
}

#[test]
fn whoever_forgets_a_conclusion_has_to_end_those_that_rest_on_it() {
    // Node 1 uses node 0, so what is known about 1 rests on what is known
    // about 0.
    let known = |forget: fn(&mut Network)| {
        let (mut network, mut plain) = three();
        edit(&mut network, |e| connect(e, (1, 1, 0)));
        edit(&mut network, |e| conclude_free(e, &mut plain, 1));
        assert!(network.watches.holds(&Claim::Free(1, false)));
        forget(&mut network);
        edit(&mut network, |e| connect(e, (2, 0, 0)));
        assert!(network.graph.is_free(1));
        network.watches.holds(&Claim::Free(1, false))
    };
    // Nothing leads from the change to node 1 once node 0 is forgotten.
    assert!(known(|n| _ = n.watches.forget(&Claim::Free(0, true))));
    assert!(!known(|n| {
        _ = n.watches.changed_through(Topic::Free(0), causes);
        _ = n.watches.forget(&Claim::Free(0, true));
    }));
    assert!(!known(|_| ()));
}
