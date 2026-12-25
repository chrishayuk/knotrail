//! Replace a spreadsheet formula under a consumer-defined test panel.
use knotrail::{
    compute::{Call, Limits, Operations, Session},
    ordered2::{commit, Body, EdgeDecl, Edit, Failure, Graph, Repository, Store, Verify},
    snapshot::{pin, Error, Pin},
    substitution::{rollback, substitute, Boundary},
};
use std::collections::BTreeSet;
struct Sheet;
impl Operations for Sheet {
    type Value = i64;
    type Error = ();
    fn version(&self) -> Pin {
        pin(b"sheet/checked-integer/1")
    }
    fn identity(&self, x: &i64) -> Pin {
        pin(&x.to_le_bytes())
    }
    fn run(&self, c: Call<'_, i64>) -> Result<i64, ()> {
        let first = || c.inputs.first().and_then(|v| v.value()).copied().ok_or(());
        match c.node.record.label {
            "Input" => c.observed.copied().ok_or(()),
            "Sum" => c
                .inputs
                .iter()
                .try_fold(0i64, |a, b| a.checked_add(*b.value().ok_or(())?).ok_or(())),
            "Twice" => first()?.checked_mul(2).ok_or(()),
            "Once" => first(),
            _ => Err(()),
        }
    }
}
fn node(id: u64, label: &str) -> Edit {
    Edit::PutNode(id, Body::new(label, id, &[]).unwrap())
}
fn wire(id: u64, target: u64) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.,
        body: Body::new("Input", id, &[]).unwrap(),
    }
}
fn seed(db: &mut Repository) -> Pin {
    let changes = [
        node(1, "Input"),
        node(2, "Sum"),
        node(3, "Sum"),
        Edit::SetRow(2, vec![wire(10, 1), wire(11, 1)]),
        Edit::SetRow(3, vec![wire(12, 2)]),
    ];
    db.publish("main", &commit(&Store::new(), &[], &changes).unwrap())
        .unwrap()
}
#[derive(Debug)]
struct Evidence {
    values: Vec<i64>,
    causes: Vec<Pin>,
    ran: usize,
}
fn evaluate(g: &Graph<'_>, _: &Boundary) -> Result<Evidence, Failure> {
    let mut s = Session::new(
        Sheet,
        g,
        Limits {
            operations: 100,
            workers: 1,
            remembered: 16,
        },
    )?;
    let mut e = Evidence {
        values: vec![],
        causes: vec![],
        ran: 0,
    };
    for (tick, x) in [0, 7, -4].into_iter().enumerate() {
        let trace = s.observe(g, [(1, x)]).map_err(|_| Error::Invalid)?;
        e.ran += trace.ran();
        e.values
            .push(*s.value(tick as u64, 3).ok_or(Error::Missing)?);
        e.causes
            .push(s.cause(tick as u64, 3).ok_or(Error::Missing)?);
    }
    Ok(e)
}
fn demonstrate(path: &std::path::Path) -> Result<(), Failure> {
    let mut repo = Repository::open(path)?;
    let root = seed(&mut repo);
    let region = BTreeSet::from([2]);
    let contract = |a: &Evidence, b: &Evidence| a.values == b.values;
    let bad = substitute(
        &mut repo,
        "main",
        root,
        &region,
        &[node(2, "Once")],
        evaluate,
        contract,
    )?;
    assert!(!bad.published);
    assert_eq!(bad.before.values, [0, 14, -8]);
    assert_eq!(bad.after.values, [0, 7, -4]);
    assert_eq!(repo.head("main")?, Some(root));
    assert!(Graph::open(&repo.load(Verify::Now)?, bad.candidate).is_err());
    let good = substitute(
        &mut repo,
        "main",
        root,
        &region,
        &[node(2, "Twice")],
        evaluate,
        contract,
    )?;
    assert!(good.published);
    assert_ne!(good.before.causes, good.after.causes);
    assert_eq!(
        good.boundary
            .inputs
            .iter()
            .map(|e| (e.slot, e.edge))
            .collect::<Vec<_>>(),
        [(0, 10), (1, 11)]
    );
    assert_eq!(good.boundary.outputs[0].edge, 12);
    println!(
        "rejected {:?}, accepted {:?}, operations {} / {}",
        bad.after.values, good.after.values, good.before.ran, good.after.ran
    );
    drop(repo);
    let mut repo = Repository::open(path)?;
    assert_eq!(repo.head("main")?, Some(good.candidate));
    assert!(rollback(&mut repo, "main", good.candidate, [0; 32]).is_err());
    let back = rollback(&mut repo, "main", good.candidate, root)?;
    assert_ne!(back, root);
    let store = repo.load(Verify::Now)?;
    let state = |p| Graph::open(&store, p).unwrap().state();
    assert_eq!(state(root), state(back));
    assert_ne!(state(root), state(good.candidate));
    assert_eq!(
        evaluate(&Graph::open(&store, back)?, &good.boundary)?.values,
        good.before.values
    );
    println!("reopened and rolled back with history intact");
    Ok(())
}
fn main() {
    let dir = std::env::temp_dir().join(format!("knotrail-sheet-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let result = demonstrate(&dir.join("sheet"));
    std::fs::remove_dir_all(dir).unwrap();
    result.unwrap()
}
#[test]
fn spreadsheet() {
    main()
}

#[test]
fn invalid_edits_refusals_and_competing_writers() {
    let dir = std::env::temp_dir().join(format!("knotrail-race-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("db");
    let mut repo = Repository::open(&path).unwrap();
    let root = seed(&mut repo);
    let region = BTreeSet::from([2]);
    for edit in [
        node(1, "Once"),
        node(2, "Sum"),
        Edit::ReplaceEdge(wire(10, 2)),
        Edit::RemoveEdge(11),
        node(2, "Unknown"),
    ] {
        let result = substitute(
            &mut repo,
            "main",
            root,
            &region,
            &[edit],
            evaluate,
            |_, _| panic!("invalid candidate"),
        );
        assert!(result.is_err());
        assert_eq!(repo.head("main").unwrap(), Some(root));
    }
    let mut other = Repository::open(&path).unwrap();
    let next = commit(
        &other.load(Verify::Now).unwrap(),
        &[root],
        &[node(2, "Once")],
    )
    .unwrap();
    let result = substitute(
        &mut repo,
        "main",
        root,
        &region,
        &[node(2, "Twice")],
        evaluate,
        |_, _| {
            other.publish("main", &next).unwrap();
            true
        },
    );
    assert!(matches!(result, Err(Failure::Graph(Error::Stale))));
    assert_eq!(repo.head("main").unwrap(), Some(next.pin()));
    assert!(rollback(&mut repo, "main", root, next.pin()).is_err());
    drop(repo);
    drop(other);
    std::fs::remove_dir_all(dir).unwrap();
}
