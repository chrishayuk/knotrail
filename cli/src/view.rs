//! A page that shows one graph and needs nothing else.
use crate::repository::Opened;
use knotrail_cli::{
    answer::{occurrence, summary, unreadable, usage},
    checked, hex, Result,
};
use serde_json::{json, Value};
use std::{fs::File, io::Write};

const PAGE: &str = include_str!("../ui/index.html");
/// Where the page has its data.
const DATA: &str = "__KNOTRAIL_DATA__";
/// Most occurrences that the page can show.
const OCCURRENCES: u64 = 512;
/// Most uses that the page can show.
const USES: u64 = 4096;

pub fn view(file: &str, at: &str, out: &str) -> Result<Value> {
    let opened = Opened::read(file)?;
    let graph = opened.at(at)?;
    let commit = graph.commit();
    let (occurrences, uses) = graph.counts().map_err(unreadable(commit))?;
    if !(1..=OCCURRENCES).contains(&occurrences) || uses > USES {
        return Err(format!(
            "the page shows 1 to {OCCURRENCES} occurrences and at most {USES} uses, \
             and commit {} has {occurrences} and {uses}",
            hex(commit)
        ));
    }
    let mut nodes = vec![];
    for node in graph.nodes().map_err(unreadable(commit))? {
        let row = graph.row(node.id).map_err(unreadable(commit))?;
        let mut shown = occurrence(&node);
        shown["edges"] = row.uses().iter().map(usage).collect();
        nodes.push(shown);
    }
    let found = summary(&graph)?;
    let data = json!({"commit": found["commit"], "parents": found["parents"], "nodes": nodes});
    // A text in the graph must not end the script that holds it.
    let data = data.to_string().replace('<', "\\u003c");
    let mut page = File::create_new(out).map_err(|e| format!("{out} cannot be written: {e}"))?;
    checked(page.write_all(PAGE.replace(DATA, &data).as_bytes()))?;
    checked(page.sync_all())?;
    Ok(found)
}
