//! Three consumers, one ordered visitor. Run with cargo run --example recipes.
use knotrail::visit;
type Link = ((usize, usize), f64); // (use ID, target), multiplier

/// Return (first use, final target, contribution) for each two-hop route.
fn routes(rows: &[Vec<Link>]) -> Result<Vec<(usize, usize, f64)>, &'static str> {
    let mut paths = Vec::new();
    visit(
        &[0],
        Some(1.0),
        |id| rows.get(id).ok_or("missing dependency"),
        |(_, target)| target,
        |_, (first, _), second, weight| {
            if let Some((_, end)) = second {
                // A two-hop visit does not fetch the terminal row. This recipe requires it.
                rows.get(end).ok_or("missing dependency")?;
                paths.push((first, end, weight));
            }
            Ok(())
        },
    )?;
    Ok(paths)
}
fn main() -> Result<(), &'static str> {
    // Spreadsheet. C1 reads B1, which reads A1 twice. Keep both terms.
    let sheet = [vec![((1, 1), 1.)], vec![((2, 2), 1.), ((3, 2), 1.)], vec![]];
    let terms = routes(&sheet)?;
    assert_eq!(terms.len(), 2);
    for input in [0., 7., -4.] {
        let value: f64 = terms.iter().map(|(_, _, w)| input * w).sum();
        assert_eq!(value, input * 2.);
        println!("A1={input}, C1={value}");
    }
    // Build dependencies. A header feeds two objects and both feed one binary.
    let mut build = [
        vec![((1, 1), 1.), ((2, 2), 1.)],
        vec![((3, 3), 1.)],
        vec![((4, 3), 1.)],
        vec![],
    ];
    let paths = routes(&build)?;
    let targets: std::collections::BTreeSet<_> = paths.iter().map(|p| p.1).collect();
    assert_eq!((paths.len(), targets.len()), (2, 1));
    println!("two causes, one binary {targets:?}");
    // Evolve the routing table. The second object now feeds a separate tool.
    build[2][0] = ((4, 4), 1.);
    assert_eq!(routes(&build), Err("missing dependency"));
    let mut updated = build.to_vec();
    updated.push(vec![]);
    assert_eq!(routes(&updated)?, [(1, 3, 1.), (2, 4, 1.)]);

    // Supply chain. Two depots receive 60% and 40%, with different yields.
    let supply = [
        vec![((1, 1), 0.6), ((2, 2), 0.4)],
        vec![((3, 3), 0.9)],
        vec![((4, 3), 0.8)],
        vec![],
    ];
    let delivered: f64 = routes(&supply)?.iter().map(|p| 100. * p.2).sum();
    assert!((delivered - 86.).abs() < 1e-10);
    println!("delivered {delivered:.1} units");
    Ok(())
}
