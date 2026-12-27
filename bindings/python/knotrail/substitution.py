"""Trying another formula in place of a part of a `Graph`.

The engine runs both graphs on cases that the caller supplies, and compares them.
What agrees there can differ elsewhere, so nothing here says more than that.
"""

from typing import NamedTuple

from .arithmetic import BINARY, INPUT, NAME, NEGATE, OPERAND, PARAMETER, encode
from .graph import Declaration

VERDICTS = {"accepted": "same", "rejected": "different", "insufficient": "not enough"}


class CannotReplace(Exception):
    """A replacement was not applied, and the graph is as it was. If that is because
    a value of the history would differ, `tick` and `node` say where first, and
    `before` and `after` what it is and would be."""

    def __init__(self, message, change=None):
        super().__init__(message)
        self.tick, self.node, self.before, self.after = change or (None,) * 4


class Case(NamedTuple):
    """One tick on which both were run."""

    #: The numbers that were given, by expression.
    given: dict
    #: The value of what would be replaced, and that of the replacement. None if it
    #: waits for an input.
    before: object
    after: object
    is_same: bool


class Attempt:
    """What came of trying a replacement. It holds for these cases and says nothing
    about others. `print` shows how many they were."""

    def __init__(self, graph, node, parts, tried, cases, unused):
        self._graph, self._tip, self._parts = graph, graph._tip, parts
        self._commit, self._unused = tried.commit, unused
        #: What would be replaced.
        self.node = node
        #: same, different or not enough. It is same if in all cases every result had
        #: the same bits, except those inside what is replaced.
        self.verdict = VERDICTS[tried.verdict]
        #: What the engine says is lacking, if it was not enough.
        self.missing = tried.missing
        #: The ticks it was judged on.
        self.cases = cases

    @property
    def unused(self):
        """What nothing reads any more once this is applied. It stays in the graph
        and runs, until you `remove` it."""
        return [self._graph._expression(id) for id in self._unused if id in self._graph._declared]

    def __str__(self):
        if self.verdict == "not enough":
            return f"not enough: {self.missing}"
        same = [case.is_same for case in self.cases]
        said = f"same in {sum(same)} of {len(same)} case{'s' * (len(same) != 1)} tried"
        return said if all(same) else f"{said}, different in case {same.index(False)}"

    def __repr__(self):
        return f"<Attempt: {self}>"

    def apply(self):
        """Put the replacement into the graph, at all ticks.

        The past was not among the cases, so it is computed first in a probe. If any
        value of any tick would differ, or the graph has changed since the attempt, or
        the verdict is not `same`, this raises `CannotReplace` and changes nothing."""
        graph = self._graph
        if self.verdict != "same":
            raise CannotReplace(f"{self.node} is not replaced: {self}")
        if graph._tip != self._tip or graph.is_edited:
            raise CannotReplace("the graph has changed since this was tried. Try again")
        graph._begin_work()
        graph._clear_doubt()
        probed = graph.session.probe([("revise", self._commit)])
        graph.work._add(probed.events, probed.spent)
        for effect in probed.effects:
            if effect.node not in self._parts or effect.node == self.node.id:
                self._refuse(effect)
        graph._put(self._parts)
        try:
            graph._commit()
        except BaseException:
            graph.discard()
            raise

    def _refuse(self, effect):
        node = self._graph._expression(effect.node)
        before, after = (side and side.value for side in (effect.before, effect.after))
        name = node.name or f"operation {node.id}"
        raise CannotReplace(
            f"at tick {effect.tick} of the history, {name} is {before} and would be "
            f"{after}. The cases did not show that", (effect.tick, node, before, after))


class Substituting:
    """Replacing a part of the graph, as part of `Graph`."""

    def try_instead(self, old, new, cases, needed=None):
        """Try `new` in place of `old` on some cases, and return an `Attempt`.

        Each case is what `observe` takes. Together they are the ticks of an empty
        history, so a parameter begins with its start and keeps what a case gives it.
        `old` must have a value in as many of them as are `needed`, which is all
        unless you say so. The graph is not changed: operations that were written only
        for this leave it again and are kept by the attempt."""
        self._operand_row(old)
        if self._own(new).operation not in (*BINARY, NEGATE):
            raise ValueError(f"{new} computes nothing. Only an operation can replace another")
        if new.name is not None:
            raise ValueError(f"{new!r} has a name. A replacement gets that of what it replaces")
        if old.id in self._below([new.id]):
            raise ValueError(f"{new} reads what it would replace")
        cases = [self._given(case, {}) for case in cases]
        self._begin_work()
        parts = self._take_out(new)
        try:
            self._commit()
        except BaseException:
            self._put(parts)
            raise
        # The new operation takes the place of the old one, with its number and name.
        root = parts.pop(new.id) if new.id in parts else (self._declared[new.id],
                                                          self._rows[new.id])
        names = {key: value for key, value in self._declared[old.id].properties.items()
                 if key == NAME}
        parts[old.id] = (Declaration(root[0].label, names),
                         [self._use(use.target, OPERAND) for use in root[1]])
        read = {use.target for _, row in parts.values() for use in row} - set(parts)
        region = self._below([old.id], read)
        self._put(parts)
        edits, still_read = self._edits(), self._below([old.id])
        self.discard()
        tried = self.session.trial(region, edits, cases, [old.id],
                                   len(cases) if needed is None else needed)
        shown = []
        for given, seen in zip(cases, tried.seen):
            before, after = seen[old.id]
            is_same = before is not None and after is not None and encode(before) == encode(after)
            shown.append(Case({self._expression(id): value for id, value in given.items()},
                              before, after, is_same))
        unused = [id for id in tried.unused if id not in still_read]
        return Attempt(self, old, parts, tried, shown, unused)

    def _below(self, ids, but=()):
        """These and all that they read, without some and what only those read."""
        todo, found = list(ids), set()
        while todo:
            id = todo.pop()
            if id not in found and id not in but:
                found.add(id)
                todo += [use.target for use in self._rows.get(id, ())]
        return found

    def _take_out(self, new):
        """Remove what was added for the replacement alone, and return it by ID."""
        parts = {id for id in self._below([new.id]) if self._before.get(id, (True,))[0] is None
                 and self._declared[id].label not in (INPUT, PARAMETER)}
        readers = {}
        for id, row in self._rows.items():
            for use in row:
                readers.setdefault(use.target, set()).add(id)
        shared = [id for id in parts if readers.get(id, set()) - parts]
        parts -= self._below(shared)
        taken = {id: (self._declared.pop(id), self._rows.pop(id, None) or []) for id in parts}
        self._name_all()
        return taken

    def _put(self, parts):
        for id, (declaration, row) in parts.items():
            self._declare(id, declaration)
            if row:
                self._set_row(id, row)
