//! A consumer replaces the feed-forward block of one layer of a TinyStories
//! model: by the same arithmetic in one operation, by a smaller block, and by
//! a table that is wrong as soon as something new arrives. Every step is
//! compared with a run from nothing.
//!
//! cargo run --release --locked --manifest-path qualify/larql/Cargo.toml \
//!     --example substitution -- CHECKPOINT
#[allow(dead_code)]
#[path = "../../src/model.rs"]
mod model;
#[allow(dead_code)]
#[path = "../../src/program.rs"]
mod program;
#[allow(dead_code)]
#[path = "../../src/weights.rs"]
mod weights;

mod check;
mod demo;
mod later;
mod ops;
mod region;
mod within;

use check::{held, Outcome};
use demo::{short, Demo, Expect, MAIN};
use knotrail::{
    compute::{Dependence, Session},
    ordered2::{commit, Durability, Graph, Repository, Store, Verify},
    snapshot::pin,
    substitution::{receipts, requalify, resources, Verdict},
};
use knotrail_qualify::Meter;
use model::{backend, Model};
use ops::{hold_small, hold_table, Shelf, Small, Table, Wider, FUSED, SMALL, TABLE};
use program::{options, Part, Plan, Program};
use region::replaced;
use std::{
    collections::BTreeSet,
    env, fs,
    path::PathBuf,
    process::{self, ExitCode},
    sync::Arc,
    time::Instant,
};
use within::within;

#[global_allocator]
static METER: Meter = Meter;

const CHECKPOINT: &str = "KNOTRAIL_CHECKPOINT";
const USAGE: &str = "usage: substitution [CHECKPOINT] [--positions N] [--layer N] \
                     [--kept N] [--tolerance X] [--backend production|reference]";
/// The file of the repository, in a directory of its own.
const GRAPHS: &str = "graphs";
/// `Once upon a time there was a little girl named Lily. She loved to`, over and
/// over.
const PROMPT: [usize; 15] = [
    7454, 2402, 257, 640, 612, 373, 257, 1310, 2576, 3706, 20037, 13, 1375, 6151, 284,
];
/// What is seen before anything is replaced: the prompt, and the prompt with
/// another token at one position.
const SEEN: [Option<(usize, usize)>; 4] =
    [None, Some((8, 2933)), Some((10, 3290)), Some((14, 3797))];
/// What arrives after the wrong replacement was published.
const LATER: (usize, usize) = (12, 367);
/// What arrives after the exact one was.
const LAST: (usize, usize) = (5, 262);
/// The largest difference allowed between two numbers, unless another is given.
const TOLERANCE: f64 = 0.1;

