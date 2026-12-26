# knotrail-mcp

Gives a language model a graph that computes. The model names inputs and calculations, tells the graph what it learns, and corrects it later. The graph works out what follows, says what is still missing, and keeps everything on disk between conversations.

**An experiment, not published.** Tools and stored graphs can change without notice.

## Run it

```sh
cargo build --release -p knotrail-mcp
mkdir graphs
target/release/knotrail-mcp graphs
```

The server speaks MCP over standard input and output. A client starts it with the directory as its only argument, usually from a configuration like this:

```json
{"mcpServers": {"knotrail": {"command": "/path/to/knotrail-mcp", "args": ["/path/to/graphs"]}}}
```

It serves the MCP versions 2026-07-28, 2025-11-25 and 2025-06-18. It has no network access and only uses the directory given.

## Tools

| Tool | Use |
|---|---|
| `graph_create` | Name inputs and calculations |
| `graph_observe` | Record what was learned as a new tick |
| `graph_status` | Every value, or what it waits for |
| `graph_explain` | One result with all that it rests on |
| `graph_correct`, `graph_withdraw` | Change or take back something from an earlier tick |
| `graph_try` | What other calculations would have given. Saves nothing |
| `graph_revise` | Use those calculations from now on, and for the past |
| `graph_check` | Compare with a calculation from nothing |

An operation is an `input`, a `sum`, a `product`, an `at_least` that counts votes, or a `fingerprint` of the history behind its values. The [command line](../docs/cli.md) uses the same graphs, so `knotrail live status graphs/trip` shows what a model did.

## Example

A trip costs three tickets and a hotel, and is booked once two of three people agree.

1. Prices arrive and Ada agrees. The cost is 550. The booking waits for Ben and Cleo.
2. The server stops. In a new one Ben agrees, and the booking is 550.
3. The hotel price was wrong from the start. After `graph_correct` the booking is 600. The agreement is not worked out again.
4. Ada withdraws. The booking waits for her or Cleo.

[The test](tests/session.rs) does this with real processes.

## Limits

- Values are numbers. There is no text, no search and no solver for constraints.
- Calls run one after another, and one that has begun cannot be cancelled. Each may take up to about a million operations.
- One call at a time can use a graph. Another waits up to five seconds.
- Nothing here has been measured with a language model yet.
