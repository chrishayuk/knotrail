# Independent alpha checks and mixed graph compatibility

The pinned Learn 0.2.0-alpha.1 at 38e73612 was exercised through public clients with Core 0.10.2. All 29 alpha integration tests and two documentation tests passed on Rust 1.88. The library source is unchanged.

| Independent client | What was exercised | Remaining boundary |
|---|---|---|
| Zero | Synthetic player records, two databases and three processes each. Supersession keeps grant 102 for an existing child. Revocation invalidates 102 through 105 and preserves the independent sibling. Current view 7/9 then 8/10. Pins 513894f5 and eb70a09e. | No game quality measurement. |
| QLM lexical | Disposable lexical contract fixture through four processes. All four grants, missing versus denied, selective revocation, original parent and sibling retained. Pins e22cc296 and 5e0a2fee. | The lexical reader deliberately accepts a closed vocabulary. No additions to the production model. |
| Maths | Independent report over existing INVENT nodes with 14 declared history events, stale grant rejection, historical grant, overlap, unknown and declared disjoint, no descendant resurrection. | The original reader refused an annotated head. Its earlier producer revision remained executable. |

The Zero and lexical checks were repeated here from the independent Rust consumers after checking their alpha source manifests. Their sources remain with the owners in knotrail-zero/work/foundation-learn/work/learn-alpha-008 and QLM research revision 2a896cd2 under scripts/qualify/permissions. The following experiment independently reproduces the Maths compatibility issue with a fresh producer. It does not reproduce the 14-event consumer. No claim of production adoption, statistical independence beyond declared origins or a deployable grant enforcement layer follows.

## Mixed graph regression

Run verify.py with the Python path set to unify007, BIN pointing to the INVENT binary directory, and the alpha-nine executable as its argument. See the combined archive replay.

1. Acquire a comparison through the same three synthetic searches used for the transformation test. Use a separate Core branch in the same disposable repository. Record one retrospective acquisition with explicitly incomplete ancestry and one execution-only grant for replay of a single training example. The evidence overlaps by construction.
2. Reopen the current authority head in another process. Require the exact scope. Resolve the executable revision from the acquisition's input only after the authority check. The original reader answers the test case with zero in 50 visits. Submitting the enriched head directly to it fails with an unknown operation.
3. Revoke the grant and reopen. The same client returns denial, while the original pin and historical grant still exist. A deliberate raw read of the original model still returns zero. Current authority is a responsibility of the client. Neither an old grant nor possession of the executable pin authorises a current call by itself.

The two revisions are enough for this static fixture. Future integration needs explicit binding of a grant to an immutable executable revision and declared dependencies, reader schema support, freshness checks on every route, and tested rejection on drift. Selecting a convenient historical pin after a refusal would bypass the qualification contract. Retention, current use and permission to discover remain distinct.
