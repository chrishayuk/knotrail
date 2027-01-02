# Applying the frozen TRUST transition policy to lexical evidence

This is a retrospective transfer diagnostic using the **public synthetic** investment study from QLM Lexical at 05dcb5f0. There are 160 scored worlds, 32 per family. No text, decisions from reserved panels or production graphs are included. The order within each family is the original ascending world ID. The same policy learned on the separate TRUST fixture is used without refitting.

## Method

The candidate is the lexical learned selector. The reference is either exact expected uniform choice in the same purchased rows or the historical shared-ending rule restricted to those rows. If that rule abstained on a requested row, the reference uses expected uniform there. These are the original study's matched-spend and post hoc equal-spend comparisons. The latter is a demanding diagnostic. Both comparisons require counterfactual measurements that would cost money to collect prospectively.

Each world supplies a new opportunity. The program consumes only a native ordered request, a permission mask allowing discovery and audit, and a one-unit audit price. On use or audit, the assessor supplies success if the **immediate** incremental bits are strictly positive and failure otherwise, including ties. Declines supply no outcome. The scorer alone sees terminal bits. Use earns the full terminal difference. Decline falls back to the reference. Audit also falls back and pays one bit of illustrative opportunity cost. This supplied price does not measure CPU, retraining, or the expense of obtaining a comparator. Neither sign nor terminal magnitude is available before choosing.

## Results

Net terminal bits over the matched uniform reference after the illustrative research fee follow. Probe uses the fitted gate and rechecks dormant knowledge after a wait. Immediate can recheck without waiting. The no-audit learner can resume use only if its internal transitions permit it.

| Ordered worlds | Always | Last sign | Learned without audit | Probe | Immediate |
|---|---:|---:|---:|---:|---:|
| Broad | 6959.65 | 651.05 | 6741.43 | 6741.43 | 6739.43 |
| Shift | −1001.14 | −6.72 | −26.52 | −43.43 | −84.73 |
| Rare | 168.76 | −5.74 | −9.87 | 28.12 | 20.79 |
| Uniform | −17.59 | 0.28 | −1.89 | −17.29 | −21.01 |
| Harmonic | 1.46 | −0.87 | −0.18 | 3.02 | −9.35 |
| Constructed return | 4342.59 | 651.05 | 1863.50 | 4257.78 | 4599.51 |
| Constructed alternation | 2658.43 | 278.48 | 234.92 | 356.95 | −248.84 |

Against historical shared endings the broad and shifted comparisons change sign. Always earns −641.63 and +226.01, while Probe earns −95.24 and −14.40. Immediate feedback can steer the learner away from a beneficial future. Probe made three uses and fourteen audits on Shift versus matched uniform. Last sign limited the shifted loss with a single use but failed to return after its first early disappointment on Broad.

Return splices 10 broad, 11 shifted and 11 broad worlds without repeating indices within the stream. Alternation switches families on every step. These are additional orderings of previously inspected evidence. They are neither independent replications nor a live lexical learning environment. A chosen action has no influence on the next world's offers. The worker stores requests, transition references, action, previous decision, observation if available, and charges as Core occurrences. The separate scorer file contains all possible measurements for independent checking.

## Replay

The input file pairs.json contains only per-world differences at the two horizons, indexed by family and ID. The first pair element is relative to matched uniform and the second is relative to shared endings. extract.py can reproduce it from the original synthetic evidence/results.jsonl.gz. The archive replay needs no external source. Run trust-transfer on a disposable copy of the TRUST graph with argument write, then run in a new process with check. Both outputs must match results.json and the reconstructed receipt pin.
