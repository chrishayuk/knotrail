"""Build the local browser experiment from the checked evidence."""

import json
from pathlib import Path
import sys

base = Path(__file__).parent
evidence = json.loads((base / "reports/novel/science.json").read_text())
data = {}
for panel in ["development", "confirmation"]:
    data[panel] = {}
    for key, cell in evidence[panel]["cells"].items():
        family, arm, width, limit, corrupt = key.split("/")
        if (family, arm, corrupt) == ("Novel", "Context", "0"):
            data[panel][width + "/" + limit] = [
                cell[k] for k in ("held_exact", "trials", "prior_calls")
            ]
html = (base / "budget.html").read_text()
Path(sys.argv[1]).write_text(html.replace("__EVIDENCE__", json.dumps(data)))
