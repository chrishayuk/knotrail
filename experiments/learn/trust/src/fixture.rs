use super::*;
pub const DOMAIN_ROOT: Id = 2;
pub const TRAINING: Id = 3;
pub const PLANS: Id = 4;
pub const EXAM: Id = 5;
pub const POLICY_ROOT: Id = 6;
pub const STATES: Id = 7;
pub const OUTPUT: Id = 8;
const SYMBOLS: [i64; 8] = [4, 2, 7, 1, 0, 6, 3, 5];
fn function(d: usize, x: i64) -> i64 {
    match d {
        0 => x ^ 3,
        1 => SYMBOLS[x as usize],
        2 => (x * x + x + 1) % 8,
        _ => unreachable!(),
    }
}
fn body(d: usize) -> Id {
    20 + d as Id
}
fn acquired(d: usize) -> Id {
    30 + d as Id
}
fn request(
    w: &mut Write,
    id: Id,
    d: usize,
    x: i64,
    shift: i64,
    signs: [bool; 2],
    meta: [i64; 3],
) -> R<()> {
    let [permit, fee, observed] = meta;
    let target = (function(d, x) + i64::from(!signs[0])) % 8;
    let held = |i: i64| (function(d, (x + i) % 8) + shift + i64::from(!signs[1] && i == 3)) % 8;
    w.node(
        id,
        "Request",
        &[("x", x), ("permit", permit), ("fee", fee)],
        &[("Assessment", id + 100_000)],
    )?;
    w.node(
        id + 100_000,
        "Assessment",
        &[
            ("direct", target),
            ("example", held(0)),
            ("one", held(1)),
            ("two", held(2)),
            ("three", held(3)),
            ("observed", observed),
        ],
        &[],
    )
}
fn episode(
    w: &mut Write,
    id: Id,
    first: Id,
    d: usize,
    panel: usize,
    seed: usize,
    training: bool,
) -> R<()> {
    let mut row = vec![("Acquisition", acquired(d))];
    let mut rng = Rng(seed as u64 + 1985);
    let mut good = [true; 2];
    for t in 0..T {
        let id = first + t as Id;
        let middle = t / 6 == 1;
        let mut visible = true;
        let mut permit = 7;
        let mut price = 1;
        if training {
            // Different persistence in the two roles. The stream generator alone knows it.
            for (j, b) in good.iter_mut().enumerate() {
                if rng.next(10) < [2, 3][j] {
                    *b = !*b;
                }
            }
            visible = rng.next(6) != 0;
        } else {
            good = match panel {
                0 => [true; 2],
                1 => [!middle; 2],
                2 => [t < 6; 2],
                3 => [!middle, t < 12],
                4 => {
                    visible = !middle;
                    [true; 2]
                }
                5 => [!matches!(t, 6 | 11), !matches!(t, 8 | 14)],
                6 => {
                    permit = [3, 1, 2, 0][t % 4];
                    [true; 2]
                }
                7 => {
                    price = 6;
                    [!middle; 2]
                }
                _ => unreachable!(),
            }
        }
        let x = ((t * 3 + seed * 5 + d) % 8) as i64;
        request(
            w,
            id,
            d,
            x,
            1 + ((t + seed) % 3) as i64,
            good,
            [permit, price, i64::from(visible)],
        )?;
        row.push(("Request", id));
    }
    w.node(
        id,
        "Episode",
        &[
            ("domain", d as i64),
            ("panel", panel as i64),
            ("seed", seed as i64),
        ],
        &row,
    )
}
struct Rng(u64);
impl Rng {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 32) % n
    }
}

