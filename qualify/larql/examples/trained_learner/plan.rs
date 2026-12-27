//! The model as a graph that reads one more token at each tick.
//!
//! Every operation is there once. Attention reads the keys and values of
//! earlier ticks, so nothing of an earlier position runs again.
use crate::model::Model;
use knotrail::{
    ordered2::{load, Body, Commit, Declared, EdgeDecl, Edit, Store, Value},
    pin, Error, Id,
};

pub mod kind {
    pub const TOKEN: &str = "Token";
    pub const EMBED: &str = "Embed";
    pub const CLOCK: &str = "Clock";
    pub const PLACE: &str = "Place";
    pub const ADD: &str = "Add";
    pub const NORM: &str = "Norm";
    pub const KEY: &str = "Key";
    pub const VALUE: &str = "Value";
    pub const ATTENTION: &str = "Attention";
    pub const FEED: &str = "Feed";
    /// Adds up what every layer gave, each times the weight of its use.
    pub const READOUT: &str = "Readout";
    pub const SCORES: &str = "Scores";
    /// What followed the last time this token came.
    pub const RECALL: &str = "Recall";
    /// How much that is worth.
    pub const BONUS: &str = "Bonus";
    pub const LEARNER: &str = "Learner";
}
pub mod role {
    pub const READS: &str = "READS";
    pub const POSITION: &str = "POSITION";
    pub const KEYS: &str = "KEYS";
    pub const VALUES: &str = "VALUES";
    /// Itself, one tick ago.
    pub const BEFORE: &str = "BEFORE";
    /// Whether there is something to recall decides on the use of the bonus.
    pub const RECALLS: &str = "RECALLS";
    pub const COULD_ADD: &str = "COULD_ADD";
    /// What the learner reads.
    pub const SCALES: &str = "SCALES";
    pub const LAST_ROW: &str = "LAST_ROW";
    pub const LAST_SCORES: &str = "LAST_SCORES";
    pub const LAST_PART: &str = "LAST_PART";
    pub const WORTH: &str = "WORTH";
    pub const LAST_WORTH: &str = "LAST_WORTH";
}
/// Which layer or norm an operation is about.
pub const AT: &str = "at";
/// How many ticks back a use reads.
pub const AGO: &str = "ago";
const FIRST_LAYER: Id = 6;
const PER_LAYER: Id = 8;
/// More than any operation has uses.
const ROW: Id = 1 << 16;

#[derive(Clone, Copy)]
pub enum Part {
    AttentionNorm,
    Key,
    Value,
    Attention,
    AttentionSum,
    FeedNorm,
    Feed,
    FeedSum,
}
/// What is learned. It is nowhere but on uses.
#[derive(Clone, Debug, PartialEq)]
pub struct Weights {
    /// Of the start and of what each attention and feed-forward part adds.
    pub scales: Vec<f32>,
    /// Of what is recalled, once that is used.
    pub bonus: Option<Vec<f32>>,
}
impl Weights {
    /// The model as it was trained.
    pub fn trained(plan: &Plan) -> Self {
        Self {
            scales: vec![1.0; plan.parts().len()],
            bonus: None,
        }
    }
}
/// Where everything is.
#[derive(Clone, Copy)]
pub struct Plan {
    pub layers: usize,
    /// Ticks that attention can look back.
    pub back: usize,
}
impl Plan {
    pub const TOKEN: Id = 1;
    pub const EMBED: Id = 2;
    pub const CLOCK: Id = 3;
    pub const PLACE: Id = 4;
    pub const START: Id = 5;

