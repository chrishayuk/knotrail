//! Evaluate acquired selectors over real Core occurrences, including shared DAGs.
use super::{hex, json, learn, lesson, node, read, Json, Stream, WIDTH};
use knotrail::ordered2::{commit, load, Body, EdgeDecl, Edit, Graph, Store};
use knotrail_learn::replay;

fn edge(id: u64, target: u64) -> EdgeDecl {
    EdgeDecl {
        id,
        target,
        port: 0,
        weight: 1.,
        body: Body::new("Input", id, &[]).unwrap(),
    }
}

fn resolve(graph: &Graph<'_>, mut id: u64) -> (u64, u64) {
    // Choose by learned position before obtaining the terminating payload.
    while graph.get(id).unwrap().record.label == "Select" {
        let slot = read(graph, id) as usize;
        let input = graph.row(id).unwrap().uses()[slot];
        assert!(input.target < id);
        id = input.target;
    }
    (id, read(graph, id))
}

pub fn run(rng: &mut Stream, n: usize) -> [Json; 3] {
    let mut store = Store::new();
    // Fit four cue meanings once on flat examples. Freeze them before drawing any edges.
    let mut roles = [0, 1, 2, 3];
    for i in (1..WIDTH).rev() {
        roles.swap(i, rng.index(i + 1));
    }
    let selectors = roles.map(|truth| learn(&lesson(truth, rng.next())).unwrap());
    let mut declarations = vec![
        (1, node(1, "Value", 7), vec![]),
        (2, node(2, "Value", 7), vec![]),
    ];
    // The oracle records a terminal occurrence, independently of graph traversal.
    let mut terminals = vec![0, 1, 2];
    let mut depths = vec![0usize; 3];
    let mut longest = 0;
    let mut redirected = Vec::new();
    for i in 0..n {
        let id = i as u64 + 3;
        let cue = if i < 2 {
            roles.iter().position(|&v| v == i).unwrap()
        } else {
            rng.index(WIDTH)
        };
        let intended = roles[cue];
        let mut targets =
            std::array::from_fn::<_, WIDTH, _>(|_| 1 + rng.index(id as usize - 1) as u64);
        if i < 2 {
            targets = [1, 2, 1, 2];
        }
        if i == 2 {
            targets[intended] = 3;
        }
        let source = targets[intended] as usize;
        terminals.push(terminals[source]);
        depths.push(depths[source] + 1);
        longest = longest.max(depths[source] + 1);
        let slot = selectors[cue];
        let edges = targets
            .iter()
            .enumerate()
            .map(|(j, &t)| edge(1 + (i * WIDTH + j) as u64, t))
            .collect();
        declarations.push((id, node(id, "Select", slot as u64), edges));
        if source == 1 {
            redirected.push(Edit::ReplaceEdge(edge(
                1 + (i * WIDTH + intended) as u64,
                2,
            )));
        }
    }
    let original = load(&store, [11; 32], declarations.into_iter().map(Ok))
        .unwrap()
        .admit(&mut store)
        .unwrap();
    let check = |store: &Store<'_>, pin, first, all_redirected| {
        let g = replay::reopen(store, &hex(pin)).unwrap();
        for (i, &t) in terminals.iter().enumerate().skip(3) {
            let expected = if all_redirected { 2 } else { t };
            assert_eq!(
                resolve(&g, i as u64),
                (expected, if expected == 1 { first } else { 7 })
            );
        }
        [resolve(&g, 3).1, resolve(&g, 4).1]
    };
    let before = check(&store, original, 7, false);
    let changed = commit(
        &store,
        &[original],
        &[Edit::PutNode(1, node(1, "Value", 12))],
    )
    .unwrap()
    .admit(&mut store)
    .unwrap();
    let after = check(&store, changed, 12, false);
    let moved = commit(&store, &[changed], &redirected)
        .unwrap()
        .admit(&mut store)
        .unwrap();
    let redirected_output = check(&store, moved, 12, true);
    let edited = commit(&store, &[moved], &[Edit::PutNode(1, node(1, "Value", 29))])
        .unwrap()
        .admit(&mut store)
        .unwrap();
    let final_output = check(&store, edited, 29, true);
    assert_eq!(check(&store, original, 7, false), before);
    assert_eq!(
        (before, after, redirected_output, final_output),
        ([7, 7], [12, 7], [7, 7], [7, 7])
    );
    assert!(longest >= 2);
    [
        json!({"equal_start":before,"change_one":after,"affected":terminals[3..].iter().filter(|&&id|id==1).count()}),
        json!({"rewired_uses":redirected.len(),"redirected":redirected_output,"change_again":final_output}),
        json!({"trained_rules":WIDTH,"unseen_nodes":n,"max_path":longest,"edges":WIDTH*n,"verified_states":5}),
    ]
}
