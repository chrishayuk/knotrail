//! A receipt during abstention can arrive only from an explicitly charged audit.
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub earned: f64,
    pub useful: bool,
}
#[derive(Serialize, Default, Clone, Copy)]
pub struct Consequence {
    pub earned: f64,
    pub net: f64,
    pub audits: usize,
    pub uses: usize,
    pub useful: usize,
    pub first_return: Option<usize>,
    pub missed: usize,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Exact,
    Stop,
    Always,
    Inactive,
}
pub fn play(rows: &[Event], schedule: &[usize], fee: f64, mode: Mode) -> Consequence {
    let mut active = false;
    let mut done = false;
    let mut out = Consequence::default();
    for (t, e) in rows.iter().enumerate() {
        let audit = schedule.contains(&t)
            && match mode {
                Mode::Exact => true,
                Mode::Stop => !done,
                Mode::Always => false,
                Mode::Inactive => !active,
            };
        if audit {
            out.audits += 1;
            active = e.useful;
            done |= active;
        } else if active || mode == Mode::Always {
            out.uses += 1;
            out.earned += e.earned;
            active = e.useful;
            if active {
                out.useful += 1;
                out.first_return.get_or_insert(t);
            }
        } else {
            out.missed += 1;
        }
    }
    out.net = out.earned - fee * out.audits as f64;
    out
}
pub fn pairs(n: usize) -> impl Iterator<Item = [usize; 2]> {
    (0..n - 1).flat_map(move |a| (a + 1..n).map(move |b| [a, b]))
}
pub fn best(g: &[Vec<Event>]) -> ([usize; 2], Vec<([usize; 2], i64)>) {
    let mut scores = Vec::new();
    let mut win = [0, 1];
    let mut top = i64::MIN;
    for p in pairs(g[0].len()) {
        let v = g
            .iter()
            .map(|s| play(s, &p, 1., Mode::Exact).net as i64)
            .sum();
        scores.push((p, v));
        if v > top {
            top = v;
            win = p;
        }
    }
    (win, scores)
}
pub fn conditional(g: &[Event], p: [usize; 2], fee: f64, mask: u8) -> Consequence {
    // First audit is unconditional. Until then the computation is inactive.
    let first = g[p[0]].useful as u8;
    let len = 1 + ((mask >> first) & 1) as usize;
    play(g, &p[..len], fee, Mode::Exact)
}
pub fn evaluate(g: &[Event], p: [usize; 2], fee: f64, mask: u8) -> serde_json::Value {
    let n = g.len();
    let run = |s: &[usize], m| play(g, s, fee, m);
    let mut net = 0.;
    let mut uses = 0.;
    let mut recovered = 0.;
    let mut count = 0.;
    let mut ceiling = f64::NEG_INFINITY;
    for s in pairs(n) {
        let r = run(&s, Mode::Exact);
        net += r.net;
        uses += r.uses as f64;
        recovered += r.first_return.is_some() as i32 as f64;
        ceiling = ceiling.max(r.net);
        count += 1.;
    }
    serde_json::json!({"stop_rule":conditional(g,p,fee,mask),"first_only":run(&p[..1],Mode::Exact),"reserve":run(&[p[0],(7*n/8).max(p[0]+1)],Mode::Exact),"learn":run(&p,Mode::Exact),"halt":run(&p,Mode::Stop),"inactive":run(&p,Mode::Inactive),"early":run(&[0,1],Mode::Exact),"periodic":run(&[n/3,2*n/3],Mode::Exact),"never":run(&[],Mode::Exact),"historical":run(&[],Mode::Always),"uniform":{"net":net/count,"uses":uses/count,"audits":2,"recovered":recovered/count},"ceiling":ceiling})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dormant_prefix_cannot_affect_recovery() {
        let e = Event {
            useful: true,
            earned: 4.,
        };
        let mut g = [e; 11];
        let r = play(&g, &[1, 7], 1., Mode::Exact);
        assert_eq!(r.first_return, Some(2));
        assert_eq!(r.audits, 2);
        g[0] = Event {
            useful: false,
            earned: -8.,
        };
        assert_eq!(play(&g, &[1, 7], 1., Mode::Exact).net, r.net);
        assert_eq!(play(&g, &[], 1., Mode::Exact).net, 0.);
        assert_eq!(conditional(&g, [1, 7], 1., 1).audits, 1);
    }
    #[test]
    fn negative_observation_is_charged() {
        let g = [Event {
            useful: false,
            earned: -8.,
        }; 11];
        let r = play(&g, &[1, 7], 1., Mode::Exact);
        assert_eq!((r.uses, r.net), (0, -2.));
        assert_eq!(pairs(11).count(), 55);
    }
}
