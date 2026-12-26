"""A player that uses the tools as intended, without a model.

It shows that the puzzles can be solved with the tools, and that the server and
puzzle.py agree on the answers.
"""
import json

from puzzle import (ALIBI, BACK, CORRECTION, FACTS, KINDS, MISSING, MOTIVE, NEEDED, NEWS, NO, OPEN,
                    SUSPECTS, WHAT_IF, WITNESSES, YES, giver)

GRAPH = "case"
# What a value of "accused" means. None is one that waits.
VERDICT = {1: YES, 0: NO, None: OPEN}


def key(suspect, kind):
    return f"{suspect} {kind}"


def operations():
    out = []
    for suspect in SUSPECTS:
        out += [{"name": key(suspect, kind), "does": "input"} for kind in KINDS]
        reads = [key(suspect, ALIBI)]
        if giver(suspect) in SUSPECTS:
            trusted = key(suspect, "giver not accused")
            out.append({"name": trusted, "does": "none", "reads": [key(giver(suspect), "accused")]})
            reads.append(trusted)
        out += [
            {"name": key(suspect, "seen"), "does": "at_least", "needed": NEEDED,
             "reads": [key(suspect, w) for w in WITNESSES]},
            {"name": key(suspect, "alibi stands"), "does": "at_least",
             "needed": len(reads),
             "reads": reads},
            {"name": key(suspect, "uncleared"), "does": "none",
             "reads": [key(suspect, "alibi stands")]},
            {"name": key(suspect, "accused"), "does": "at_least", "needed": 3,
             "reads": [key(suspect, MOTIVE), key(suspect, "seen"), key(suspect, "uncleared")]},
        ]
    return out


class Player:
    def __init__(self, server):
        self.server = server
        self.verdicts = {}

    def call(self, tool, **arguments):
        text, is_done = self.server.call(tool, {"graph": GRAPH, **arguments})
        if not is_done:
            raise RuntimeError(text)
        return json.loads(text)

    def observe(self, facts):
        self.call("graph_observe", values={key(*f): int(v) for f, v in facts.items()})

    def verdict(self):
        values = self.call("graph_status")["values"]
        self.verdicts = {s: VERDICT[values.get(key(s, "accused"))] for s in SUSPECTS}
        return self.verdicts

    def play(self, stage):
        """What the tools say about a stage. The changes come with the stage."""
        given = stage.changes
        if stage.name == FACTS:
            self.call("graph_create", operations=operations())
            self.observe(given["facts"])
        elif stage.name == MISSING:
            name = key(given["suspect"], "accused")
            waits = self.call("graph_explain", name=name)["result"]["waits_for"]
            return sorted(w["name"].split(" ", 1)[1] for w in waits)
        elif stage.name == NEWS:
            self.observe(given["facts"])
        elif stage.name == CORRECTION:
            fact, value = given["wrong"]
            self.call("graph_correct", name=key(*fact), tick=0, value=int(value))
            self.call("graph_withdraw", name=key(*given["retracted"]), tick=0)
        elif stage.name == WHAT_IF:
            changes = [{"does": "observe", "name": key(*f), "value": int(v)}
                       for f, v in given["facts"].items()]
            report = self.call("graph_suppose", changes=changes)
            after = {c["name"]: c["after"].get("value") for c in report["changed"]}
            changed = {s: VERDICT[after[key(s, "accused")]]
                       for s in SUSPECTS if key(s, "accused") in after}
            return self.verdicts | changed
        elif stage.name == BACK:
            self.call("graph_restore", name=key(*given["wrong"][0]), tick=0)
        return self.verdict()
