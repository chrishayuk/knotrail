use qlm_graph::visit;

#[test]
fn observer_failure_blocks_fetch_and_missing_rows_propagate() {
    let mut fetched = vec![];
    let mut run = |stop| {
        visit(
            &[0],
            Some(0.5),
            |i| {
                fetched.push(i);
                if i == 0 {
                    Ok([(1, 1.)])
                } else {
                    Err("missing")
                }
            },
            |id| id,
            |_, _, _, _| if stop { Err("stop") } else { Ok(()) },
        )
    };
    assert_eq!(run(true), Err("stop"));
    assert_eq!(run(false), Err("missing"));
    assert_eq!(fetched, [0, 0, 1]);
}

#[test]
fn every_four_slot_binary_wiring_matches_ordered_products() {
    for mask in 0..16 {
        let rows: Vec<_> = (0..2)
            .map(|n| {
                (0..2)
                    .map(|slot| {
                        let index = 2 * n + slot;
                        ((index, (mask >> index) & 1), 0.13 + index as f64 * 0.11)
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        for starts in [vec![], vec![0], vec![1, 0, 1]] {
            let mut expected = vec![];
            for &n in &starts {
                for &(a, w) in &rows[n] {
                    expected.push((n, a, None, w.to_bits()));
                    for &(b, v) in &rows[a.1] {
                        expected.push((n, a, Some(b), ((0.7 * w) * v).to_bits()));
                    }
                }
            }
            let mut seen = vec![];
            visit(
                &starts,
                Some(0.7),
                |id| rows.get(id).ok_or("unknown"),
                |h| h.1,
                |n, a, b, w| {
                    seen.push((n, a, b, w.to_bits()));
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(seen, expected);
        }
    }
}

#[test]
fn observer_can_refuse_overflow_before_later_rows() {
    let mut visited = vec![];
    let r = visit(
        &[0, 2],
        Some(2.),
        |id| {
            visited.push(id);
            Ok([(1, f64::MAX)])
        },
        |id| id,
        |_, _, _, w| if w.is_finite() { Ok(()) } else { Err("weight") },
    );
    assert_eq!(r, Err("weight"));
    assert_eq!(visited, [0, 1]);
}
