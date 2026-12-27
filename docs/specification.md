# Knotrail specification

**Draft. This document promises nothing until v1.0 is released.** It says what v1.0 could promise, and how much of that is shown today. It describes v0.8, which is not released and not all merged yet. Until v1.0, [what you can count on](adopting.md#replace-your-own-graph-structures) and the [changelog](../CHANGELOG.md) apply.

Every rule here was found in the code or in a test. The [conformance table](#13-conformance) names the evidence for each promise and says where there is none.
## 1. What Knotrail is

Knotrail is an embedded library in Rust that keeps computational graphs. It works offline. It keeps every revision of a graph, runs the operations that a consumer supplies, and runs again only what a change can reach.

- An **occurrence** is a node. A **use** is an ordered connection from the occurrence that reads to the one that is read.
- A **commit** is one published revision of a graph. A **session** runs operations over one graph and keeps their results. An **evolution** is a session whose operations edit the graph.
- A **consumer** is the application that supplies operations and decides what values mean.

What it is not, and will not become by v1.0:

| Not included | Where it belongs |
|---|---|
| A server, or running one graph on several machines | An application on top of the library |
| Tensor kernels | The consumer's `Operations` |
| Model formats | Importers in [crates of their own](importing.md) |
| Learning rules | The consumer's `Evolve` |
| Proof of who wrote a file | The consumer keeps trusted pins elsewhere |

## 2. Public API boundary

This is the proposal for v1.0. Today the visitor and the ordered1 profile with its journal are supported. For everything else see [what you can count on](adopting.md#replace-your-own-graph-structures).

| Part | Proposal for v1.0 |
|---|---|
| `Id`, `Pin`, `Error`, `pin`, `visit`, `ScoredRow` | Inside the promise |
| `snapshot`, `journal` | Inside, for the ordered1 format |
| `ordered2`: `commit`, `merge`, `revert`, `diff`, `audit`, `verify_history`, `compact`, `import`, `export`, `Migration`, `Graph`, `Store`, `Repository` and the types they name | Inside, once the [open points](ordered2.md#before-this-can-replace-ordered1) are closed. The name can still change |
| `compute`: `Session`, `Evolution`, their probes, `Archive`, `Options`, `Budget`, `Operations`, `Evolve`, `Codec`, `Refusal` and the types they name | Inside, once a consumer runs on it |
| `undo`, `rows`, `chain` | Inside |
| `linked`, `attributes`, `identity`, `acyclic`, `compact`, `names`, `postings`, `walk` | Inside, one by one, when each is [settled](adopting.md#replace-your-own-graph-structures) |
| `substitution` | Stays experimental. It is outside the [v0.8 promise](api-0.8.md#everything-around-them) too |
| `query`, `cypher`, `ordered2::analysis` | Not decided |
| `outgoing`, `incident`, `holders` | Become private, after QLM uses `linked` and `attributes` |
| Importers, `knotrail-qualify` and Workbench | Outside |

The features are `snapshot`, `query`, `sqlite`, `ordered2` and `compute`. None is on by default, and without any the library has no dependencies.

Never promised: times, memory use, the figures of physical work, the text of messages, and the output of `Debug`.

## 3. Identity and ordering

### Names

| Name | What it means |
|---|---|
| `Id` | A positive 64-bit number that the consumer chooses. It names one occurrence, or one use, within a graph. It means nothing in another graph |
| `Pin` | A SHA-256 digest that names exact content. It shows damage. It does not show who wrote something |
| `Handle` | A number for a node of an in-memory structure. It is never given again within one `Identities`, also after the node is gone |
| Commit | The pin of a revision with its parents, its graph and its changes |
| State | The pin of a graph alone, whatever its history |
| Slot | The position of a use in the row of its owner. It moves when a use is inserted or removed before it |

- **Equal graphs have equal states and can have different commits.** Going back to an earlier graph gives a new commit. An equal state is not permission to use a result that was obtained under another commit.
- **Refer to a use by its id, never by its slot.** Uses that are equal in everything but their id stay separate.
- A use keeps its owner. Its target, weight, port and record can change under the same id. An id that is used in the parent graph is refused for a new use.
- A commit has at most 16 parents, all different. Changes are relative to the first.
- An unknown occurrence is an error. An occurrence without uses has an empty row. The two are never confused.

### Orders

| What | Order |
|---|---|
| Occurrences of a graph | Ascending id |
| Uses of an occurrence | Slot |
| Readers of an occurrence | Owner, then use id |
| Occurrences found under a topic | Ascending id |
| `visit` | Starts as given, then slots. Each second hop follows directly after its first |
| Edits that operations propose at one tick | Ascending id of the operation. A later edit of the same thing stands |
| Refusals of one pass | Tick, then id |

Nothing is sorted by weight, and equal uses are never merged. The formats do not store the order in which uses arrived.

## 4. Execution semantics

**Ticks.** Each `observe` makes one tick. A value observed belongs to that tick only. A use has a delay, which says how many ticks back it reads. A read before the first tick, or before the target existed, gives `BeforeStart`. A cycle of uses without a delay is refused.

**What a result depends on.** A result depends on:

- the version of the operations, and the method of this one if it names one
- its own declaration, and the declarations of its uses in order
- what each use reads, or why it reads nothing
- the value observed for it at this tick
- the topics that it watches, and what is found there

Their digest is the **cause** of the result. If a result was replaced, the replacement decides its cause.

**Cause and provenance.** A use depends on the history of its target or on its value alone, as the consumer declares. The cause follows that declaration. The **provenance** always covers the whole history. So a result can keep its cause while its provenance changes.

**Evidence** is what was supplied from outside: observations, replacements and withdrawals. A withdrawal hides an observation and does not delete it.

**Pending.** An operation can wait for an observation, a use, a change of its declaration or a topic. Waiting is a result with a cause, not an error. What an operation says it waits for only explains the wait. It is asked again whenever something it could read has changed.

**The central rule. Equal current outputs never establish equivalent future computation.** An edit that changes no value today can change a later one. Results are therefore reused only if their cause is the same, or if the operation did not look at what changed. The engine never reuses one because an output looks equal, except where the consumer declared that a use depends on the value alone.

**Learning.** Edits proposed at a tick hold from the next tick on. All edits of a tick form one commit. If the past is changed, later graphs are derived again.

**Determinism.** The same graph, evidence and operations give the same results, causes and learned commits. The number of workers, the schedule, what is cached, evaluation on demand and restarts change none of them. This holds only if the consumer keeps to its part:

- Each method is a function of its arguments and of what `version` names.
- `identity` covers every bit that any reader could use, hidden state included.
- A use depends on the value alone only if that is true.

`check` runs operations again and reports results that differ. It can show that a declaration is wrong. It cannot prove that all are right.

## 5. Numerical contract

- Weights and numeric properties are IEEE 754 binary64. Infinities and NaN are refused.
- Signed zero is kept, bit for bit. Two graphs that differ only in the sign of a zero are different graphs.
- **The engine does arithmetic on weights in one place.** `visit` gives a second hop the weight `(factor * a) * b`, in that order. It adds nothing up.
- `compute` never interprets a value. Every number in a result comes from the consumer.
- The operations of the command line tool, such as sums and products, belong to that tool.

**An accelerated operation** must declare, through `Operations::method`, whatever can change its last bits: the kernel, the memory layout, the precision and the batch size. A result is reused only under the method that made it. What the method does not name, `version` must. If two methods agree only within a tolerance, they are different methods.

## 6. Refusals

**A refused call changes no result, no cause, no evidence and no graph.** The same call can be made again. This also holds if the consumer's code panics.

| Refusal of `compute` | Meaning |
|---|---|
| `Graph` | The graph cannot be read, or an edit does not apply |
| `OtherGraph` | The session follows another graph |
| `Absent` | There is no such tick, occurrence or observation, or the result was released |
| `Stranded` | The new graph lacks an occurrence that was given a value |
| `Foreign` | An operation selected, or waits for, something that it does not have |
| `Cycle` | Uses without a delay form a cycle |
| `Limit` | A pass would examine more operations than the options allow |
| `Budget` | The call would need more than its budget, with the measure and the resource |
| `Stopped` | The caller stopped the call |
| `Operation` | An operation refused, with its id, the tick and its reason |

The errors of every layer are `Unsupported`, `Stale`, `Invalid`, `Missing`, `Limit` and `Syntax`. A `Failure` of a store adds those of files and of the database. `Unresumed` tells a damaged archive from a refusal. The message of an error includes its cause.

**Which refusal is reported.** The first in the order of places, with any number of workers. There are two exceptions. `Schedule::OneByOne` can meet another one first. With several workers, a panic behind a refusal can come through in its place.

**What may still have happened:**

- Operations ran, and `spent` says what was charged.
- Results that were finished may stay in memory, within `Options::remembered`. They only make a later call cheaper.
- An evolution can leave commits in the store in memory. No branch names them.
- A saved result that was found damaged is counted, and the next save replaces it.
- A publication or compaction that ends early can leave a file that no repository names. `unreferenced` lists such files.

## 7. Resource accounting

A budget holds for one call, with everything that the call wakes. The first call includes creating or resuming the session.

| Measure | Counts | Depends on caches |
|---|---|---|
| Logical | Every result that is established, whether it ran or was found | No |
| Physical | What was done on this machine | Yes |

Both count operations, reads, the cost that the consumer declares, bytes of results, and proposed edits.

| What | When it is charged |
|---|---|
| Operations and cost | Before a group of operations runs, for the whole group |
| Reads | Before looking |
| Bytes | After the run, and before the result is kept |
| Edits | When an editor has a result |

- **A logical bound refuses the same calls whatever is cached,** and with any number of workers.
- `Options::operations` bounds each pass and not the whole call.
- A bound on logical work turns stopping early off for that call.
- The caller can also stop a call. The engine asks before each step, and a running operation can ask too.

**Not covered:** memory, time, work inside the consumer's code beyond the cost it declares, and saving. `Archive::with_most_written` bounds a save. The size of a commit is known before it is published.

## 8. Storage

| Format | Where it is specified | Holds |
|---|---|---|
| ordered1, with the magic `QLMCSR01` | [Storage format](storage-format.md) | One whole graph for each revision, in one line of history |
| ordered2, with the magic `KTSEG003` | [Byte specification](ordered2-format.md) | Commits that share what did not change, with branches and merges |
| Repository, archive and journal files | The code only | SQLite tables around these bytes and around saved sessions |

**What is canonical.** In ordered2 the four maps of a graph have exactly one form, so equal graphs have equal states. A segment that `compact` writes is a function of the commits it is given. The layout of an SQLite file is not canonical, and equal repositories can differ in their bytes.

**Verification.** There are several levels, and each says something different:

| Check | Shows |
|---|---|
| `Snapshot::open` with a pin | An ordered1 graph is complete, valid and the one expected |
| `Verify::Now` | Every object of a segment has its digest |
| `Verify::OnRead`, `mount` | An object has its digest when it is first read. Damage elsewhere is not noticed |
| `audit` | The indexes and references of one ordered2 graph are right |
| `verify_history` | Every commit back to the first follows from its changes |
| `Journal::audit` | The whole chain of ordered1 revisions is there |

No check shows who wrote the bytes, or that a repository was not replaced by an older copy. For that, compare with a pin that is kept elsewhere.

## 9. Persistence and recovery

**A publication is acknowledged when `publish` returns.** The commit, its notes and the new head go into one transaction, also for a packed commit. It succeeds only if the branch is still at the first parent. Otherwise it is refused as `Stale`. A pack is written, flushed and renamed before the repository names it.

**A save is acknowledged when `save` returns.** Each save is one transaction. Evidence is kept in full. Results are a cache with a limit, so losing one costs time and never changes an answer.

| Written by | A stopped process | A power loss |
|---|---|---|
| `Repository` with `Durability::System` | Survives | On macOS it can be lost. Elsewhere it is like `Device` |
| `Repository` with `Durability::Device` | Survives | The device is asked to empty its cache. **Not tested** |
| `Archive` | Survives | Flushed like `Device`. **Not tested** |
| `Journal` | Survives | Flushed like `System`. **Not tested** |

**What was tested by stopping processes:**

- A writer of a repository is killed 25 times while it publishes and compacts, with `System`. A run with `Device` was [made by hand](ordered2.md) and is not a test.
- A process that saves a session is killed 20 times.
- A writer of the journal exits before and after its transaction ends.

**Power loss is not tested, at any durability and on any device.** Killing a process shows nothing about what a device keeps. The table says what is requested from the system, not what was seen.

**Creating and opening are apart.** `Repository::create` makes a new repository and refuses a file that holds something. `Repository::open` never creates one, and refuses a file that is something else without changing it. `branch_at` starts a branch at any commit that was published.

**Known defects.** Tests on the branch `goal9/storage-faults` make storage fail on purpose. They found six defects, which are being fixed. An interrupted backup, for example, can leave a file under its final name.

Do not copy the database file of a repository alone. Use `backup`, and compare the heads of the copy with pins kept elsewhere.

## 10. Compatibility policy

This is a proposal. None of it holds before v1.0.

| | Proposed promise from v1.0 on | Evidence today |
|---|---|---|
| **Source API** | Code that uses what is [inside the promise](#2-public-api-boundary) compiles and means the same in every 1.x release. New functions can come. Raising the oldest Rust version is a minor release and is named in the changelog | [One test](../tests/settled.rs) uses every function of the five settled modules. There is none for `ordered2`, `compute`, `snapshot` or `journal` |
| **Storage bytes** | Every 1.x release reads what any earlier 1.x release wrote, with the same pins. The bytes of a commit do not change within a format. A new format gets a new name, and old ones stay readable | The digest of one ordered1 graph is [pinned](../cli/tests/lifecycle.rs). An ordered2 [history](../tests/pinned.rs) kept since v0.5.2 is still written byte for byte. A [second reader](../scripts/ordered2_reader.py) agrees. The tables of a repository have no fixture |
| **Saved sessions** | Every 1.x release resumes what an earlier one saved, with the same evidence and causes. Cached results are found again. Going back to an older version is not promised | A [file that v0.7.7 wrote](../tests/saved_by.rs) resumes with every value, cause and provenance, and runs nothing again. No file of another release is kept. Two causes from v0.6.1 are [pinned](../tests/method.rs) |
| **JSON of the CLI** | Fields keep their name, type and meaning. New ones can come, so readers must ignore what they do not know. Ids stay strings. Errors go to the error stream with exit code 1 | [Tests](../cli/tests/lifecycle.rs) read many fields, and [one complete output](../cli/tests/data/live-status.json) is pinned. The JSON names no version |

A change to a cause or a pin breaks compatibility, even if the source still compiles. A wrong result is fixed also within 1.x, and the changelog says so.

## 11. Migration policy

- **Migration is an act of the user.** No version rewrites a file only because it was opened for reading.
- **The source of a migration between formats is never changed.** The target must be new.
- **A save is different.** It rewrites the session in its own row, and only after the whole new state is in the same transaction. So the file holds the old state or the new one, and never a part of each. To keep the old state, keep a copy of the archive.
- **A migration is checked before it is relied on.** The new history is compared with the old one.
- **Before a major release drops a format, the last minor release before it can read it and write the next one.** Saved sessions follow the same rule.
- **What cannot be carried over is refused.** It is never dropped silently.

Today this exists from ordered1 to ordered2, with `Migration` and with [`knotrail migrate`](cli.md). Revisions come back byte for byte. The way back works only for a graph that ordered1 can hold. Typed properties, for example, are refused. All sessions since v0.4.2 have one layout, so no save has to move one. Older ones are refused as `Unsupported` and stay in the file. To move one, resume and save it with v0.7.7.

## 12. Extension boundaries

These are the traits that a consumer implements. The library cannot check most of these duties.

| Trait | What it must keep to |
|---|---|
| `Operations` | Every method is deterministic. `version` names the code and every outside resource. `version` and `method` stay the same while a session is open. `identity` covers every bit that can be read. `select` and `waits` name only uses and topics of the operation itself. `select`, `waits` and `run` can refuse |
| `Evolve` | `edits` is deterministic and rests on what `identity` covers. `is_editor` is true for everything that can return an edit. The consumer chooses new ids |
| `Codec` | `encode` keeps every bit that `identity` covers. `decode` returns nothing for bytes that it does not understand |
| `ScoredRow` | Yields all eligible uses in order. Every error is reported when the row is obtained. A missing row is not an empty one |
| `Reversal` | An edit that fails or panics has changed nothing yet. Taking back does not panic |
| `Link`, `Related`, `Refers` | The answer depends only on the value. Setting a target changes nothing else |
| `Links` | Both directions show the same links, and `is_inside` agrees with the nodes given |
| `Dependencies` | Each existing node has one stable key. No existing node depends on a planned one |
| `Contract` (experimental) | Observing is deterministic. Equal evidence gives equal verdicts and equal bytes. `version` names everything that decides |

The consumer's code can be called from several threads. The engine cannot interrupt a running operation, so a long one should ask `Call::is_stopped` now and then.

## 13. Conformance

- **Proven:** an automatic test in this repository shows it, for the cases that it covers. It is not a mathematical proof.
- **Partly:** a test shows some of it. The last column says what is missing.
- **Not yet:** there is no automatic evidence on this branch.

Each named test was read for this draft. The [check script](../scripts/check.sh) runs all of them.

### Identity, order and numbers

| Promise | Evidence | Status |
|---|---|---|
| Equal graphs have equal states and separate histories | [`edited_state_equals_the_same_graph_built_fresh`, `equal_state_does_not_merge_histories`](../tests/ordered2.rs) | Proven |
| Equal uses stay separate when they move or change | [`identical_uses_keep_separate_identities_across_moves`](../tests/ordered2.rs), [`identical_connections_are_edited_and_traced_separately`](../tests/compute_changes.rs) | Proven |
| A `Handle` is never given again | [`undo_restores_values_index_and_order_and_never_gives_an_id_again`](../tests/attributes.rs) | Proven |
| `visit` keeps its order and multiplies in its order, by bits | [`every_four_slot_binary_wiring_matches_ordered_products`](../tests/order.rs) | Proven |
| Nothing is fetched after the first error of `visit` | [`observer_failure_blocks_fetch_and_missing_rows_propagate`](../tests/order.rs) | Proven |
| Occurrences come by id and uses by slot | [`the_bytes_of_a_history_stay_the_same`](../tests/pinned.rs) compares a listing | Proven |
| Readers come by owner, then use id | [`readers_come_by_owner_and_then_by_use`](../tests/ordered2.rs) | Proven |
| Edits of one tick apply in the order of their editors | [`rival_edits_apply_in_the_order_of_their_editors`](../tests/evolution_edits.rs) | Proven |
| Signed zero survives, infinities and NaN are refused | [`resealed_typed_corruption_and_signed_zero`](../tests/storage.rs), [`typed_properties_are_canonical_and_block_a_lossy_export`, `refused_edits_name_the_reason_and_prepare_nothing`](../tests/ordered2.rs) | Proven |
| A result is reused only under its method | [`a_new_kernel_runs_its_own_operations_again_and_what_follows`](../tests/method.rs) | Proven |
| Accelerated operations state their numerical contract | None | Not yet |

### Execution

| Promise | Evidence | Status |
|---|---|---|
| Results, causes and provenance equal those of a cold run | [`long_random_histories_match_cold_runs_after_every_step`](../tests/compute.rs) | Proven |
| An edit without a visible effect still changes the future | [`an_edit_without_visible_effect_still_changes_the_future`](../tests/compute_changes.rs) | Proven |
| Provenance changes where a cause may stay | [`an_exchange_that_changes_no_value_stops_where_values_are_all_that_counts`, `an_audit_runs_when_only_the_evidence_changed_and_others_do_not`](../tests/compute_changes.rs) | Proven |
| An input that was not looked at causes no run | [`a_result_kept_because_nothing_it_saw_changed_equals_a_new_one`](../tests/unread.rs) | Proven |
| A cycle without a delay is refused, and one with a delay runs | [`undelayed_cycles_are_refused_and_delayed_ones_run`](../tests/compute_changes.rs) | Proven |
| Waiting, waking and withdrawal equal a cold run | [`random_waiting_histories_match_cold_runs_and_plain_recursion`](../tests/defer.rs) | Proven |
| Conclusions about topics, also empty ones, equal a cold run | [`random_edits_give_what_a_cold_run_and_a_plain_recursion_give`](../tests/topics.rs) | Proven |
| Learned graphs and commits equal a cold run | [`random_learning_histories_match_cold_runs_and_plain_recursion`](../tests/evolution.rs) | Proven |
| An edit holds from the next tick on | [`an_edit_holds_from_the_next_tick_and_never_before`](../tests/evolution.rs) | Proven |
| The number of workers changes nothing that can be seen | [`the_number_of_workers_changes_nothing_that_can_be_seen`](../tests/evolution.rs), [`caches_and_workers_change_physical_work_only`](../tests/budget.rs) | Proven |
| Both schedules give the same causes and logical figures | [`both_schedules_run_and_charge_the_same`, `one_by_one_nothing_is_asked_about_a_later_operation`](../tests/first_error.rs) | Proven |
| Stopping early changes no result, cause or provenance | [`stopping_early_changes_nothing_but_what_is_looked_at`](../tests/early_stop.rs) | Proven, for sessions. An evolution cannot do it |
| A probe leaves nothing behind | [`a_probed_session_never_differs_from_one_that_was_not_probed`](../tests/probe.rs), [`a_probe_learns_what_a_cold_run_would_and_leaves_nothing_behind`](../tests/evolution_probe.rs) | Proven |
| `check` names a wrong declaration | [`a_use_that_needs_more_than_the_declared_value_is_named`, `a_change_from_outside_shows_without_a_suspect_use`](../tests/check.rs) | Proven |

### Refusals and resources

| Promise | Evidence | Status |
|---|---|---|
| A refused call changes nothing and can be repeated | [`a_refused_pass_changes_nothing_and_can_be_retried`](../tests/compute_changes.rs), [`a_call_ends_at_every_smaller_budget_and_fits_the_exact_one`](../tests/budget.rs) | Proven |
| A call can be stopped wherever the engine asks | [`a_call_can_stop_at_every_point_and_then_be_repeated`](../tests/budget.rs) | Proven |
| A panic in the consumer's code changes nothing | [`a_panic_anywhere_leaves_a_session_as_it_was`, `a_panic_on_any_of_several_workers_leaves_a_session_as_it_was`](../tests/panics.rs), [`a_panic_leaves_a_session_and_an_evolution_as_they_were`](../tests/archive.rs) | Partly. A session is tried at every call, with one worker and with four. An evolution is tried at one place |
| The first refusal is reported, with any number of workers | [`nothing_is_asked_after_the_first_refusal`, `a_bound_on_reads_gives_the_same_answer_with_any_number_of_workers`](../tests/first_error.rs) | Proven |
| Refused edits prepare nothing | [`refused_edits_name_the_reason_and_prepare_nothing`](../tests/ordered2.rs) | Proven |
| A refusal says what was wrong and where, `waits` included | [`what_is_not_there_is_named`, `an_operation_that_cannot_say_what_it_waits_for_refuses_the_change`](../tests/refusals.rs), [`waiting_for_a_use_of_somebody_else_is_refused`](../tests/defer.rs) | Partly. No test meets `Absent::Result` |
| An error names its cause, and only once | [`a_failure_names_its_cause_once`](../tests/errors.rs) | Proven |
| A logical bound does not depend on caches or saved results | [`caches_and_workers_change_physical_work_only`, `an_archive_saves_operations_but_no_allowance`](../tests/budget.rs) | Proven |
| Work that does not fit does not start | [`work_that_does_not_fit_never_starts`](../tests/budget.rs) | Proven |
| Creating and resuming are bounded | [`creating_a_session_can_be_bounded_and_stopped`, `creating_an_evolution_can_be_bounded_and_stopped`, `deriving_saved_graphs_again_can_be_bounded_and_repeated`](../tests/budget.rs) | Proven |
| A save that would write too much writes nothing | [`a_save_counts_what_it_writes_and_is_refused_before_it_writes_too_much`](../tests/archive.rs) | Proven |

### Storage

| Promise | Evidence | Status |
|---|---|---|
| ordered1 bytes stay the same | [`edit_verify_publish_restore_and_inspect`](../cli/tests/lifecycle.rs) pins the digest of the grid | Proven |
| Damaged ordered1 bytes are refused | [`truncation_resealed_offsets_and_repeated_reverse_slot_refuse`, `identify_admits_exactly_what_open_admits`](../tests/storage.rs) | Proven |
| ordered1 has an independent reader | None | Not yet |
| ordered2 bytes and pins stay the same | [`the_bytes_of_a_history_stay_the_same`](../tests/pinned.rs), [`stored_identities_are_pinned`](../tests/ordered2.rs) | Proven |
| An independent reader accepts and refuses the same histories | [Forged histories](../scripts/check-ordered2.py), then `both_readers_judge_forged_histories_alike` in [the pinned tests](../tests/pinned.rs) | Proven, by the [check script](../scripts/check.sh) and not by `cargo test` |
| Every changed byte of a segment is refused | [`every_changed_byte_is_refused_before_or_during_use`](../tests/ordered2.rs) | Proven |
| A damaged mounted segment never gives another answer | [`mounted_segments_refuse_damage_and_never_substitute`](../tests/ordered2.rs) | Proven |
| Compaction is canonical and keeps identities | [`an_edit_shares_almost_everything_and_compaction_is_canonical`](../tests/ordered2.rs), [`compaction_keeps_identities_branches_and_later_publications`](../tests/ordered2_recovery.rs) | Proven |
| What reaches what, the shortest way and the order equal plain searches | [`random_graphs_agree_with_plain_searches_at_every_limit`, `a_cycle_is_named_without_what_only_leads_to_it`](../tests/analysis.rs) | Proven |
| Merges refuse what overlaps | [`merges_keep_both_parents_and_refuse_overlap`](../tests/ordered2.rs) | Proven |
| A graph larger than memory can be used | [By hand](ordered2.md), for reading only | Not yet |

### Persistence, compatibility and extension

| Promise | Evidence | Status |
|---|---|---|
| Stale writers are refused, and a branch moves in one step | [`branches_publish_atomically_and_refuse_stale_writers`](../tests/ordered2.rs) | Proven |
| Whatever is published can be read from the files alone | [`any_mix_of_trials_and_publications_can_be_read_elsewhere`](../tests/ordered2_complete.rs) | Proven |
| An acknowledged publication survives a killed process | [`killed_writers_leave_a_complete_acknowledged_history`](../tests/ordered2_recovery.rs) | Partly. Proven with `System`, by hand with `Device` |
| An acknowledged save survives a killed process | [`a_killed_process_loses_no_saved_tick`](../tests/archive.rs) | Proven |
| An acknowledged revision of the journal survives a stopped process | [`interrupted_publication`](../tests/storage.rs) | Partly. The process exits at two chosen moments and is not killed at random |
| Anything acknowledged survives a power loss | None | **Not yet** |
| Changed evidence is refused, and a damaged result runs again | [`a_changed_or_missing_tick_is_refused`](../tests/archive.rs), [`a_resumed_session_runs_only_what_the_archive_lost`](../tests/compute.rs) | Proven |
| A backup is complete, and a missing pack is noticed | [`a_backup_is_complete_and_independent`](../tests/ordered2_recovery.rs) | Partly. One that was interrupted can leave a file under the final name |
| Opening never creates a file, creating never touches one that holds something, and a foreign file is refused | [`a_mistyped_path_is_an_error_that_names_it_and_leaves_no_file`, `other_files_are_refused_and_stay_as_they_were`, `a_repository_is_created_once_and_its_content_outlives_a_second_try`](../tests/ordered2_open.rs) | Proven |
| Notes are kept with every publication, and none with a refused one | [`notes_are_kept_with_a_packed_commit_too`](../tests/ordered2_open.rs) | Proven |
| A branch starts at any published commit and at nothing else | [`a_changed_past_goes_on_beside_the_one_that_was`, `a_commit_that_was_never_published_starts_no_branch`](../tests/ordered2_branch.rs) | Proven |
| Source code keeps compiling | [The settled interface](../tests/settled.rs) | Partly. Five modules, of which two become private |
| A repository written by an earlier release can be read | [`the_bytes_of_a_history_stay_the_same`](../tests/pinned.rs) | Partly. A segment is kept, but no repository file |
| A session saved by an earlier release resumes and finds its results | [`what_0_7_7_saved_continues_without_running_anything_again`](../tests/saved_by.rs), [`causes_without_a_method_are_those_of_earlier_versions`](../tests/method.rs) | Proven for v0.7.7. No file of another release is kept |
| A layout that is no longer read is refused and left in place | [`what_versions_before_0_4_2_saved_is_refused_as_unsupported`](../tests/archive.rs) | Proven |
| The CLI's JSON keeps its fields | [`a_whole_status_stays_as_it_was`](../cli/tests/live.rs), [`edit_verify_publish_restore_and_inspect`](../cli/tests/lifecycle.rs) | Partly. One output is compared whole, `live status`. Of the others only some fields are checked |
| An ordered1 history survives migration | [`every_revision_of_a_random_history_comes_back_byte_for_byte`](../tests/migrate.rs), [the CLI](../cli/tests/lifecycle.rs) | Proven |
| A consumer's mistakes are noticed by the qualification suite | [`mistakes_of_a_consumer_are_noticed`](../qualify/tests/schedule.rs) | Partly. Four kinds of mistake |
| Edits taken back leave a structure as it was | [`an_error_after_any_edit_restores_everything`, `every_limit_either_suffices_or_changes_nothing`](../tests/undo.rs), [`a_transaction_is_restored_at_every_limit`](../tests/linked.rs) | Proven |
| A consumer outside Rust runs the same fixture | None on this branch | Not yet |
| It works on Windows | None. The checks run on Linux and macOS | Not yet |

## 14. Known limits

- **Power loss is not tested,** and six defects in how storage failures are handled are being fixed. See [persistence](#9-persistence-and-recovery).
- **Digests do not show who wrote something.** Whoever can write to a file can make a new valid history.
- **A repository or journal put back to an older copy looks valid.** Only a pin kept elsewhere shows it.
- **Nothing notices when a use id is used again** after it was removed in an earlier commit. The consumer has to avoid it.
- **The engine believes the consumer.** A wrong `identity` or a wrong declaration gives wrong results, and only `check` or the qualification suite can show it.
- An evolution cannot stop early where values stay the same.
- A logical budget turns stopping early off.
- One writer at a time publishes to a branch. The others are refused and have to try again.
- A merge with more than one best common ancestor is refused.
- A declaration has at most 64 KiB, and a commit at most 16 parents.
- ordered1 stores the whole graph for each revision and has no branches.
- The tables of repositories, archives and journals are not specified outside the code.
