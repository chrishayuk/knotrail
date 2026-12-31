from evaluate import *


def generate():
    g = load("concordance")
    scores = json.loads((ROOT.parent / "justify/results/game.json").read_text())[
        "scores"
    ]
    for r in g:
        r["cut"] = scores["cut" + str(r["n"] - 1)]["wins"]
    data = dict(
        clauses=g,
        regression=load("regression"),
        deep=load("checks")["deep"]["pin"],
        review=load("evaluation")["new"]["scores"],
    )
    html = (
        (ROOT / "exhibit.html")
        .read_text()
        .replace("__RECEIPTS__", json.dumps(data, separators=(",", ":")))
    )
    (WORK / "Geometry.html").write_text(html)
    for k in ("Geometry.html", "Geometry.md"):
        p = ROOT / "results" / k
        if p.exists():
            assert p.read_bytes() == (WORK / k).read_bytes()


if __name__ == "__main__":
    generate()
