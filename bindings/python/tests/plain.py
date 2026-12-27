"""What a graph has to give, worked out in plain Python.

This uses nothing of Knotrail, neither the library nor the package. It takes the
steps of a test as they are and evaluates every operation at every tick from
nothing after each one. The rules are those of docs/compute.md.
"""

import struct

NOW, BEFORE_START, BLOCKED, PENDING = "value", "before_start", "blocked", "pending"


def evaluate(rows, ticks, replaced, roles, choose, waits, run):
    """For each tick the value of each occurrence, and what it waits for.

    `rows` has the uses of each occurrence in order. `roles` has for a label how
    many ticks back it reads, whether it has to be chosen, and whether the reader
    goes on while it waits. The three functions get the tick, the occurrence and
    a list of (use, how it was read, value).
    """
    found = [{} for _ in range(ticks)]

    def look(tick, use):
        delay = roles.get(use.label, (0, False, False))[0]
        if delay > tick:
            return use, BEFORE_START, None
        value, missing = status(tick - delay, use.target)
        return (use, PENDING, None) if missing else (use, NOW, value)

    def status(tick, node):
        if node not in found[tick]:
            found[tick][node] = work_out(tick, node)
        return found[tick][node]

    def lacking(inputs):
        return [use.id for use, how, _ in inputs
                if how == PENDING and not roles.get(use.label, (0, False, False))[2]]

    def work_out(tick, node):
        if (tick, node) in replaced:
            return replaced[tick, node], []
        inputs = [(use, BLOCKED, None) if roles.get(use.label, (0, False, False))[1]
                  else look(tick, use) for use in rows[node]]
        if lacking(inputs):
            return None, lacking(inputs)
        chosen = choose(tick, node, inputs)
        inputs = [look(tick, given[0]) if given[0].id in chosen else given for given in inputs]
        missing = lacking(inputs) or waits(tick, node, inputs)
        return (None, missing) if missing else (run(tick, node, inputs), [])

    for tick in range(ticks):
        for node in rows:
            status(tick, node)
    return found


class Undone(Exception):
    """The step has to be refused."""


class Supply:
    """The water supply of sequence.py, with rules of its own."""

    ROLES = {"BEFORE": (1, False, False), "RESERVE": (0, True, False)}
    STOPS = 1e6

    def __init__(self, first):
        self.first = first
        self.observed, self.replaced = [], {}
        self.declared, self.rows = {}, {}
        self.edit(first)

    def edit(self, edits):
        for edit in edits:
            kind = type(edit).__name__
            if kind == "PutNode":
                self.declared[edit.id] = edit.declaration
                self.rows.setdefault(edit.id, [])
            elif kind == "SetRow":
                self.rows[edit.owner] = list(edit.uses)
            elif kind == "InsertUse":
                self.rows[edit.owner].insert(edit.slot, edit.use)
            elif kind == "ReplaceUse":
                for row in self.rows.values():
                    row[:] = [edit.use if use.id == edit.use.id else use for use in row]
            elif kind == "RemoveUse":
                for row in self.rows.values():
                    row[:] = [use for use in row if use.id != edit.id]
            else:
                raise NotImplementedError(kind)

    def take(self, step):
        """Go one step on, or stay if it has to be refused."""
        kind, what = step
        before = (dict(self.declared), {node: list(row) for node, row in self.rows.items()},
                  list(self.observed), dict(self.replaced))
        if kind == "observe":
            self.observed.append(what)
        elif kind == "intervene":
            tick, node, value = what
            self.replaced[tick, node] = value
        elif kind == "restore":
            del self.replaced[what]
        elif kind == "edit":
            self.edit(what)
        elif kind == "return":
            self.declared, self.rows = {}, {}
            self.edit(self.first)
        try:
            self.evaluate()
        except Undone:
            self.declared, self.rows, self.observed, self.replaced = before

    @staticmethod
    def flow(inputs):
        total = 0.0
        for use, how, value in inputs:
            if how == NOW:
                total += value * use.weight
        return total

    def choose(self, _tick, node, inputs):
        """A district takes its first reserve while too little arrives."""
        reserves = [use.id for use, _, _ in inputs if use.label == "RESERVE"]
        enough = self.flow(inputs) >= self.declared[node].properties.get("least", 0.0)
        return [] if enough else reserves[:1]

    def waits(self, tick, node, _inputs):
        is_open = self.declared[node].label == "Approval" and node not in self.observed[tick]
        return ["observation"] if is_open else []

    def run(self, tick, node, inputs):
        label, given = self.declared[node].label, self.declared[node].properties
        observed = self.observed[tick].get(node)
        if label == "Source":
            flow = given["usual"] if observed is None else observed
            if flow < 0 or flow == self.STOPS:
                raise Undone
            return flow
        flow = self.flow(inputs)
        if label == "Capped":
            return min(given["most"], flow)
        return flow + observed if label == "Approval" else flow

    def evaluate(self):
        return evaluate(self.rows, len(self.observed), self.replaced, self.ROLES,
                        self.choose, self.waits, self.run)

    def lines(self):
        """As sequence.py prints them, without the digests."""
        lines = []
        for tick, results in enumerate(self.evaluate()):
            for node, (value, missing) in sorted(results.items()):
                shown = " ".join(map(str, missing)) if missing else struct.pack("<d", value).hex()
                lines.append(f"{tick} {node} {shown}")
        return lines
