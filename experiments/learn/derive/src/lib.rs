//! Non-publishable in-process research index. Rebuild per candidate panel.
//! Only the next-probe decision is accelerated. Persisted evidence and
//! qualification receipts stay with the producer.
use std::collections::BTreeMap;

pub struct ProbeIndex {
    groups: Vec<BTreeMap<i64, Vec<u64>>>,
    costs: Vec<u32>,
    n: usize,
}
pub struct Live<'a> {
    index: &'a ProbeIndex,
    bits: Vec<u64>,
}
impl ProbeIndex {
    pub fn new(rows: &[Vec<i64>], costs: &[u32]) -> Result<Self, &'static str> {
        let n = rows.len();
        if !(1..=4096).contains(&n)
            || !(1..=2048).contains(&costs.len())
            || rows.iter().any(|r| r.len() != costs.len())
        {
            return Err("dimensions");
        }
        let mut groups = vec![BTreeMap::new(); costs.len()];
        let words = n.div_ceil(64);
        let mut allocated = 0;
        for (i, row) in rows.iter().enumerate() {
            for (col, &v) in groups.iter_mut().zip(row) {
                let mask = col.entry(v).or_insert_with(|| {
                    allocated += words;
                    vec![0u64; words]
                });
                if allocated > 8_388_608 {
                    return Err("index word budget");
                }
                mask[i / 64] |= 1 << (i % 64);
            }
        }
        Ok(Self {
            groups,
            costs: costs.to_vec(),
            n,
        })
    }
    pub fn start(&self) -> Live<'_> {
        let mut bits = vec![u64::MAX; self.n.div_ceil(64)];
        if !self.n.is_multiple_of(64) {
            *bits.last_mut().unwrap() = u64::MAX >> (64 - self.n % 64)
        }
        Live { index: self, bits }
    }
}
impl Live<'_> {
    /// Supply known evidence. Cost charging and the allowed scope belong to the caller.
    pub fn observe(&mut self, q: usize, y: i64) -> Result<(), &'static str> {
        match self.index.groups.get(q).ok_or("probe")?.get(&y) {
            Some(mask) => {
                for (b, keep) in self.bits.iter_mut().zip(mask) {
                    *b &= *keep
                }
            }
            None => self.bits.fill(0),
        }
        Ok(())
    }
    pub fn survivors(&self) -> usize {
        self.bits.iter().map(|b| b.count_ones() as usize).sum()
    }
    pub fn choose(&self, budget: u32) -> Option<usize> {
        let n = self.survivors() as u64;
        if n < 2 {
            return None;
        }
        let mut best = None;
        let (mut pairs, mut price) = (0u64, 1u64);
        for (q, (column, &cost)) in self.index.groups.iter().zip(&self.index.costs).enumerate() {
            if cost == 0 || cost > budget {
                continue;
            }
            let mut rest = n;
            let mut score = 0;
            for mask in column.values() {
                let count = mask
                    .iter()
                    .zip(&self.bits)
                    .map(|(a, b)| (a & b).count_ones() as u64)
                    .sum::<u64>();
                rest -= count;
                score += rest * count;
                if rest == 0 {
                    break;
                }
            }
            let c = cost as u64;
            if score > 0 && (score * price > pairs * c || (score * price == pairs * c && c < price))
            {
                pairs = score;
                price = c;
                best = Some(q)
            }
        }
        best
    }
}
