# Learn 0.2.0-alpha.1 | Release review continuation

The candidate remains frozen. No Learn or Core production source changed. The [Zero representation audit](ZERO-AUDIT.md) and the following evidence advance review. This is not a release decision.

* [Package log](explain-package.log). Rust 1.88 verified the offline package and ran all 29 tests and two documentation tests on the unpacked crate. The archive SHA-256 is `53b15dfc8790f16179231a2e21f60ed33459ac3152847b0d710e5eed65e2a65b`. Source revision metadata varies across local review builds.
* [Consumer and recovery log](explain-release.log). All eleven frozen alpha entries matched. Lexical, Zero and publication reference fixtures matched. Nine publication tests and one doc test passed. Ten runs of the six-case process interruption matrix passed. Racing termination does not establish exactly where the storage transaction was interrupted. No physical power interruption was attempted. The separate experimental publisher is outside the shipped Learn API.
* [Additional process receipts](resources.json). Three separate fresh databases per size, new verified process for each read, simulated game permissions, batch width 1,000, stable executable and publication pins at fixed size. RSS is the highest observed individual process in each set. Storage is the fixture-reported durable size.

| Decisions | Disk bytes | Create peak MB | Read process peak MB |
|---:|---:|---:|---:|
| 1,000 | 745,472 | 16.60 | 17.45 |
| 10,000 | 7,168,000 | 38.50 | 50.12 |
| 100,000 | 78,479,360 | 264.24 | 264.22 |

At 100,000 decisions, historical inspection ranged from 0.695 to 1.173 seconds, binding from 0.687 to 3.250 seconds and the process median for already-bound use from 11.9 to 25.5 µs. These maxima are observations on one machine. A supported resource ceiling requires an agreed envelope, representative histories, controlled loads and additional stress runs. No timing limit has been inferred from these three measurements.

**Open gates.** Agree on supported use, storage and resource budgets. Test sudden loss of power on disposable hardware and confirm complete recovery of all linked heads, authority checks and backups. Require consumer validation of the typed large-policy path, especially selection ancestry and post-edit qualification. Keep scientific transfer outside the API gate.

Reproduce the consumer and process checks with the external fixtures in `../preservation/release.sh`. Use the locked package procedure in [the preceding review](../preserve/REVIEW.md). For resource measurements build the release client under `../conformance` and run `python3 -B resources.py /absolute/path/to/learn-route-client`. No private Zero fixture is included.
