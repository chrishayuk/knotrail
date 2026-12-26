//! An MCP server over standard input and output, one message per line.
//!
//! Experimental and unpublished. Requests are answered one after another.
#![forbid(unsafe_code)]
mod arguments;
mod graphs;
mod plan;
mod protocol;
mod report;
mod schema;
mod tools;

use graphs::Graphs;
use protocol::Server;
use std::{
    env,
    io::{self, BufRead, Read, Write},
    path::PathBuf,
    process::ExitCode,
};

const HELP: &str = "usage: knotrail-mcp DIR

Serves the graphs in DIR to an MCP client over standard input and output.
DIR must exist. Nothing outside it is read or written.";
/// Longest message accepted, so that a client cannot fill the memory.
const MAX_LINE: u64 = 4 << 20;

fn serve(root: PathBuf) -> io::Result<()> {
    let mut server = Server::new(Graphs::new(root));
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    loop {
        let mut line = vec![];
        let length = input
            .by_ref()
            .take(MAX_LINE + 1)
            .read_until(b'\n', &mut line)?;
        if length == 0 {
            return Ok(());
        }
        if length as u64 > MAX_LINE {
            // Its rest is not a message of its own.
            if line.last() != Some(&b'\n') {
                input.skip_until(b'\n')?;
            }
            writeln!(output, "{}", server.too_long(MAX_LINE))?;
            output.flush()?;
            continue;
        }
        if line.trim_ascii().is_empty() {
            continue;
        }
        if let Some(answer) = server.answer(&line) {
            // Serialised JSON has no line breaks of its own.
            writeln!(output, "{answer}")?;
            output.flush()?;
        }
    }
}
fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let root = match (args.next(), args.next()) {
        (Some(root), None) => PathBuf::from(root),
        _ => {
            eprintln!("{HELP}");
            return ExitCode::FAILURE;
        }
    };
    if !root.is_dir() {
        eprintln!("{HELP}");
        return ExitCode::FAILURE;
    }
    match serve(root) {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("{reason}");
            ExitCode::FAILURE
        }
    }
}
