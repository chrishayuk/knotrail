//! Purchasing state. No access to the world, scorer, future bills or panel labels.
use super::{Adapt, Cell, Policy};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Rule {
    Fixed(Policy),
    Suspended,
    Periodic8,
    Random8,
    Hand,
    LogOnly,
    Online,
    Explore,
    Cold,
    Inverted,
    Brake,
    Echo,
    EchoCheap,
    Recent,
    Margin,
    Flipped,
}
use Rule::*;
impl Rule {
    pub fn name(self) -> String {
        match self {
            Fixed(p) => format!("{p:?}"),
            _ => format!("{self:?}"),
        }
    }
}
#[derive(Clone, Copy)]
pub(super) struct Offer {
    pub key: usize,
    pub base: Option<bool>,
    pub fee: i64,
    pub coin: u64,
}
#[derive(Clone, Copy)]
pub(super) struct Income {
    pub key: usize,
    pub base: Option<bool>,
    pub tag: Option<usize>,
    pub won: bool,
}
#[derive(Debug, Clone, Copy)]
pub(super) struct Action {
    pub vote: Option<bool>,
    pub deploy: bool,
    pub monitor: bool,
    pub tag: Option<usize>,
    pub explore: bool,
    pub reference: bool,
    pub estimate: Option<bool>,
    pub read: bool,
}
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(super) struct Bin {
    pub n: i64,
    pub wins: i64,
}
impl Bin {
    fn buy(self, fee: i64) -> Option<bool> {
        (self.n >= 4).then(|| (2 * self.wins - self.n) * 10_000_000 > self.n * (fee + 28_099))
    }
}
#[derive(Clone)]
pub(super) struct Agent {
    rule: Rule,
    training: bool,
    pub table: [Bin; 24],
    recent: [(bool, usize); 4],
    cells: [Cell; 4],
    until: usize,
    bought: usize,
    eligible: usize,
}
impl Agent {
    pub fn new(rule: Rule, training: bool) -> Self {
        Self {
            rule,
            training,
            table: [Bin::default(); 24],
            recent: [(false, 0); 4],
            cells: [Cell::default(); 4],
            until: 0,
            bought: 0,
            eligible: 0,
        }
    }
    pub fn freeze(&self) -> Self {
        let mut fresh = Self::new(self.rule, false);
        fresh.table = self.table;
        fresh
    }
    pub fn reset(&mut self) {
        self.cells = [Cell::default(); 4];
        self.recent = [(false, 0); 4];
        self.until = 0;
        self.bought = 0;
        self.eligible = 0;
    }
    pub fn receive(&mut self, t: usize, r: Income) -> bool {
        self.cells[r.key].observe(r.won);
        if r.base.is_some_and(|b| b != r.won) {
            self.until = t + 12;
        }
        if r.tag.is_some() {
            self.recent[r.key] = (r.won, t + 12);
        }
        if let Some(i) = r.tag.filter(|i| {
            *i < 24 && {
                self.training
                    && matches!(
                        self.rule,
                        LogOnly | Online | Explore | Cold | Inverted | Recent | Margin | Flipped
                    )
            }
        }) {
            self.table[i].n += 1;
            self.table[i].wins += i64::from(r.won ^ (self.rule == Inverted));
            true
        } else {
            false
        }
    }
    pub fn choose(&mut self, t: usize, x: Offer) -> Action {
        let policy = match self.rule {
            Fixed(p) => p,
            _ => Adapt,
        };
        let vote = self.cells[x.key].predict(policy, x.base);
        let mut a = Action {
            vote,
            deploy: vote == Some(true),
            monitor: vote == Some(true) && policy == Adapt,
            tag: None,
            explore: false,
            reference: false,
            estimate: None,
            read: false,
        };
        if a.deploy || self.bought >= 12 || matches!(self.rule, Fixed(_)) {
            return a;
        }
        self.eligible += 1;
        let challenge = t < self.until;
        let suspended = vote.is_none();
        let cheap = x.fee <= 128 * 16990;
        a.reference = x.base.is_none()
            || (cheap
                && ((suspended && !challenge && x.base == Some(true))
                    || (challenge && x.base == Some(false))));
        let base = match x.base {
            Some(false) => 0,
            Some(true) => 1,
            None => 2,
        };
        let (won, expires) = self.recent[x.key];
        let supported = t < expires;
        let observed = won ^ (self.rule == Flipped && !self.training);
        let mut index = 4 * base + 2 * usize::from(suspended) + usize::from(challenge);
        if matches!(self.rule, Recent | Margin | Flipped) {
            index = if supported {
                index + 12 * usize::from(observed)
            } else {
                24
            };
        }
        let buy = match self.rule {
            Fixed(_) => unreachable!(),
            Suspended => suspended,
            Periodic8 => self.eligible.is_multiple_of(8),
            Random8 => x.coin.is_multiple_of(8),
            Hand => a.reference,
            Echo | EchoCheap if supported => won && (self.rule == Echo || cheap),
            Echo | EchoCheap => a.reference,
            Brake => a.reference && (!supported || won),
            LogOnly | Recent | Margin | Flipped if self.training => a.reference,
            Recent | Margin | Flipped if !supported => a.reference,
            _ => {
                a.read = true;
                let bin = self.table[index];
                a.estimate = bin.buy(x.fee);
                if self.rule == Margin
                    && ((2 * bin.wins - bin.n) * 10_000_000 - bin.n * (x.fee + 28099)).abs()
                        < 2_000_000 * bin.n
                {
                    a.estimate = None;
                }
                a.estimate.unwrap_or(self.rule != Cold && a.reference)
            }
        };
        a.explore =
            !buy && self.training && matches!(self.rule, Explore | Cold | Inverted) && x.coin == 0;
        if buy || a.explore {
            a.tag = Some(index);
            a.deploy = true;
            a.monitor = true;
            self.bought += 1;
        }
        a
    }
}
