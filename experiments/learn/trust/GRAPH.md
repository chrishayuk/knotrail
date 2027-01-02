# Native trust graph contract

The workspace uses public Core 0.10.2 ordered2 and Repository. There is no parallel trust database. Rust implements the producer, the transition interpreter and the synthetic evaluator. The authoritative fitted values, permissions, assignments and observations are native records and ordered edges. The JSON report can be deleted and reproduced from a trusted repository and interpreter.

## Four revisions

1. The foundation contains Terms, Acquired definitions, two initial qualification requests per definition, executable functions and compositions, calibration inputs and assessments, Confidence states with ordered transitions, and rule specifications.
2. Fitting reads only the foundation. Estimate occurrences carry role, support, wins and total utility and link to contributing requests. A Gate links to its estimate, state and rule. Its accept bit and maximum audit fee are authoritative. Each fitted Policy links to distinct initial execution and discovery gates. A native gate edit changes the decision. Replaying the unmodified fit against an altered fitted revision would fail.
3. Challenge adds ordered Episodes and Requests. Each request has an explicit fee and a three-bit permission mask. Bit 0 permits direct execution, bit 1 permits admission as a discovery input, bit 2 permits a separate assessment. A signed receipt may update only the role which used or audited the computation. The assessment row is for the producer and scorer. The public policy interpreter never reads it.
4. The primary branch trust adds History and Turn rows. Each Turn links to the exact request, input gates, resulting gates and any executable or candidate actually used. Every observed role transition is represented in order, including idle positions and unsuccessful or invisible observations. The suppressed branch forks from the challenge, changes one assessment's visibility and records a second run. The cold reader reproduces both commit pins. Original acquisitions stay attached to their initial identities.

The operator vocabulary consists of XOR, a symbol table, a quadratic map and modular composition. Operations are interpreted from graph records. The study supplies the meaning of those operators and the learning algorithm in Rust. Core supplies immutable revisions, identities, ordered relations, persistence and integrity checks. This is an ordered2 interpreter study, with no claim that arbitrary consumer evaluators can execute the same operations.

## Public experimental reader

Use the local `learn-trust` library with a verified `Graph`. The caller pins the trusted repository and resolves approved Policy, Episode and History IDs. A cursor contains a pin, an ordered position, a role and the current gate reference. It can be reconstructed from the graph. No cached permissions or learned parameters are required.

- `start(g, policy, role, episode)` enters a policy for a single ordered history. Slots 0 and 1 of Policy point to Execution and Discovery. Slot 0 of Episode is its Acquisition. Remaining slots are Request uses.
- `decide(g, &cursor, request)` accepts only the next ordered request on that pin. It reads permit and fee, but no payload or answer. A choice is Use, Audit or Decline. Audit is isolated from domain activation. A declined request is not a free probe.
- `advance(g, &decision, observation)` follows one outgoing Gate edge in order Idle, Missing, Bad, Good. Decline permits only Idle. Other choices require Missing, Failure or Success. The consumer must supply truthful feedback.
- `resume(g, history, role, completed)` checks the recorded prefix against its graph transitions before returning the next cursor. Justification of outcome labels remains the producer's obligation. The demonstration replay additionally repeats the model evaluation.

The reader checks pin consistency and ordered requests. It cannot know whether the caller deliberately opened an obsolete or unauthorized branch. It is a research reader, not an access-control boundary or a production format commitment. A consumer should verify the authorized current head, reject stale grants and record outcomes through its graph producer. Merely calling the stateless reader does not persist a new event.

### Example

After building a database with replay.sh, the separate client below restores 12 decisions for the first temporary reversal under Probe. It uses no application outcome code. It returns two isolated assessments costing one each at request 8048.

```sh
cargo run --release --offline --locked --example consumer -- /tmp/trust-research.db "$(cat results/head.txt)" 12242 12
```

## Report fields

Roles are ordered execution then discovery. Pairs are neither, execution only, discovery only, both. Correct counts use independent scoring, including hidden outcomes. Visible children also require a returned receipt. Gross losses include paid fees. Work counts calls to a complete executable or composition, including rejected search attempts. A fitted composition uses one to three example calls and then three qualification calls. Scores are joint per episode in the ordering field.

Fit rows contain role, bits, age, support, observed successes, utility and grant. The low bit is the most recent observed sign. Sample rows contain request, actions for both roles, signals for both roles and gate IDs before and after. Actions are 0 decline, 1 use, 2 audit. Signals are 0 idle, 1 missing, 2 failure, 3 success. Reversal delays count decisions after each switch. Null means no matching action before the phase ended. Fork suffixes give both actions and their two net utilities.
