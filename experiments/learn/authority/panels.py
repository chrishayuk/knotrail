"""Process-isolated public table controls. No consumer repositories or scoring keys."""

import json, sys, tempfile, subprocess
from pathlib import Path

out = {}
with tempfile.TemporaryDirectory() as t:
    for fixture in sorted(Path("fixtures").glob("*.json")):

        def call(mode):
            return json.loads(
                subprocess.check_output(
                    [sys.argv[1], mode, Path(t) / fixture.stem],
                    input=fixture.read_bytes() if mode == "fit" else b"",
                )
            )

        row = call("fit")
        first = call("check")
        assert first == call("cut") and first["before_action_active"]
        last = call("check")
        assert (
            not last["before_action_active"]
            and last["measurements_replayed"] == first["measurements_replayed"] > 0
        )
        out[fixture.stem] = dict(fit=row, original=first, after=last)
print(json.dumps(out, indent=2))
