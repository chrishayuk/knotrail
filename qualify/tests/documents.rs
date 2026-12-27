//! Statements of the documents that can be checked against the files of this
//! repository. Each test names the sentence it holds true.
use std::{fs, path::Path};

fn text(path: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    fs::read_to_string(root.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}
/// Whether the public enum of this name in this file is `#[non_exhaustive]`.
fn is_open(path: &str, name: &str) -> bool {
    let text = text(path);
    let lines: Vec<&str> = text.lines().collect();
    let starts = |line: &str| {
        let rest = line.strip_prefix(&format!("pub enum {name}"));
        rest.is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
    };
    let at = lines.iter().position(|line| starts(line));
    let at = at.unwrap_or_else(|| panic!("no enum {name} in {path}"));
    let attributes = lines[..at].iter().rev().take_while(|l| l.starts_with("#["));
    attributes.into_iter().any(|l| *l == "#[non_exhaustive]")
}

/// The types that say why something failed or was refused.
const REASONS: [(&str, &str); 20] = [
    ("src/basic.rs", "Error"),
    ("src/journal.rs", "Failure"),
    ("src/chain.rs", "Broken"),
    ("src/compact.rs", "NotKept"),
    ("src/linked.rs", "Refused"),
    ("src/compute/refusal.rs", "Absent"),
    ("src/compute/refusal.rs", "Refusal"),
    ("src/compute/archive/mod.rs", "Unresumed"),
    ("src/compute/trace.rs", "Outcome"),
    ("src/ordered2/failure.rs", "Failure"),
    ("src/ordered2/merge.rs", "Conflict"),
    ("src/ordered2/analysis.rs", "Unordered"),
    ("src/substitution/fit.rs", "Misfit"),
    ("src/substitution/gap.rs", "Gap"),
    ("src/substitution/standing.rs", "Displaced"),
    ("src/substitution/trial.rs", "Refusal"),
    ("importers/contract/src/model.rs", "Defect"),
    ("importers/contract/src/executable.rs", "Unfit"),
    ("importers/contract/src/executable.rs", "Mismatch"),
    ("importers/vindex3/src/refusal.rs", "Refusal"),
];

/// Changelog, specification and API note: "the types that say why something
/// failed are `#[non_exhaustive]`", and "`Verdict` is not".
#[test]
fn the_types_that_say_why_something_failed_can_grow() {
    let closed: Vec<_> = REASONS.iter().filter(|(p, n)| !is_open(p, n)).collect();
    assert!(closed.is_empty(), "not #[non_exhaustive]: {closed:?}");
    assert!(!is_open("src/substitution/verdict.rs", "Verdict"));
}

/// Everything that a file takes from the engine, as `a::b::C`.
fn taken(path: &str) -> Vec<String> {
    let text = text(path);
    let mut found = vec![];
    for (at, _) in text.match_indices("knotrail::") {
        let before = text[..at].lines().last().unwrap_or("");
        if before.trim_start().starts_with("//") {
            continue;
        }
        let rest = &text[at + "knotrail::".len()..];
        let end = match rest.starts_with('{') {
            true => rest.find(';').unwrap(),
            false => rest
                .find(|c: char| !(c.is_alphanumeric() || c == ':' || c == '_'))
                .unwrap(),
        };
        flatten(
            "",
            &rest[..end].split_whitespace().collect::<String>(),
            &mut found,
        );
    }
    found.sort();
    found.dedup();
    found
}
/// `{a::B,c::{D,E},}` as `a::B`, `c::D` and `c::E`.
fn flatten(prefix: &str, tree: &str, found: &mut Vec<String>) {
    let Some(open) = tree.find('{') else {
        return found.push(format!("{prefix}{tree}"));
    };
    let (head, inner) = (&tree[..open], &tree[open + 1..tree.rfind('}').unwrap()]);
    let (mut depth, mut start) = (0, 0);
    for (at, c) in inner.char_indices().chain([(inner.len(), ',')]) {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            ',' if depth == 0 => {
                if at > start {
                    flatten(&format!("{prefix}{head}"), &inner[start..at], found);
                }
                start = at + 1;
            }
            _ => {}
        }
    }
}

/// Changelog: the random histories are checked "with an evaluator that takes
/// only the names of a few types from the engine".
#[test]
fn the_plain_evaluator_of_the_histories_takes_three_names() {
    let names = taken("qualify/tests/histories/plain.rs");
    assert_eq!(names, ["compute::Wait", "snapshot::Id", "snapshot::Pin"]);
}

/// `docs/bindings.md`: "a plain Python evaluation that shares nothing with
/// the engine".
#[test]
fn the_plain_python_evaluation_imports_nothing_of_the_engine() {
    let text = text("bindings/python/tests/plain.py");
    let imports = text.lines().map(str::trim_start);
    let imports = imports.filter(|l| l.starts_with("import ") || l.starts_with("from "));
    assert_eq!(imports.collect::<Vec<_>>(), ["import struct"]);
    for word in ["knotrail", "ctypes", "__import__", "importlib"] {
        assert!(!text.contains(word), "{word}");
    }
}

/// `docs/acceptance.md`: "Six of the nine points on the list are ticked".
#[test]
fn the_acceptance_page_counts_the_ticked_points() {
    const WORDS: [&str; 10] = [
        "None", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine",
    ];
    let page = text("docs/ordered2.md");
    let list = page.split("## Before this can replace ordered1").nth(1);
    let list = list.unwrap().split("\n## ").next().unwrap();
    let ticked = list.lines().filter(|l| l.starts_with("- [x] ")).count();
    let open = list.lines().filter(|l| l.starts_with("- [ ] ")).count();
    let said = format!(
        "{} of the {} points on the list are ticked",
        WORDS[ticked],
        WORDS[ticked + open].to_lowercase()
    );
    assert!(text("docs/acceptance.md").contains(&said), "{said}");
}
