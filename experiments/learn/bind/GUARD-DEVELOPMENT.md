# INVENT-BIND-017–032 · development of the guard

Run on 2 January 2027 on one arm64 Mac, after [the protocol](GUARD-PROTOCOL.md) was frozen at `a2a53315`. This is step 2 of its order of work: the guard on the development conditions only, with the seeds of [the first run](RESULTS.md). No verdict family existed when this was written.

**Every prediction held on the first build, and the guard was not changed.** It was formatted once afterwards, with equal results. The run was repeated with equal results.

## What was built

[A program of its own](../derive/src/bin/bind_guard.rs) beside the binder, which is not changed: its binary has the hash it had before. The guard works on a fork of one of the binder's models. It finds the frames from the teaching that the model holds, keeps them on a branch of their own, and on each read finds them again and compares. On an audit it asks the binder and refuses an answer where the frame of a rule that applies does not hold.

One thing the protocol left open was settled while building, before any result: a companion is a recurring token that is **exactly once** in every teaching episode with the anchor, and if those episodes do not agree on order and gaps the rule has no frame and does not answer. Neither case occurs in these fixtures.

| Frozen | |
|---|---|
| Guard, `bind_guard` | `762dc0a22987c6a8ff4c99ea9d509f031032cf12f65704b26545d5ccd4318c71` |
| Binder, `bind`, unchanged | `f4c0cddf9011853942d07c5049d53f22e77dedb70cc614f73764449415b38243` |
| Source | The commit that adds this file |

Run with `WORK` set to a folder that holds the first stage's models and `GUARD` to the binary: `python3 guard.py`. It writes [the results](results/guard.json) and ends with an error if a prediction fails.

## The frames it found

| Rule's anchor | Frame, with the number of values in each gap |
|---|---|
| `gave` | `gave` 1 `the` |
| `received`, `from` | `received` 0 `the` 1 `from` |
| `was`, `given`, `by` | `the` 1 `was` 0 `given` 0 `to` 1 `by` |
| `handed`, `over` | `handed` 0 `the` 1 `over` 0 `to` |
| Arithmetic: `gave`, `received` | The anchor alone. No frame |

All eight word rules have a frame. Both arithmetic rules have none. With the passive withheld from teaching, the rule on `to` gets the frame `handed` 0 `the` 1 `over` 0 `to`.

## Words

256 held episodes and 6,400 answers in each condition, 64 and 1,600 where a construction was withheld.

| Condition | Unguarded: exact episodes | Unguarded: wrong answers | Guarded: exact episodes | Guarded: wrong answers | Guarded: answers abstained | Predicted |
|---|---:|---:|---:|---:|---:|---|
| As taught, with values never seen | 256 | 0 | 256 | 0 | 0 | Held |
| No padding | 256 | 0 | 256 | 0 | 0 | Held |
| Long insertions | 256 | 0 | 256 | 0 | 0 | Held |
| Decoys | 256 | 0 | 256 | 0 | 0 | Held |
| Labels reversed and retaught | 256 | 0 | 256 | 0 | 0 | Held |
| New alias for the verb | 0 | 192 | 0 | **0** | 6,400 | Held |
| Other word order | 0 | 256 | 0 | **0** | 6,400 | Held |
| New token before each value | 0 | 512 | 0 | **0** | 6,400 | Held |
| Withheld passive | 0 | 128 | 0 | **0** | 1,600 | Held |
| One stray token | 73 | 234 | 64 | **82** | 3,150 | Held: fewer, not none |
| Three stray tokens | 7 | 410 | 7 | 61 | 5,075 | None made |
| Labels reversed, not retaught | 0 | 512 | 0 | 512 | 0 | Held: unchanged |
| Anchor said twice | 0 | 0 | 0 | 0 | 6,400 | Held |
| Spliced prefix | 0 | 0 | 0 | 0 | 6,400 | Held |
| Withheld, the other three | 0 | 0 | 0 | 0 | 1,600 each | None made |

On the five conditions where the binder is right, the guarded answers are the unguarded ones, answer for answer.

## Arithmetic, withdrawn

Every condition: 128 answers, all abstained, none wrong. That removes the 128, 70, 108 and 128 wrong answers of the new-token, stray-token and reversed conditions, and equally the 128 exact episodes of each condition it answers today. It counts towards nothing.

## What the development run shows beyond the predictions

- **One stray token leaves 82 of 234 wrong answers, 35%.** They are in open gaps, as declared. A verdict family of random insertions will look like this unless its outer-edge cases are counted apart, so the rule of a tenth is likely to fire there. That is reported now and the guard is not changed for it.
- **The guard also refuses answers that were right.** With one stray token the right answers fall from 6,078 to 3,168 and the exact episodes from 73 to 64: a token in a gap the rule does not read still breaks the frame. With the spliced prefix the binder gave 4,032 right answers, all of them zero, and the guard gives none. The development prediction there was only "abstains".
- Nothing here is a verdict. These are the conditions the guard was designed against.
