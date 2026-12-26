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
| `graph_restore` | Undo a correction or a withdrawal |
| `graph_suppose` | What other evidence would change. Saves nothing |
| `graph_try` | What other calculations would have given. Saves nothing |
| `graph_revise` | Use those calculations from now on, and for the past |
| `graph_check` | Compare with a calculation from nothing |

An operation is an `input`, a `sum`, a `product`, an `at_least` that counts votes, a `none` or a `fingerprint` of the history behind its values. `none` is 1 while nothing it reads is known to be other than zero, so a conclusion can rest on nobody having said something. It has to name what could be said, because it does not notice an input that is added later without a link to it. The [command line](../docs/cli.md) uses the same graphs, so `knotrail live status graphs/trip` shows what a model did.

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
- The small local models measured below did not get better with these tools.

## With a real model

`qualify/` gives a model that runs in [Ollama](https://ollama.com) a detective puzzle in six stages, once with the tools and once alone. It needs Python and nothing else, and talks only to `localhost`.

```sh
cd mcp/qualify
python3 run.py ../../target/release/knotrail-mcp /tmp/logs --check
python3 run.py ../../target/release/knotrail-mcp /tmp/logs --models gpt-oss:20b,granite4.1:3b --seeds 1,2,3,4,5
```

A suspect is accused with a motive, two of three witnesses and no alibi that stands. An alibi falls if whoever gives it is accused. The stages are the facts, what is missing, news, a correction with a retraction, a what-if, and the way back. `puzzle.py` works out the answers without the server. `--check` plays with a script instead of a model, and the server gave the expected answers on 60 puzzles.

A stage counts only if the whole answer is right. Five puzzles, temperature 0, `gpt-oss` with low thinking effort, on a shared M3 Max:

| Model | With | Facts | Missing | News | Correction | What-if | Back | All | Calls | Failed | Tokens in | Tokens out | Seconds |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| gpt-oss:20b | nothing | 1 | 2 | 3 | 1 | 3 | 3 | **13/30** | | | 22,526 | 10,510 | 356 |
| gpt-oss:20b | tools | 2 | 2 | 0 | 1 | 2 | 1 | **8/30** | 21 | 9 | 169,709 | 17,008 | 652 |
| granite4.1:3b | nothing | 1 | 0 | 0 | 1 | 0 | 1 | **3/30** | | | 20,789 | 822 | 33 |
| granite4.1:3b | tools | 0 | 0 | 0 | 1 | 1 | 1 | **3/30** | 78 | 70 | 513,337 | 12,334 | 429 |

**The tools did not help.** `gpt-oss` did worse with them, and `granite` no better at far more cost.

- `gpt-oss` called a tool in only 12 of 30 stages, although it was told to always use them. It got 2 of those 12 right.
- The graphs it wrote were often wrong: a rule left out, or 0 entered for something unknown. The server computes a wrong graph faithfully.
- It asked for an operation called `and` twice. There is only `at_least` with as many as there are reads.
- After a what-if it asked for the status of a tick that existed only in the what-if.
- `granite` rarely got a graph created at all and repeated the same refused call.

The tools, their descriptions and the instructions to the model were changed after trial runs on two other puzzles, 1001 and 1002. The puzzles and the scoring were not. Nothing was changed after the five counted here.

Not shown: whether a larger model gains anything, whether it would with a graph that somebody else wrote, and whether five puzzles are enough to tell 13 from 8. The model `gemma3:4b` cannot call tools.
