// Compiled separately from prediction. This program is the environment and scorer.
#[allow(dead_code)]
mod game;
use game::{State, C4 as G};
use std::collections::BTreeSet;

fn draw(z: &mut u64) -> u64 {
    *z ^= *z << 13;
    *z ^= *z >> 7;
    *z ^= *z << 17;
    *z
}
fn key(s: &State) -> Vec<u8> {
    (0..7)
        .flat_map(|x| (0..6).map(move |y| G.content(s, x, y)))
        .collect()
}
fn fallback(s: &State) -> u8 {
    let choices = G.moves(s);
    [3, 2, 4, 1, 5, 0, 6]
        .into_iter()
        .find(|m| choices.as_slice().contains(m))
        .unwrap()
}
// Each score is from the perspective of the side about to move.
fn score(s: State, restrict: bool, n: &mut u64) -> i8 {
    *n += 1;
    if let Some(y) = G.outcome(&s) {
        return y as i8;
    }
    if restrict && G.ply(&s) % 2 == 0 {
        return -score(G.play(&s, fallback(&s)), true, n);
    }
    G.moves(&s)
        .as_slice()
        .iter()
        .map(|&m| -score(G.play(&s, m), restrict, n))
        .max()
        .unwrap()
}
fn main() {
    let mut z = 17030;
    let mut seen = BTreeSet::new();
    let mut n = 0;
    let mut attempts = 0;
    'root: while seen.len() < 3072 {
        attempts += 1;
        let mut s = G.start();
        let mut path = String::new();
        for _ in 0..36 {
            let m = G.moves(&s);
            let legal: Vec<_> = m
                .as_slice()
                .iter()
                .copied()
                .filter(|&mv| G.outcome(&G.play(&s, mv)).is_none())
                .collect();
            if legal.is_empty() {
                continue 'root;
            }
            let mv = legal[draw(&mut z) as usize % legal.len()];
            path.push((b'0' + mv) as char);
            s = G.play(&s, mv)
        }
        if G.moves(&s).as_slice().len() < 2 {
            continue;
        }
        let a = key(&s);
        let rev = a.chunks(6).rev().flatten().copied().collect();
        if !seen.insert(a.min(rev)) {
            continue;
        }
        let mut values = [-2; 7];
        let mut after = [-2; 7];
        for &mv in G.moves(&s).as_slice() {
            let next = G.play(&s, mv);
            values[mv as usize] = -score(next, false, &mut n);
            after[mv as usize] = -score(next, true, &mut n);
        }
        println!("{} {:?} {:?}", path, values, after)
    }
    eprintln!("{} {}", attempts, n)
}
