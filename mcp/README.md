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

An operation is an `input`, a `sum`, a `product`, an `and`, an `or`, an `at_least` that counts votes, a `none` or a `fingerprint` of the history behind its values. `none` is 1 while nothing it reads is known to be other than zero, so a conclusion can rest on nobody having said something. It has to name what could be said, because it does not notice an input that is added later without a link to it. The [command line](../docs/cli.md) uses the same graphs, so `knotrail live status graphs/trip` shows what a model did.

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
- A graph holds up to 32,768 results, counted as ticks times operations, because every call reads all of them again. After that `graph_observe` is refused, and corrections still work. A plan has up to 4,096 operations, so such a graph takes 8 ticks, and one of 10 operations takes 3,276.
- The directory holds up to 256 graphs. Nothing deletes one.
- A message of more than 4 MiB is answered with an error and not read.
- Only `sum` and `product` take a weight on what they read. Elsewhere a weight is refused, not ignored.
- One call at a time can use a graph. Another waits up to five seconds.
- The small local models measured below did not get better with these tools, nor with a graph that was written for them.

## With a real model

`qualify/` gives a model that runs in [Ollama](https://ollama.com) a detective puzzle in six stages, alone, with the tools, or with a graph that is there already. It needs Python and nothing else, and talks only to `localhost`.

```sh
cd mcp/qualify
python3 run.py ../../target/release/knotrail-mcp /tmp/logs --check
python3 run.py ../../target/release/knotrail-mcp /tmp/logs --models gpt-oss:20b,granite4.1:3b --seeds 1,2,3,4,5
```

A suspect is accused with a motive, two of three witnesses and no alibi that stands. An alibi falls if whoever gives it is accused. The stages are the facts, what is missing, news, a correction with a retraction, a what-if, and the way back. `puzzle.py` works out the answers without the server. `--check` plays with a script instead of a model, and the server gave the expected answers on 60 puzzles.

A stage counts only if the whole answer is right. Each round is five puzzles at temperature 0, `gpt-oss` with low thinking effort, on a shared M3 Max. Between the rounds the server got the operations `and` and `or`, and a what-if no longer reports a number of ticks. Its description of operations changed to say so. The puzzles, the scoring and the instructions of the harness stayed the same.

| Round | Model | With | Facts | Missing | News | Correction | What-if | Back | All | Calls | Failed | Tokens in | Tokens out | Seconds |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Before | gpt-oss:20b | nothing | 1 | 2 | 3 | 1 | 3 | 3 | **13/30** | | | 22,526 | 10,510 | 356 |
| Before | gpt-oss:20b | tools | 2 | 2 | 0 | 1 | 2 | 1 | **8/30** | 21 | 9 | 169,709 | 17,008 | 652 |
| Before | granite4.1:3b | nothing | 1 | 0 | 0 | 1 | 0 | 1 | **3/30** | | | 20,789 | 822 | 33 |
| Before | granite4.1:3b | tools | 0 | 0 | 0 | 1 | 1 | 1 | **3/30** | 78 | 70 | 513,337 | 12,334 | 429 |
| After | gpt-oss:20b | nothing | 1 | 2 | 3 | 1 | 3 | 3 | **13/30** | | | 22,526 | 10,510 | 351 |
| After | gpt-oss:20b | tools | 0 | 1 | 1 | 1 | 2 | 1 | **6/30** | 34 | 9 | 320,486 | 12,205 | 466 |

**These small models were not helped.** In both rounds `gpt-oss` did worse with the tools than without, and the changes to the server did not turn that around: 8 became 6. `granite` was no better with them, at far more cost, and was not measured again. Without tools `gpt-oss` gave the same answers word for word in both rounds, so the second one adds nothing to the 13.

What went wrong with `gpt-oss`:

- It called a tool in only 12 of 30 stages before and 15 after, although it was told to always use them. It got 2 and 1 of those right.
- The graphs it wrote were often wrong: a rule left out or turned round, or 0 entered for something unknown. The server computes a wrong graph faithfully.
- Before, it asked twice for an operation called `and` that was not there. After, it used `and`, but around the same mistakes.
- It still asked for a tick that existed only in a what-if, also without the number of ticks in the report.
- It withdrew observations at the wrong tick and was refused.

`granite` rarely got a graph created at all and repeated the same refused call.

The tools, their descriptions and the instructions to the model were changed after trial runs on two other puzzles, 1001 and 1002. The changes between the rounds came from what went wrong on the five puzzles counted here, so the second round is not an independent test of them.

Not shown: whether a larger model gains anything, how `gpt-oss` does with more thinking, and whether five puzzles are enough to tell 8 from 6 or 13. The model `gemma3:4b` cannot call tools.

### Writing a graph or using one

Written before the run and not changed after it began.

**Question.** Does `gpt-oss:20b` fail because it writes wrong graphs, or because it does not use a right one?

**Runs.** Puzzles 11 to 15, which no model has seen and which nobody looked at. Only the script of `--check` played them. Each puzzle once per mode, with the settings, rounds and scoring from above:

| Mode | The model gets |
|---|---|
| `alone` | No tools |
| `tools` | All tools, and writes the graph itself |
| `given` | A graph with the rules and no evidence, its name and what each node means, and only the tools to observe, correct, withdraw, restore, suppose and read |

The graph is the one that the script uses. It solves all 60 puzzles when it is told the right things. The words for the model are in `WITH_GRAPH` in [run.py](qualify/run.py) and `MEANING` in [reference.py](qualify/reference.py). That the harness runs was tried once with `granite4.1:3b` on puzzle 1001. Nothing was changed after that.

**Measured.** First, the stages that are right as a whole, `given` against `alone`. Second, for `given`, whether the graph itself holds the right verdicts after the facts, the news, the correction and the way back. That tells evidence entered wrongly from a right graph read wrongly.

**Order.** All puzzles in `alone` and `given` first, then `tools` for as long as there is time. Unfinished puzzles do not count, and what is missing is said here.

**What it cannot show.** Five puzzles only show a large difference. The person who gave the graph also made the puzzles, so it fits them as well as a graph can.

**Result.** `tools` ran out of time in puzzle 15, which therefore does not count for it. The lower rows compare all three on the four puzzles that it finished.

| Puzzles | Mode | Facts | Missing | News | Correction | What-if | Back | All | Calls | Failed | Tokens in | Tokens out | Seconds |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 11–15 | `alone` | 1 | 4 | 1 | 1 | 1 | 1 | **9/30** |  |  | 22,858 | 11,504 | 384 |
| 11–15 | `given` | 2 | 2 | 3 | 0 | 1 | 1 | **9/30** | 45 | 3 | 286,781 | 8,084 | 354 |
| 11–14 | `alone` | 1 | 4 | 1 | 0 | 0 | 1 | **7/24** |  |  | 18,275 | 9,683 | 322 |
| 11–14 | `given` | 1 | 2 | 2 | 0 | 1 | 1 | **7/24** | 33 | 3 | 207,900 | 6,974 | 296 |
| 11–14 | `tools` | 0 | 3 | 1 | 0 | 1 | 0 | **5/24** | 34 | 8 | 291,732 | 11,949 | 476 |

**A graph that is there already did not help either.** `given` got 9 of 30 stages right, the same as `alone`. Writing the graph is not the only thing that fails.

The graph held the right verdicts after 6 of the 20 stages where that was looked at: 2 of 5 after the facts, 3 after the news, none after the correction, 1 after the way back. In 2 of those 6 the answer was wrong all the same. In 2 of the other 14 it was right.

What follows was worked out from the logs after the run, not planned:

- With the facts the model entered all 68 that were stated, each correctly. In four of the five puzzles it also entered 0 for things nobody had said, 12 in all. The server's instructions and the tool to observe both say not to. Such a 0 turns an open verdict into a no.
- It corrected or withdrew things at a tick where they had not been observed, or put 0 where something had become unknown.

So the model mostly fails at telling the graph what is unknown. Whether a tool that asks for that outright would help has not been tried.
