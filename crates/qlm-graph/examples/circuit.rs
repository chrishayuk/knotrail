//! A signal follows two independent paths through the same component.
fn main() -> Result<(), &'static str> {
    // A hop is (local port, destination), scoped to the source row.
    let circuit = [
        vec![((0, 1usize), 0.25), ((1, 1), 0.5)],
        vec![((0, 2), 0.5)],
        vec![],
    ];
    let mut arrivals = Vec::new();
    qlm_graph::visit(
        &[0],
        Some(1.0),
        |id| circuit.get(id).ok_or("unknown component"),
        |(_, id)| id,
        |_, (port, _), next, weight| {
            if let Some((_, target)) = next {
                arrivals.push((port, target, weight));
            }
            Ok(())
        },
    )?;
    assert_eq!(arrivals, [(0, 2, 0.125), (1, 2, 0.25)]);
    println!("{arrivals:?}");
    Ok(())
}