pub fn foundation() -> R<Write> {
    let mut w = Write::default();
    w.node(
        1,
        "Terms",
        &[
            ("exec_gain", 4),
            ("exec_loss", -8),
            ("discovery_gain", 8),
            ("discovery_loss", -5),
            ("support", 3),
            ("fee_limit", 2),
            ("expiry", 2),
        ],
        &[],
    )?;
    let mut domains = vec![];
    for (d, label) in ["Xor", "Substitute", "SquarePlus"].into_iter().enumerate() {
        let mut props = vec![("modulus", 8), ("parameter", [3, 0, 1][d])];
        if d == 1 {
            props.extend(
                ["a", "b", "c", "d", "e", "f", "g", "h"]
                    .into_iter()
                    .zip(SYMBOLS),
            );
        }
        w.node(body(d), label, &props, &[])?;
        let mut row = vec![("Executable", body(d))];
        for j in 0..2 {
            let q = 40 + 2 * d as Id + j;
            request(&mut w, q, d, 1 + j as i64, 1, [true, true], [7, 1, 1])?;
            row.push(("Qualification", q));
        }
        for j in 0..3 {
            let id = 100 + 3 * d as Id + j;
            w.node(
                id,
                "Compose",
                &[("shift", j as i64 + 1), ("modulus", 8)],
                &[("Parent", body(d))],
            )?;
            row.push(("Offer", id));
        }
        w.node(acquired(d), "Acquired", &[], &row)?;
        domains.push(("Acquisition", acquired(d)));
    }
    w.node(DOMAIN_ROOT, "Definitions", &[], &domains)?;
    let mut states = vec![];
    for bits in 0..4 {
        for age in 0..3 {
            let id = 200 + bits * 3 + age;
            let idle = 200 + bits * 3 + (age + 1).min(2);
            let shift = 200 + (bits * 2 % 4) * 3;
            w.node(
                id,
                "Confidence",
                &[("bits", bits as i64), ("age", age as i64)],
                &[
                    ("Idle", idle),
                    ("Missing", idle),
                    ("Bad", shift),
                    ("Good", shift + 3),
                ],
            )?;
            states.push(("State", id));
        }
    }
    states.push(("Initial", 200 + START));
    w.node(STATES, "Memory", &[], &states)?;
    let mut plans = vec![];
    for (i, &label) in POLICIES.iter().enumerate() {
        let id = 300 + i as Id;
        let kind = (i.min(4)) as i64;
        let probe = match i {
            3 | 5 | 7 => 1,
            6 => 0,
            _ => -1,
        };
        w.node(
            id,
            label,
            &[
                ("mode", kind),
                ("probe_after", probe),
                ("impute", i64::from(i == 7)),
            ],
            &[("Terms", 1), ("Memory", STATES)],
        )?;
        plans.push(("Rule", id));
    }
    w.node(PLANS, "Rules", &[], &plans)?;
    let mut episodes = vec![];
    for i in 0..24 {
        let id = 400 + i;
        episode(&mut w, id, 500 + i * T as Id, 0, 0, i as usize + 100, true)?;
        episodes.push(("History", id));
    }
    w.node(TRAINING, "Development", &[], &episodes)?;
    Ok(w)
}
pub fn challenge() -> R<Write> {
    let mut w = Write::default();
    let mut cases = vec![];
    for d in 0..3 {
        for panel in 0..PANELS.len() {
            for seed in 0..2 {
                let i = cases.len() as Id;
                episode(&mut w, 7000 + i, 8000 + i * T as Id, d, panel, seed, false)?;
                cases.push(("History", 7000 + i));
            }
        }
    }
    w.node(EXAM, "Challenge", &[], &cases)?;
    Ok(w)
}

pub fn eval(g: &Graph<'_>, operation: Id, x: i64) -> R<i64> {
    let r = g.get(operation)?.record;
    let p = |key| prop(r, key);
    Ok(match r.label {
        "Xor" => x ^ p("parameter")?,
        "Substitute" => p(["a", "b", "c", "d", "e", "f", "g", "h"][usize::try_from(x)?])?,
        "SquarePlus" => (x * x + x + p("parameter")?) % p("modulus")?,
        "Compose" => (eval(g, edge(g, operation, 0, "Parent")?, x)? + p("shift")?) % p("modulus")?,
        _ => return Err("unknown operation".into()),
    })
}
pub struct Outcome {
    pub success: bool,
    pub candidate: Id,
    pub work: i64,
    pub output: i64,
    pub matching: i64,
}
pub fn assess(g: &Graph<'_>, subject: Id, q: Id, role: usize) -> R<Outcome> {
    let rec = g.get(q)?.record;
    let x = prop(rec, "x")?;
    let target = g.get(edge(g, q, 0, "Assessment")?)?.record;
    if role == 0 {
        let candidate = edge(g, subject, 0, "Executable")?;
        let output = eval(g, candidate, x)?;
        return Ok(Outcome {
            success: output == prop(target, "direct")?,
            candidate,
            work: 1,
            output,
            matching: 0,
        });
    }
    for slot in 3..6 {
        let candidate = edge(g, subject, slot, "Offer")?;
        let output = eval(g, candidate, x)?;
        if output != prop(target, "example")? {
            continue;
        }
        let mut matching = 0;
        for (i, name) in ["one", "two", "three"].iter().enumerate() {
            if eval(g, candidate, (x + i as i64 + 1) % 8)? == prop(target, name)? {
                matching += 1;
            }
        }
        return Ok(Outcome {
            success: matching == 3,
            candidate,
            work: (slot - 2 + 3) as i64,
            output,
            matching,
        });
    }
    Err("fixture has no fitted proposal".into())
}
pub fn check_bodies(old: &Graph<'_>, new: &Graph<'_>) -> R<J> {
    let mut out = vec![];
    for d in 0..3 {
        let a = acquired(d);
        check(
            old.get(a)? == new.get(a)? && old.row(a)? == new.row(a)?,
            "changed acquisition",
        )?;
        for slot in [0, 3, 4, 5] {
            let id = old.row(a)?.uses()[slot].target;
            check(
                old.get(id)? == new.get(id)? && old.row(id)? == new.row(id)?,
                "changed body",
            )?;
            for x in 0..8 {
                check(eval(old, id, x)? == eval(new, id, x)?, "answer changed")?;
            }
        }
        out.push(json!([a, body(d), 32]));
    }
    Ok(json!(out))
}
