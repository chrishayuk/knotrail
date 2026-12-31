# BENCH-017 and BENCH-018 · Acquiring a computational reference

A value can be right for the wrong reason. On the 480 flat cases, the position-only learner produced 360 correct values. It followed the intended use to the intended occurrence only 264 times. The learner allowed to consider both tags and positions recovered every identifiable rule in this small grammar.

Run [the binary](src/bin/selective.rs) from `experiments/learn` with the locked dependencies cached.

```sh
cargo +1.88.0 test --offline --locked --bin selective
cargo +1.88.0 run --offline --locked --bin selective > selective.json
```

Two separate Rust 1.88 runs produced identical JSON under protocol `selective/1`, SHA-256 `82765504c03fe47fd8bdd7902815e60fbc4e8bf981609370822c78544a7d9bae` including the final newline. No external models, data or services are needed.

## BENCH-017 · Which operand does a cue denote?

Each lesson shows four ordered pairs of tag and value, then one answer. Each answer occurs twice. The learner fits each cue independently by testing four fixed positions and four tags for agreement with every row. It publishes the sole surviving rule or abstains. Two binary contrasts over four rotations identify either a stable tag or a stable position. The four seeds rotate the hidden assignments. Cues 0 and 2 use tags, 1 and 3 use positions. The fit function receives only observations.

Cue 4 has one row with four consistent rules. Cue 5 has two incompatible answers to the very same input and no consistent rule. The selective learner abstains on both in all four histories. These refusal cases are tested separately and have no unique reference to score. The JSON preserves each set of surviving rules, including the empty set.

* **Slot only** minimizes training mismatches among fixed positions, breaking ties by slot order.
* **First match** binds the tag of the first matching operand on the first row.
* **Withheld** keeps the earlier executable for cue 6. It removes just that tag rule from the candidate set for cues 0–5. Cue 0 would have acquired the same reference. All 96 earlier cue-6 probes retain their original paths and values, while all 96 new cue-0 probes lose coverage. This is an explicit restriction on future acquisition. The experiment supplies no alternative way to derive the excluded rule.

Assessment uses Core ordered graphs. Four different input occurrences start with value 7. A six-state panel compares that revision, a change to 13 on the intended input, a swap of the targets of the selected and adjacent uses at equal values, then separate edits of the old and new sources after the swap. A sham swaps two unused targets after the original change. Swaps preserve the slots, use IDs and tags. Every state is reopened by commit through Learn. The independent oracle uses the hidden assignment and intervention schedule directly.

## BENCH-018 · Do the same rules work inside new structures?

All four models per seed freeze before any assessment graph is built. Training contains only flat arrays. In **nested** graphs a second selector chooses among four computations adding 1–4 to the first selector's answer. In **diamond** graphs two selectors consume the shared bank of offsets, then a join returns 32 times the left answer plus the right. The shared base is visited twice. The oracle checks the ordered sequence of all executed selector use IDs and destination IDs, including repeated visits. Numeric agreement and reference agreement receive separate scores.

Cells give **correct outputs / correct paths / answered**. Flat uses five cues including the earlier one. Both transfer panels use the four new identifiable cues. Each cue contributes four seeds × four rotations × six related revisions.

| Arm | Flat · 480 | Nested · 384 | Diamond · 384 |
|---|---:|---:|---:|
| Selective | 480 / 480 / 480 | 384 / 384 / 384 | 384 / 384 / 384 |
| Slot only | 360 / 264 / 480 | 160 / 96 / 384 | 96 / 96 / 384 |
| First match | 328 / 192 / 480 | 92 / 48 / 384 | 36 / 24 / 384 |
| Withheld | 384 / 384 / 384 | 192 / 192 / 192 | 96 / 96 / 96 |

Learn's public `qualify` compares each arm against selective in identical case order. Missing answers count as missing coverage. The receipt includes pins for ordered training inputs, graph revisions and raw observations. Selector calls count successful operand selections, including work before a later abstention. They exclude fitting, graph construction and other computation.

The experiment supplies the reference vocabulary, interpreter, operations and graph structure. It tests transfer of local bindings into new structures, without requiring a learner to invent those structures. The constructed labels are noiseless except for the explicit conflict. Related revisions share evidence and are unsuitable as independent statistical trials. The graphs remain in memory and the executable rules reside in the experimental consumer. This study makes no durability or speed claim.
