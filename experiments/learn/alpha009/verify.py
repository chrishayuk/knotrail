"""Run with PYTHONPATH pointing to experiments/learn/unify007 and BIN to the Rust producers."""

from replay import acquire, run, BIN
import subprocess
import tempfile
import json
import sys

with tempfile.TemporaryDirectory() as d:
    db = d + "/graph"
    source, _ = acquire(db)

    def stage(op):
        return subprocess.check_output([sys.argv[1], db, op], text=True).split()

    def execute(pin):
        return run("invent", db, op="predict", id=3, pin=pin, inputs=[[4, 4]])

    expected = execute(source)
    assert expected["answers"][0][0] == 0
    enabled = stage("create")
    assert enabled == stage("read")
    head, grant, route = enabled
    assert head == grant and route == source and execute(route) == expected
    refusal = json.loads(
        subprocess.check_output(
            [BIN / "invent", db],
            input=json.dumps(dict(op="predict", id=3, pin=head, inputs=[[4, 4]]))
            + "\n",
            text=True,
        )
    )
    assert not refusal["ok"] and "unknown" in refusal["error"], refusal
    denied = stage("revoke")
    assert (
        denied == stage("read") and denied[1:] == [grant, "deny"] and denied[0] != head
    )
    # Deliberate bypass control. A raw producer read does not enforce the consumer's grant.
    assert execute(source) == expected
    print(
        json.dumps(
            dict(
                source=source,
                grant=grant,
                refusal=refusal,
                revoke=denied[0],
                decision=denied[2],
                raw_before_and_after=expected,
            ),
            indent=2,
            sort_keys=True,
        )
    )
