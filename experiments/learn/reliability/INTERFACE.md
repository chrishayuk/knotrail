# Experimental worker

`learn-reliability DATABASE [INCUMBENT_DATABASE INCUMBENT_PIN]` reads one JSON request per line. A fresh fit creates two ordered2 Core revisions. The source revision contains ordered teaching sessions, source origins, prices, labels and dormant histories. The child records candidate programmes, training values, timing offers and selected decisions. Each cold process reconstructs the graph from the evidence and repeats selection, checking both revision pins before returning decisions. A process holds one verified snapshot. No side file is required for decisions. The optional incumbent is only for comparing prior predictions in the offline scorer.

The expanded study pin is `4ab802c93f6f14a81bce36f185aadf94304a05d5790b5f3e0c1e062c694757a8`. To rebuild a fresh teaching graph run this from the study directory after building the worker. Supply a nonexistent path in place of new.db.

```sh
python3 -B -c 'import campaign,json; print(json.dumps(dict(op="fit",data=campaign.teaching())))' | learn-reliability new.db
```

The following examples use PIN as a placeholder. The caller must keep seller slots fixed for each stream. Signs are ±1 and the seller interface uses integer tenths for prices and utility. The posted bands and eventual fees range from 0 to 1,000. The caller declares actual shared origins. A declaration cannot prove the absence of hidden common causes.

```json
{"op":"read","pin":"PIN"}
{"op":"next","pin":"PIN","roots":[7,9,7],"band":[3,18,4],"history":[]}
{"op":"next","pin":"PIN","roots":[7,9,7],"band":[3,18,4],"history":[{"roots":[7,9,7],"band":[3,18,4],"pull":[0],"fees":[3],"observed":[-1],"feedback":1}]}
{"op":"resume","pin":"PIN","n":11,"conditional":false,"observations":[]}
{"op":"resume","pin":"PIN","n":11,"conditional":false,"observations":[null,true]}
```

* **next** accepts at most 127 prior steps. The offer contains zero-based slots to buy, predicted prices, estimated agreement, estimated immediate marginal payoff, audit flag and a response table for possible ordered readings. Zero action withholds deployment. For audits and nonzero actions supply the observed target only after acting. Other steps must have absent or null feedback. A completed record contains only bills and signs for issued purchases, in order. An empty purchase has empty arrays. The reader recomputes every choice and rejects unissued purchases. Sign and price authenticity, billing exactly once, ordering, origin contracts, and permission enforcement are the caller's responsibility.
* **resume** expects a known horizon from 8, 9, 10, 11, 48 or 64 and only past results. It returns audit, use or skip. Append a boolean result for use or audit and null for skip. False is a measured failure. The conditional arm can skip the second scheduled purchase based on the first result. Schedules in JSON are zero-based. Stopping mask bit 0 requests a second audit on a negative first result, bit 1 on a positive. Positions and outcomes have separate semantics.
* **sources** and **recovery** are offline scorers with access to all outcomes. Keep them outside the decision path. See [campaign.py](campaign.py) for request examples and [verify.py](verify.py) for the blinded equivalent. Source counters in expanded.json are in tenths. Recovery values are in declared objective units. The selected forecasts are single-step net predictions. No forecast is issued by the incumbent. Its forecast field is unused.
* **fit** uses complete simulated teaching episodes with a combined maximum of 1,024 sequences. Training and assessment population separation is enforced by the study generator. The worker does not establish ancestry completeness. See [source.rs](src/source.rs) for estimation and [recovery.rs](src/recovery.rs) for intervention accounting.

## State boundaries

The policy retains all available options. A missing reading is not an error observation. Confidence here is a smoothed estimate conditional on the observed stream. The decision to query, actual deployment and subsequent feedback are separately observable. An audit can update evidence while deployment stays withheld. Current stream receipts are caller-supplied inputs to replay, not durable graph commits. The fitted graph carries no live execution, promotion or archival permissions. The study does not replace the alpha publication gate or alter a consumer's model.

## Fixture provenance

The three BENCH-060 matrices contain only response rows contributed by the public Zero development fixture at 1d1f669, MATH-019 development laws and the synthetic lexical adapter. Only the accessible columns listed in campaign.py are scored. Lexical refusal records come from QLM synthetic study f8bd484d. [extract.py](extract.py) verifies source file checksums and projects receipts. The projection contains counterfactual early and late rewards for offline scoring. Never supply the projection to the prediction endpoint. [traces.json](traces.json) contains one issued history per synthetic seller condition, including observed labels and charges. The initial results snapshot predates the conditional follow-up, so its original head differs. Regression replay compares every original score field with the expanded study.
