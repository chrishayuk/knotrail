#![cfg(feature = "compute")]
//! Whoever asks for results at a tick that has no room can read all of them, or is refused.
//! An operation that chooses what it reads can make the call begin again after it had some.
use knotrail::{compute::*, ordered2::*, pin, Id, Pin};

const SEEDS: u64 = 15_000;

struct Chooses;
fn sum(c: &Call<'_, u64>) -> u64 {
    let start = c.observed.copied().unwrap_or(c.node.id);
    let values = c.inputs.iter().filter_map(|i| i.value());
    values.fold(start, |s, x| s.wrapping_mul(31).wrapping_add(*x))
}
impl Operations for Chooses {
    type Value = u64;
    type Error = ();
    fn version(&self) -> Pin {
        [1; 32]
    }
    fn delay(&self, e: &Outgoing<'_>) -> u64 {
        e.port.into()
    }
    fn is_candidate(&self, e: &Outgoing<'_>) -> bool {
        e.id % 2 == 1
    }
    fn select(&self, c: &Call<'_, u64>) -> Result<Vec<Id>, ()> {
        let s = sum(c);
        let ids = c.inputs.iter().map(|i| i.edge.id);
        Ok(ids
            .filter(|id| id % 2 == 1 && (s >> (id % 13)) & 1 == 1)
            .collect())
    }
    fn identity(&self, v: &u64) -> Pin {
        pin(&v.to_le_bytes())
    }
    fn run(&self, c: Call<'_, u64>) -> Result<u64, ()> {
        Ok(sum(&c) % 3)
    }
}
struct Random(u64);
impl Random {
    fn draw(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) % n
    }
}
fn body() -> Body {
    Body::new("Sum", 1, &[]).unwrap()
}
/// Rows of up to two uses, of this tick or up to two ticks back.
fn edits(random: &mut Random, nodes: u64) -> Vec<Edit> {
    let mut edits: Vec<Edit> = (1..=nodes).map(|id| Edit::PutNode(id, body())).collect();
    for id in 1..=nodes {
        let mut row = vec![];
        for slot in 0..random.draw(3) {
            let back = random.draw(3);
            let most = if back == 0 { id - 1 } else { nodes };
            if most > 0 {
                row.push(EdgeDecl {
                    id: 10 * id + slot,
                    target: 1 + random.draw(most),
                    port: back as _,
                    weight: 1.0,
                    body: body(),
                });
            }
        }
        edits.push(Edit::SetRow(id, row));
    }
    edits
}
fn values(s: &Session<Chooses>, tick: u64, nodes: u64) -> Vec<Option<u64>> {
    (1..=nodes).map(|id| s.value(tick, id).copied()).collect()
}
#[test]
fn all_that_was_asked_for_can_be_read() {
    let mut old = 0;
    for seed in 1..SEEDS {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let (nodes, ticks) = (2 + random.draw(3), 3 + random.draw(6));
        let mut store = Store::new();
        let edits = edits(&mut random, nodes);
        let first = commit(&store, &[], &edits).unwrap();
        let first = first.admit(&mut store).unwrap();
        let graph = Graph::open(&store, first).unwrap();
        let evaluation = match seed % 2 {
            0 => Evaluation::OnDemand,
            _ => Evaluation::Eager,
        };
        let [mut s, mut twin] = [1, u64::MAX].map(|held_ticks| {
            let options = Options {
                held_ticks,
                evaluation,
                ..Options::DEFAULT
            };
            Session::new(Chooses, &graph, options).unwrap()
        });
        let seen: Vec<_> = (0..ticks).map(|_| random.draw(9)).collect();
        let (how, at, value) = (random.draw(3), random.draw(ticks), random.draw(9));
        for s in [&mut s, &mut twin] {
            for (tick, seen) in seen.iter().enumerate() {
                let seen = (tick % 3 == 0).then_some((1, *seen));
                s.observe(&graph, seen).unwrap();
            }
            s.change_options(|o| o.evaluation = Evaluation::OnDemand);
            if how > 0 {
                s.demand(&graph, ticks - 1, 1..=nodes).unwrap();
            }
            if how == 2 {
                s.intervene(&graph, at, 1, Some(value)).unwrap();
            }
        }
        for tick in (0..ticks).rev() {
            for s in [&mut s, &mut twin] {
                s.demand(&graph, tick, 1..=nodes).unwrap();
            }
            let case = format!("seed {seed}, tick {tick}");
            assert_eq!(
                values(&s, tick, nodes),
                values(&twin, tick, nodes),
                "{case}"
            );
            assert_eq!(s.spent().logical, twin.spent().logical, "{case}");
            old += u64::from(tick < s.held_from());
        }
    }
    assert!(old > SEEDS, "{old}");
}