    pub fn part(&self, layer: usize, part: Part) -> Id {
        FIRST_LAYER + PER_LAYER * layer as Id + part as Id
    }
    fn after(&self, offset: Id) -> Id {
        FIRST_LAYER + PER_LAYER * self.layers as Id + offset
    }
    pub fn readout(&self) -> Id {
        self.after(0)
    }
    pub fn last_norm(&self) -> Id {
        self.after(1)
    }
    pub fn scores(&self) -> Id {
        self.after(2)
    }
    pub fn recall(&self) -> Id {
        self.after(3)
    }
    pub fn bonus(&self) -> Id {
        self.after(4)
    }
    pub fn learner(&self) -> Id {
        self.after(5)
    }
    /// What the readout adds up, in the order in which the model does.
    pub fn parts(&self) -> Vec<Id> {
        let layers = 0..self.layers;
        let added = layers.flat_map(|l| [Part::Attention, Part::Feed].map(|p| self.part(l, p)));
        [Self::START].into_iter().chain(added).collect()
    }
    fn input_of(&self, layer: usize) -> Id {
        match layer.checked_sub(1) {
            Some(before) => self.part(before, Part::FeedSum),
            None => Self::START,
        }
    }
    /// Every occurrence with its uses, for a model with these weights.
    pub fn declare(&self, model: &Model, weights: &Weights) -> Result<Vec<Declared>, Error> {
        use role::READS;
        let mut all = vec![
            node(Self::TOKEN, kind::TOKEN, 0, vec![])?,
            node(Self::EMBED, kind::EMBED, 0, vec![now(READS, Self::TOKEN)])?,
            node(
                Self::CLOCK,
                kind::CLOCK,
                0,
                vec![ago(role::BEFORE, Self::CLOCK, 1)],
            )?,
            node(Self::PLACE, kind::PLACE, 0, vec![now(READS, Self::CLOCK)])?,
            node(
                Self::START,
                kind::ADD,
                0,
                [Self::EMBED, Self::PLACE].map(|id| now(READS, id)).into(),
            )?,
        ];
        for layer in 0..self.layers {
            let of = |part| self.part(layer, part);
            let into = self.input_of(layer);
            let one = |id| vec![now(READS, id)];
            let two = |a, b| vec![now(READS, a), now(READS, b)];
            // How far this layer sees from the last position there can be.
            let back = (self.back - model.sees_from(layer, self.back)) as u64;
            let mut attention = vec![
                now(READS, of(Part::AttentionNorm)),
                now(role::POSITION, Self::CLOCK),
            ];
            for (role, part) in [(role::KEYS, Part::Key), (role::VALUES, Part::Value)] {
                attention.extend((1..=back).rev().map(|ticks| ago(role, of(part), ticks)));
            }
            all.extend([
                node(of(Part::AttentionNorm), kind::NORM, 2 * layer, one(into))?,
                node(
                    of(Part::Key),
                    kind::KEY,
                    layer,
                    one(of(Part::AttentionNorm)),
                )?,
                node(
                    of(Part::Value),
                    kind::VALUE,
                    layer,
                    one(of(Part::AttentionNorm)),
                )?,
                node(of(Part::Attention), kind::ATTENTION, layer, attention)?,
                node(
                    of(Part::AttentionSum),
                    kind::ADD,
                    0,
                    two(into, of(Part::Attention)),
                )?,
                node(
                    of(Part::FeedNorm),
                    kind::NORM,
                    2 * layer + 1,
                    one(of(Part::AttentionSum)),
                )?,
                node(of(Part::Feed), kind::FEED, layer, one(of(Part::FeedNorm)))?,
                node(
                    of(Part::FeedSum),
                    kind::ADD,
                    0,
                    two(of(Part::AttentionSum), of(Part::Feed)),
                )?,
            ]);
        }
        let is_recalled = weights.bonus.is_some();
        all.extend([
            (
                self.readout(),
                body(kind::READOUT, 0)?,
                self.scaled(&weights.scales)?,
            ),
            node(
                self.last_norm(),
                kind::NORM,
                2 * self.layers,
                vec![now(READS, self.readout())],
            )?,
            (
                self.scores(),
                body(kind::SCORES, 0)?,
                self.scored(is_recalled)?,
            ),
            node(
                self.recall(),
                kind::RECALL,
                0,
                vec![now(READS, Self::TOKEN), ago(role::BEFORE, self.recall(), 1)],
            )?,
            (
                self.learner(),
                body(kind::LEARNER, 0)?,
                self.learned(is_recalled)?,
            ),
        ]);
        if let Some(bonus) = &weights.bonus {
            all.push((self.bonus(), body(kind::BONUS, 0)?, self.worth(bonus)?));
        }
        all.sort_unstable_by_key(|(id, ..)| *id);
        Ok(all)
    }
    pub fn first(&self, model: &Model, weights: &Weights) -> Result<Commit, Error> {
        let rows = self.declare(model, weights)?;
        load(
            &Store::new(),
            pin(b"knotrail.qualify.trained_learner"),
            rows.into_iter().map(Ok),
        )
    }
    /// The row of the readout, with what was learned on its uses.
    pub fn scaled(&self, scales: &[f32]) -> Result<Vec<EdgeDecl>, Error> {
        let uses = self.parts().into_iter().zip(scales);
        row(
            self.readout(),
            uses.map(|(id, scale)| Use {
                weight: *scale,
                ..now(role::READS, id)
            }),
        )
    }
    /// The row of the bonus. Usually one use, but any number of equal ones will do.
    pub fn worth(&self, weights: &[f32]) -> Result<Vec<EdgeDecl>, Error> {
        let uses = weights.iter().map(|weight| Use {
            weight: *weight,
            ..now(role::READS, self.recall())
        });
        row(self.bonus(), uses)
    }
    fn scored(&self, is_recalled: bool) -> Result<Vec<EdgeDecl>, Error> {
        let mut uses = vec![now(role::READS, self.last_norm())];
        if is_recalled {
            uses.extend([
                now(role::RECALLS, self.recall()),
                now(role::COULD_ADD, self.bonus()),
            ]);
        }
        row(self.scores(), uses)
    }
    fn learned(&self, is_recalled: bool) -> Result<Vec<EdgeDecl>, Error> {
        let mut uses = vec![
            now(role::READS, Self::TOKEN),
            now(role::SCALES, self.readout()),
            ago(role::LAST_ROW, self.readout(), 1),
            ago(role::LAST_SCORES, self.scores(), 1),
            ago(role::BEFORE, self.learner(), 1),
        ];
        uses.extend(
            self.parts()
                .into_iter()
                .map(|id| ago(role::LAST_PART, id, 1)),
        );
        if is_recalled {
            uses.extend([
                now(role::WORTH, self.bonus()),
                ago(role::LAST_WORTH, self.bonus(), 1),
            ]);
        }
        row(self.learner(), uses)
    }
    /// Start to use what is recalled.
    pub fn start_recalling(&self, bonus: &[f32]) -> Result<Vec<Edit>, Error> {
        Ok(vec![
            Edit::PutNode(self.bonus(), body(kind::BONUS, 0)?),
            Edit::SetRow(self.bonus(), self.worth(bonus)?),
            Edit::SetRow(self.scores(), self.scored(true)?),
            Edit::SetRow(self.learner(), self.learned(true)?),
        ])
    }
}
#[derive(Clone, Copy)]
struct Use {
    role: &'static str,
    target: Id,
    ago: u64,
    weight: f32,
}
fn ago(role: &'static str, target: Id, ago: u64) -> Use {
    Use {
        role,
        target,
        ago,
        weight: 1.0,
    }
}
fn now(role: &'static str, target: Id) -> Use {
    ago(role, target, 0)
}
fn body(label: &str, at: usize) -> Result<Body, Error> {
    Body::new(label, 1, &[(AT, Value::Uint(at as u64))])
}
fn node(id: Id, label: &str, at: usize, uses: Vec<Use>) -> Result<Declared, Error> {
    Ok((id, body(label, at)?, row(id, uses)?))
}
fn row(owner: Id, uses: impl IntoIterator<Item = Use>) -> Result<Vec<EdgeDecl>, Error> {
    let uses = uses.into_iter().enumerate().map(|(slot, found)| {
        Ok(EdgeDecl {
            id: owner * ROW + slot as Id,
            target: found.target,
            port: 0,
            weight: f64::from(found.weight),
            body: Body::new(found.role, 1, &[(AGO, Value::Uint(found.ago))])?,
        })
    });
    uses.collect()
}