struct Arguments {
    checkpoint: Option<PathBuf>,
    positions: usize,
    layer: Option<usize>,
    kept: Option<usize>,
    tolerance: f64,
    backend: String,
}
fn arguments() -> Outcome<Arguments> {
    let mut out = Arguments {
        checkpoint: env::var_os(CHECKPOINT).map(PathBuf::from),
        positions: 16,
        layer: None,
        kept: None,
        tolerance: TOLERANCE,
        backend: "production".into(),
    };
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut next = || args.next().ok_or(USAGE);
        match arg.as_str() {
            "--positions" => out.positions = next()?.parse()?,
            "--layer" => out.layer = Some(next()?.parse()?),
            "--tolerance" => out.tolerance = next()?.parse()?,
            "--backend" => out.backend = next()?,
            "--kept" => out.kept = Some(next()?.parse()?),
            path if !path.starts_with('-') => out.checkpoint = Some(path.into()),
            _ => return Err(USAGE.into()),
        }
    }
    Ok(out)
}
/// A directory that is removed when it goes.
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        // Best effort. It is in the system's temporary directory.
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn described(change: Option<(usize, usize)>) -> String {
    match change {
        None => "the prompt".into(),
        Some((position, token)) => format!("the prompt with token {token} at position {position}"),
    }
}
fn run() -> Outcome<bool> {
    let arguments = arguments()?;
    let Some(checkpoint) = arguments
        .checkpoint
        .as_deref()
        .filter(|p| weights::is_present(p))
    else {
        println!(
            "SKIPPED: nothing was run. Name a directory with {} and {}, as an argument or in \
             {CHECKPOINT}.",
            weights::CONFIG,
            weights::TENSORS
        );
        return Ok(true);
    };
    let start = Instant::now();
    let (weights, bytes) = weights::read(checkpoint)?;
    let shape = weights.shape.clone();
    let own = || backend(&arguments.backend).ok_or(USAGE);
    let model = Arc::new(Model::new(weights, &bytes, own()?));
    let plan = Plan {
        layers: shape.is_local.len(),
        positions: arguments.positions,
    };
    let layer = arguments.layer.unwrap_or(plan.layers / 2);
    if layer >= plan.layers || plan.positions < 2 {
        return Err(USAGE.into());
    }
    println!(
        "model: {} layers, {} wide, {} hidden units in a feed-forward part, {} tokens; {} \
         positions; {} backend of LARQL",
        plan.layers, shape.hidden, shape.inner, shape.vocabulary, plan.positions, arguments.backend
    );
    println!(
        "weights: {} bytes read from the checkpoint, digest {}",
        bytes.len(),
        short(pin(&bytes))
    );
    drop(bytes);
    let tokens = PROMPT.into_iter().cycle().take(plan.positions);
    let tokens: Vec<usize> = tokens.map(|t| t % shape.vocabulary).collect();
    let prompt = |change: Option<(usize, usize)>| {
        let mut tokens = tokens.clone();
        if let Some((position, token)) = change {
            tokens[position % plan.positions] = token % shape.vocabulary;
        }
        tokens
    };
    let scratch = Scratch(env::temp_dir().join(format!("knotrail-substitution-{}", process::id())));
    fs::create_dir_all(&scratch.0)?;
    let mut repository = Repository::create(&scratch.0.join(GRAPHS), Durability::Device)?;
    let shelf = Shelf::default();
    let ops = Wider {
        program: Program {
            model: model.clone(),
            dependence: Dependence::Value,
        },
        shelf: shelf.clone(),
    };
    let first = commit(&Store::new(), &[], &plan.declare(&model, &tokens)?)?;
    let root = repository.publish(MAIN, &first, &[])?;
    let store = repository.load(Verify::Now)?;
    let (session, block, operations) = {
        let graph = Graph::open(&store, root)?;
        let session = Session::new(ops.clone(), &graph, options())?;
        let block = region::block(&graph, &plan, layer)?;
        (session, block, graph.counts()?.0)
    };
    println!(
        "graph: {operations} operations, published as {}",
        short(root)
    );
    let mut demo = Demo {
        repository,
        store,
        session,
        ops,
        plan,
        names: region::names(&plan),
        root,
        region: block,
        layer,
        ticks: vec![],
        is_right: true,
    };

    println!("\n1. The original computation");
    for (n, change) in SEEN.into_iter().enumerate() {
        let step = format!("observation {n}, {}", described(change));
        demo.observe(&step, &prompt(change), Expect::Same)?;
    }
    let kept = held(&demo.session, &Graph::open(&demo.store, root)?)?;
    let rows: usize = kept.iter().map(|tick| tick.len()).sum();
    println!(
        "kept: {rows} rows of the original over {} ticks",
        kept.len()
    );

    println!("\n2. The region: the feed-forward block of layer {layer}");
    region::show(&Graph::open(&demo.store, root)?, &demo.region, &demo.names)?;
    println!(
        "not visible at the boundary: the block's weights (gain and bias of the norm, both \
         projections and their biases), which the operations keep in their own code"
    );

    println!("\n3. Replacements");
    let mut table = Table::default();
    for tick in &kept {
        for position in 0..plan.positions {
            let row = |part| tick.get(&plan.part(layer, position, part));
            let (input, output) = (row(Part::AttentionSum), row(Part::Feed));
            table.learn(input.ok_or("no input")?, output.ok_or("no output")?);
        }
    }
    let entries = table.len();
    let table = hold_table(&shelf, table)?;
    let fewer = Small {
        kept: arguments.kept.unwrap_or(shape.inner / 2),
        is_coarse: false,
    };
    let coarser = Small {
        kept: shape.inner,
        is_coarse: true,
    };
    let mut smalls = vec![];
    for small in [fewer, coarser] {
        let bits = if small.is_coarse { 16 } else { 32 };
        let what = format!("{} hidden units of {bits} bits", small.kept);
        let name = hold_small(&shelf, checkpoint, own()?, layer, small)?;
        smalls.push((what, replaced(&plan, layer, SMALL, Some(name))?, name));
    }
    let fused = replaced(&plan, layer, FUSED, None)?;
    let memorised = replaced(&plan, layer, TABLE, Some(table))?;
    println!("{FUSED}: the norm and the feed-forward part in one operation, meant to be equal");
    for (what, _, (name, length)) in &smalls {
        println!(
            "{SMALL}: {what} instead of {} of 32, weights {} of {length} bytes, an approximation",
            shape.inner,
            short(*name)
        );
    }
    println!(
        "{TABLE}: {entries} inputs met in {} ticks with what the block gave, {} of {} bytes; \
         for any other input it gives the answer for the nearest one, which is wrong",
        kept.len(),
        short(table.0),
        table.1
    );

    println!("\n4. Trials in memory, nothing published");
    let seen = demo.ticks.clone();
    let enough = seen.len() as u64;
    let all = demo.panel(&seen, enough);
    let short_panel = demo.panel(&seen[..1], enough);
    let tried = demo.try_out("fused, on one observation only", &fused, &short_panel)?;
    let is_open = matches!(tried.verdict(), Verdict::Insufficient(_));
    demo.must(is_open, "one observation is not enough");
    let tried = demo.try_out("fused, on all observations", &fused, &all)?;
    demo.must(
        *tried.verdict() == Verdict::Accepted,
        "the fused block passes",
    );
    for (what, edits, _) in &smalls {
        let tried = demo.try_out(&format!("{what}, bit for bit"), edits, &all)?;
        demo.must(
            *tried.verdict() == Verdict::Rejected,
            "an approximation differs",
        );
        tried.receipt.keep(&mut demo.repository)?;
        let close = within(demo.panel(&seen, enough), arguments.tolerance);
        let tried = demo.tried(edits, &close)?;
        let found = close.compare(&tried.original.evidence, &tried.candidate.evidence);
        println!("{what}, with a tolerance: {}", tried.verdict());
        if let Some(most) = found.furthest {
            println!("  furthest apart anywhere: {most}");
        }
        if let Some((tick, point)) = found.beyond {
            println!("  first beyond: tick {tick}, {}", demo.point(point)?);
        }
    }
    let tried = demo.try_out("the table, on all observations", &memorised, &all)?;
    demo.must(
        *tried.verdict() == Verdict::Accepted,
        "the table agrees so far",
    );

    println!("\n5. A wrong replacement that agrees with everything seen");
    let done = demo.publish("the table, published", &memorised, &all)?;
    demo.must(
        *done.verdict() == Verdict::Accepted,
        "the table is accepted",
    );
    let wrong = done.receipt.candidate;
    demo.follow("the session follows the table", wrong, Expect::Same)?;
    let step = format!("a later observation, {}", described(Some(LATER)));
    demo.observe(&step, &prompt(Some(LATER)), Expect::Differs)?;
    let found = receipts(&demo.repository, wrong)?;
    let receipt = found.iter().find(|r| r.candidate == wrong);
    let receipt = receipt.ok_or("no receipt")?;
    let again = requalify(&mut demo.store, receipt, &all)?;
    println!(
        "the receipt, asked again with the same observations: {}, reproduced: {:?}",
        again.trial.verdict(),
        again.is_reproduced
    );
    demo.must(
        again.is_reproduced == Some(true),
        "the receipt is reproduced",
    );
    let longer = demo.panel(&demo.ticks, demo.ticks.len() as u64);
    let start_again = Instant::now();
    let again = requalify(&mut demo.store, receipt, &longer)?;
    demo.judged(
        "the receipt, asked again with the later observation",
        &again.trial,
        start_again.elapsed(),
    )?;
    let is_out = *again.trial.verdict() == Verdict::Rejected;
    demo.must(is_out, "the table is rejected after the later observation");
    demo.take_back("the table is taken back", wrong, Expect::Same)?;

    println!("\n6. The exact replacement, published and rolled back");
    let (what, edits, _) = &smalls[0];
    let before = demo.repository.head(MAIN)?;
    let refused = demo.publish(&format!("{what}, offered for publication"), edits, &longer)?;
    let unwritten = receipts(&demo.repository, refused.receipt.candidate)?;
    let is_kept = demo.repository.head(MAIN)? == before && unwritten.is_empty();
    demo.must(is_kept, "what is rejected publishes nothing");
    let done = demo.publish("fused, published", &fused, &longer)?;
    demo.must(
        *done.verdict() == Verdict::Accepted,
        "the fused block is accepted",
    );
    let exact = done.receipt.candidate;
    demo.follow("the session follows the fused block", exact, Expect::Same)?;
    let step = format!("another observation, {}", described(Some(LAST)));
    demo.observe(&step, &prompt(Some(LAST)), Expect::Same)?;
    let found = receipts(&demo.repository, exact)?;
    let receipt = found.iter().find(|r| r.candidate == exact);
    let longest = demo.panel(&demo.ticks, demo.ticks.len() as u64);
    let again = requalify(&mut demo.store, receipt.ok_or("no receipt")?, &longest)?;
    println!(
        "its receipt, asked again with that observation: {}",
        again.trial.verdict()
    );
    let is_still = *again.trial.verdict() == Verdict::Accepted;
    demo.must(is_still, "the fused block still passes");
    demo.take_back("rolled back to the original", exact, Expect::Same)?;
    let now = held(
        &demo.session,
        &Graph::open(&demo.store, demo.session.revision())?,
    )?;
    let (same, differs) = check::compare(&now[..kept.len()].to_vec(), &kept, &BTreeSet::new());
    println!(
        "against the rows kept in step 1: {}",
        demo.said((same, differs))
    );
    demo.must(differs.is_none(), "the original results are back");

    println!("\n7. Edits after publication");
    let (what, edits, _) = &smalls[1];
    later::wrong(&mut demo, &memorised, &all)?;
    later::close(&mut demo, what, edits, &seen, arguments.tolerance)?;
    later::exact(&mut demo, &fused, &all)?;

    println!("\n8. What is kept");
    let mut listed = BTreeSet::new();
    for about in [root, exact] {
        for receipt in receipts(&demo.repository, about)? {
            if listed.insert(receipt.candidate) {
                println!(
                    "receipt: {} -> {}, {}, {} edits, {} bytes of evidence",
                    short(receipt.original),
                    short(receipt.candidate),
                    receipt.verdict,
                    receipt.edits.len(),
                    receipt.before.len() + receipt.after.len()
                );
            }
        }
    }
    let head = demo.session.revision();
    let needed = |commits: &[_]| resources(&demo.store, commits.iter().copied(), region::needs);
    println!(
        "held elsewhere: the head needs {} tables or weights, the head and both published \
         replacements need {}",
        needed(&[head])?.len(),
        needed(&[wrong, exact, head])?.len()
    );
    println!(
        "\n{} in {:.1} s",
        match demo.is_right {
            true => "Everything went as expected",
            false => "FAILED: see UNEXPECTED above",
        },
        start.elapsed().as_secs_f64()
    );
    Ok(demo.is_right)
}
fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
