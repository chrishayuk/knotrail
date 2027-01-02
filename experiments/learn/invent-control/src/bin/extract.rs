//! Separate, pinned supplier. Exports only the reachable seven tests.
use knotrail::ordered2::*;
use learn_invent_control::*;
fn main() -> R<()> {
    let path = std::env::args().nth(1).unwrap();
    let repo = Repository::open(path.as_ref(), Durability::Device)?;
    let h = repo.head("control")?.ok_or("head")?;
    assert_eq!(
        hex(h),
        "53edaadf533ae2524508f6cc28c45e855c2ba30d9dcb65c8d70ccac767fe98d2"
    );
    let store = repo.load(Verify::Now)?;
    let g = Graph::open(&store, h)?;
    let (p, ids) = read(&g, link(&g, 5, "Adaptive")?)?;
    println!("{}", serde_json::json!({"pin":hex(h),"ids":ids,"policy":p}));
    Ok(())
}
