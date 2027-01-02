//! Read a pinned Core judgement, replay alternatives in research only.
//! The chooser never gets the unchosen outcomes, regime or validation labels.
use super::*;
use knotrail::{ordered2::*, Id};
use std::path::Path;
const PIN: &str = "320732ad465a40ad6773ac7b4f31a15adba84e7c7758fbce73b9e16a5339d5fc";
const N: usize = 4;
const ARMS: [Id; N] = [100, 102, 111, 112];
const NAME: &str = "experiment/preservation";
fn rule(g: &Graph, id: Id) -> R<Rule> {
    let field = |r, k| int(g.get(link(g, id, r)?)?.record, k);
    Ok(Rule {
        band: field("Screen", "band")?,
        width: field("Retain", "width")? as usize,
        buy: field("Purchase", "mode")?,
    })
}
#[derive(Default)]
struct Choices {
    values: [i64; N],
    last: [usize; N],
    seen: [bool; N],
}
impl Choices {
    fn next(&self, t: usize) -> usize {
        if let Some(i) = self.seen.iter().position(|&x| !x) {
            return i;
        }
        let oldest = (0..N).min_by_key(|&i| self.last[i]).unwrap();
        if t - self.last[oldest] >= 12 {
            return oldest;
        }
        (0..N).min_by_key(|&i| (-self.values[i], i)).unwrap()
    }
    fn update(&mut self, t: usize, i: usize, pay: i64) {
        self.values[i] = if self.seen[i] {
            (self.values[i] + pay) / 2
        } else {
            pay
        };
        self.seen[i] = true;
        self.last[i] = t;
    }
}
fn reward(d: &Decision, observed: Option<Pair>) -> i64 {
    observed.map_or(0, |y| {
        if gate(y, d.bill) {
            y.forecast()
        } else {
            -y.forecast().abs()
        }
    }) - d.bill.milli()
}
pub fn run(a: &[String], lines: impl Iterator<Item = io::Result<String>>) -> R<()> {
    let mut repo = Repository::open(Path::new(&a[2]), Durability::Device)?;
    let pin = repo.head("judgement")?.ok_or("missing")?;
    assert_eq!(hex(pin), PIN);
    let s = repo.load(Verify::Now)?;
    let g = Graph::open(&s, pin)?;
    for (role, i) in [("Active", 0), ("Proposed", 1)] {
        assert_eq!(link(&g, link(&g, 30, role)?, "Chosen")?, ARMS[i]);
    }
    let rules = ARMS.map(|id| rule(&g, id).unwrap());
    let p = origin();
    let (ps, bad) = search::candidates(p);
    let mut events = vec![];
    let mut records = vec![];
    let mut chooser = Choices::default();
    let mut greedy = Choices::default();
    for (t, line) in lines.enumerate() {
        let step = t % 48;
        if step == 0 {
            chooser = Choices::default();
            greedy = Choices::default();
        }
        let chosen = chooser.next(step);
        let passive = (0..N).min_by_key(|&i| (-greedy.values[i], i)).unwrap();
        let blocks: Vec<[Vec<u64>; 3]> = serde_json::from_str(&line?)?;
        let [train, review, more, check, outcome]: [Banks; 5] = blocks
            .into_iter()
            .map(decode)
            .collect::<Vec<_>>()
            .try_into()
            .map_err(|_| "blocks")?;
        let mut start = Bill {
            edits: (ps.len() + bad) as i64,
            ..Default::default()
        };
        let fit = survey(p, &ps, &train, &mut start);
        let session = Session {
            base: p,
            choices: &ps,
            fit: &fit,
            start,
            review: &review,
            more: &more,
        };
        let mut rows = vec![];
        for (i, &r) in rules.iter().enumerate() {
            let d = session.decide(r, &check);
            let mut cost = Bill::default();
            let evidence = d
                .choice
                .filter(|_| d.granted)
                .map(|id| compare(p, ps[id], &outcome, &mut cost));
            let pay = reward(&d, evidence) - cost.milli();
            if i == chosen {
                chooser.update(step, i, pay);
                let id = 10000 + t as Id;
                records.push(attrs(
                    id,
                    "ShadowDecision",
                    &[
                        ("step", step as i64),
                        ("reward", pay),
                        ("invoice", d.bill.milli()),
                        ("assess", cost.milli()),
                        ("offered", d.choice.map_or(-1, |v| v as i64)),
                        ("screen_pass", d.granted as i64),
                        ("execute", 0),
                        ("promote", 0),
                    ],
                )?);
                let mut refs = vec![(ARMS[i], "Examined")];
                if step > 0 {
                    refs.push((id - 1, "Previous"))
                }
                records.push(row(id, &refs)?);
            }
            if i == passive {
                greedy.update(step, i, pay)
            }
            rows.push(json!({"candidate":d.choice,"approved":d.granted,"bill":d.bill,"outcome":evidence,"assess":cost,"pay":pay}));
        }
        events.push(json!({"chosen":chosen,"periodic":step%N,"greedy":passive,"arms":rows}));
    }
    assert_eq!(events.len(), 192);
    repo.branch_at(NAME, pin, &s)?;
    let c = commit(&s, &[pin], &records)?;
    let q = repo.publish(NAME, &c, &[])?;
    println!(
        "{}",
        json!({"origin":PIN,"head":hex(q),"plans":rules,"events":events})
    );
    Ok(())
}
pub fn cold(a: &[String]) -> R<()> {
    let repo = Repository::open(Path::new(&a[2]), Durability::Device)?;
    let s = repo.load(Verify::Now)?;
    let head = repo.head(NAME)?.ok_or("head")?;
    let g = Graph::open(&s, head)?;
    assert_eq!(hex(repo.head("judgement")?.unwrap()), PIN);
    assert_eq!(link(&g, link(&g, 30, "Active")?, "Chosen")?, ARMS[0]);
    let mut choices = Choices::default();
    let mut route = vec![];
    for t in 0..192 {
        let step = t % 48;
        if step == 0 {
            choices = Choices::default()
        }
        let id = 10000 + t as Id;
        let r = g.get(id)?.record;
        if step > 0 {
            assert_eq!(link(&g, id, "Previous")?, id - 1)
        }
        let k = choices.next(step);
        assert_eq!(link(&g, id, "Examined")?, ARMS[k]);
        assert_eq!(int(r, "execute")?, 0);
        assert_eq!(int(r, "promote")?, 0);
        choices.update(step, k, int(r, "reward")?);
        route.push(k);
    }
    println!("{}", json!({"head":hex(head),"choices":route}));
    Ok(())
}

#[test]
fn unchosen_negative_judges_are_revisited() {
    let mut c = Choices::default();
    let mut visits = [0; N];
    for t in 0..48 {
        let choice = c.next(t);
        visits[choice] += 1;
        c.update(t, choice, if choice == 0 { 1 } else { -1 });
    }
    assert!(visits.iter().all(|&n| n >= 4));
    assert!(visits[0] > visits[1]);
}
