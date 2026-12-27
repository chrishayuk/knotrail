//! The same learner as plain arithmetic in one loop. It uses no graph, no
//! operation of the pupil and nothing of the engine.
use std::collections::BTreeMap;

/// What has been learned: the numbers that the pupil keeps on its uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Learned {
    pub scale: u64,
    pub gains: [u64; 2],
    pub back: u64,
    pub raised: bool,
    /// Whether the occurrence that nobody reads is there, and reads the token.
    pub note: Option<bool>,
}
impl Learned {
    pub const NOTHING: Self = Self {
        scale: 1,
        gains: [1, 1],
        back: 1,
        raised: false,
        note: None,
    };
    fn after(self, lesson: u64) -> Self {
        match lesson {
            2 => Self { scale: 2, ..self },
            3 => Self { scale: 1, ..self },
            4 => Self {
                gains: [2, 1],
                back: 2,
                ..self
            },
            5 => Self {
                gains: [1, 1],
                back: 1,
                ..self
            },
            6 | 7 => Self {
                raised: lesson == 6,
                note: Some(lesson == 6),
                ..self
            },
            _ => self,
        }
    }
}
/// The results of one tick, by the number of the pupil's occurrence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tick {
    /// What the tick ran on.
    pub learned: Learned,
    pub values: BTreeMap<u64, u64>,
}
impl Tick {
    pub fn lesson(&self) -> u64 {
        self.values[&9]
    }
}
/// Every tick of a text, and what is learned after the last.
pub fn run(tokens: &[u64]) -> (Vec<Tick>, Learned) {
    let mut learned = Learned::NOTHING;
    let (mut ticks, mut mixes, mut scores): (Vec<Tick>, Vec<u64>, Vec<u64>) = Default::default();
    for (at, token) in tokens.iter().copied().enumerate() {
        let scaled = learned.scale * 7;
        let mixed = token + scaled;
        mixes.push(mixed);
        let earlier = at
            .checked_sub(learned.back as usize)
            .map_or(0, |at| mixes[at]);
        let before = earlier + token;
        let score = learned.gains[0] * mixed + learned.gains[1] * before;
        let last = at.checked_sub(1).map_or(0, |at| scores[at]);
        scores.push(score);
        let lesson = (token + last) % 8;
        let mut values = BTreeMap::from([
            (1, token),
            (2, 7),
            (3, scaled),
            (4, mixed),
            (5, before),
            (6, score),
            (7, if learned.raised { token } else { 0 }),
            (8, learned.raised.into()),
            (9, lesson),
        ]);
        values.insert(11, last);
        if let Some(reads) = learned.note {
            values.insert(10, if reads { token } else { 0 });
        }
        ticks.push(Tick { learned, values });
        learned = learned.after(lesson);
    }
    (ticks, learned)
}
