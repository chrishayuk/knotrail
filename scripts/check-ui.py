"""Verify the browser policy against the exact script embedded by the CLI."""
from base64 import b64encode
from hashlib import sha256
from pathlib import Path
import re

source = (Path(__file__).resolve().parents[1] / "cli/ui/index.html").read_text()
scripts = re.findall("<script>(.*?)</script>", source, re.S)
if len(scripts) != 1 or source.count("__KNOTRAIL_DATA__") != 1:
    raise SystemExit("Expected one inspector script and one graph slot")
if not re.search(r'svg\("svg",\{[^}]*width:18,height:18', scripts[0]):
    raise SystemExit("Icons inside the graph need their own size, because browsers may ignore the CSS one")
digest = b64encode(sha256(scripts[0].encode()).digest()).decode()
if f"script-src 'sha256-{digest}'" not in source:
    raise SystemExit("Inspector script is blocked by the embedded CSP")
