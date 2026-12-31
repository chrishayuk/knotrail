//! Historical distinctions can be necessary even when current answers agree.
use super::{constrain, hex, json, lesson, node, read, Json, Stream, ALL, WIDTH};
use knotrail::ordered2::{commit, load, Edit, Store};
use knotrail_learn::replay;

fn preserve(rng: &mut Stream) -> Json {
    // Each witness can issue repeated reports. Future operations withdraw a
    // named witness. Compare the full event log with two compressed summaries.
    let mut log = Vec::new();
    let mut votes = [0i64; 4];
    let mut total = 0;
    for (w, vote) in votes.iter_mut().enumerate() {
        let sign = if w % 2 == 0 { 1 } else { -1 };
        for _ in 0..(2 + rng.index(5)) {
            log.push((w, sign));
            *vote += sign;
            total += sign;
        }
    }
    // Include future positive and negative reports to distinguish tied summaries.
    let mut checked = 0;
    let mut lost = 0;
    for removed in 0..16 {
        for addition in -12..=12 {
            let gold = (log
                .iter()
                .filter(|(w, _)| removed & (1 << w) == 0)
                .map(|(_, v)| *v)
                .sum::<i64>()
                + addition)
                .signum();
            let kept = (votes
                .iter()
                .enumerate()
                .filter(|(w, _)| removed & (1 << w) == 0)
                .map(|(_, v)| *v)
                .sum::<i64>()
                + addition)
                .signum();
            assert_eq!(kept, gold);
            lost += usize::from((total + addition).signum() != gold);
            checked += 1;
        }
    }
    assert!(lost > 0);
    json!({"reports":log.len(),"counts":votes.len(),"futures":checked,
        "by_source_errors":0,"total_only_errors":lost})
}

pub fn run(rng: &mut Stream) -> [Json; 2] {
    let slot = rng.index(WIDTH);
    let rows = lesson(slot, 20);
    let mut store = Store::new();
    let start = load(
        &store,
        [9; 32],
        [Ok((1, node(1, "Possibilities", ALL), vec![]))],
    )
    .unwrap()
    .admit(&mut store)
    .unwrap();
    let next = |store: &mut Store<'_>, pin, row| {
        let current = replay::reopen(store, &hex(pin)).unwrap();
        let mask = constrain(read(&current, 1), row);
        commit(
            store,
            &[pin],
            &[Edit::PutNode(1, node(1, "Possibilities", mask))],
        )
        .unwrap()
        .admit(store)
        .unwrap()
    };
    let first = next(&mut store, start, &rows[0]);
    let other = lesson(slot ^ 2, 20);
    let direct = next(&mut store, first, &rows[1]);
    let alternate = next(&mut store, first, &other[1]);
    let repeated = next(&mut store, first, &rows[1]);
    assert_ne!(direct, alternate);
    assert_eq!(direct, repeated);
    for (pin, expected) in [
        (first, constrain(ALL, &rows[0])),
        (direct, 1 << slot),
        (alternate, 1 << (slot ^ 2)),
    ] {
        assert_eq!(
            read(&replay::reopen(&store, &hex(pin)).unwrap(), 1),
            expected
        );
    }
    assert!(replay::reopen(&store, &"00".repeat(32)).is_err());
    [
        preserve(rng),
        json!({"start":hex(first),"continued":hex(direct),
        "alternative":hex(alternate),"repeat_exact":direct==repeated}),
    ]
}

#[test]
fn random_branches_match_full_evidence_and_preserve_every_parent() {
    for seed in 0..16 {
        let mut rng = Stream(seed);
        let mut store = Store::new();
        let start = load(
            &store,
            [7; 32],
            [Ok((1, node(1, "Possibilities", ALL), vec![]))],
        )
        .unwrap()
        .admit(&mut store)
        .unwrap();
        let mut past = vec![(start, vec![])];
        for i in 0..64 {
            let branch = rng.index(past.len());
            let (pin, mut log) = past[branch].clone();
            let state = read(&replay::reopen(&store, &hex(pin)).unwrap(), 1);
            let xs = std::array::from_fn(|_| rng.next() % 3);
            let answer = if i % 9 == 0 { 4 } else { xs[rng.index(WIDTH)] };
            let row = (xs, answer);
            let updated = constrain(state, &row);
            log.push(row);
            let next = commit(
                &store,
                &[pin],
                &[Edit::PutNode(1, node(1, "Possibilities", updated))],
            )
            .unwrap()
            .admit(&mut store)
            .unwrap();
            past.push((next, log));
        }
        // Oracle re-evaluates the entire branch without the incremental mask.
        for (pin, log) in past {
            let mask = read(&replay::reopen(&store, &hex(pin)).unwrap(), 1);
            for j in 0..WIDTH {
                assert_eq!(
                    mask & (1 << j) != 0,
                    log.iter().all(|(xs, y)| xs[j] == *y),
                    "seed={seed},branch={log:?}"
                );
            }
        }
    }
}
