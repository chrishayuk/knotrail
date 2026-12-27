"""Trying another formula in place of a part of a `Graph`.

The engine runs both graphs on cases that the caller supplies, and compares them.
What agrees there can differ elsewhere, so nothing here says more than that.
"""

from typing import NamedTuple

from .arithmetic import BINARY, INPUT, NAME, NEGATE, OPERAND, PARAMETER, encode, whole
from .edits import edits_from, replaced
from .errors import OperationRefused
from .graph import Declaration
from .turns import in_turn

VERDICTS = {"accepted": "same", "rejected": "different", "insufficient": "not enough"}
MOST = (1 << 64) - 1


class CannotReplace(Exception):
    """A replacement was not applied, and the graph is as it was. If that is because
    the history would differ, `tick` and `node` say where first, and `before` and
    `after` what the value is and would be, or None where it waits. If a value that
    was put in place hides whether it would, they say where first, with no values."""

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
    #: None if both wait for the same inputs: no difference, and nothing compared.
    is_same: object
    #: The inputs that each of them waits for.
    waits_before: list
    waits_after: list


def listed(things):
    things = [str(thing) for thing in things]
    return " and ".join([", ".join(things[:-1])] * (len(things) > 1) + things[-1:])


def at_ticks(ticks):
    return f"at tick{'s' * (len(ticks) != 1)} {listed(ticks)}"


def differing(before, after, waits_before, waits_after):
    """How two sides differ, in words that follow what they are about."""
    now = f"waits for {listed(waits_before)}" if waits_before else f"is {before}"
    then = f"wait for {listed(waits_after)}" if waits_after else f"be {after}"
    return f"{now} and would {then}"


class Attempt:
    """What came of trying a replacement. It holds for these cases and says nothing
    about others. `print` shows how many they were."""

    def __init__(self, graph, node, region, parts, edits, tried, cases, unused):
        self._graph, self._tip, self._parts, self._edits = graph, graph._tip, parts, edits
        self._region, self._commit, self._unused = region, tried.commit, unused
        #: What would be replaced.
        self.node = node
        #: same, different or not enough. It is same if in all cases every result had
        #: the same bits or waited for the same, except those inside what is replaced.
        self.verdict = VERDICTS[tried.verdict]
        if any(case.is_same is False for case in cases):
            self.verdict = "different"  # The engine does not compare what is waited for.
        #: What the engine says is lacking, if it was not enough.
        self.missing = tried.missing if self.verdict == "not enough" else None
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
        said = f"same in {same.count(True)} of {len(same)} case{'s' * (len(same) != 1)} tried"
        if None in same:
            at, more = same.index(None), same.count(None) - 1
            said += f", case {at} waits for {listed(self.cases[at].waits_before)}"
            said += f" and {more} more wait{'s' * (more == 1)}" * (more > 0)
        if False in same:
            case = self.cases[same.index(False)]
            said += f", different in case {same.index(False)}"
            if case.waits_before or case.waits_after:
                said += f", where it {differing(*case[1:3], *case[4:])}"
        elif self.verdict == "different":
            said += ", different in what reads it"
        return said

    def __repr__(self):
        return f"<Attempt: {self}>"

    def apply(self):
        """Put the replacement into the graph, at all ticks.

        The past was not among the cases, so it is computed first in a probe. If any
        value of any tick would differ or wait for other inputs, or a value that was
        put in place by `change` hides whether it would, or the graph has changed since
        the attempt, or the verdict is not `same`, this raises `CannotReplace` and
        changes nothing."""
        self._graph._apply(self)

    def _apply(self):
        graph = self._graph
        if self.verdict != "same":
            raise CannotReplace(f"{self.node} is not replaced: {self}")
        if graph._tip != self._tip or graph.is_edited:
            raise CannotReplace("the graph has changed since this was tried. Try again")
        graph._begin_work()
        graph._set_up()
        graph._clear_doubt()
        for effect in self._probe([("revise", self._commit)]):
            if effect.node not in self._parts or effect.node == self.node.id:
                self._compare(effect)
        self._look_behind()
        graph._follow(self._commit, self._edits, *graph._with_parts(self._parts))

    def __reduce_ex__(self, _):
        raise TypeError("an attempt belongs to its graph and cannot be copied. "
                        "`fork()` copies the graph, and it can be tried there again")

    def _probe(self, steps):
        probed = self._graph.session.probe(steps, blockers=True)
        self._graph.work._add(probed.events, probed.spent)
        return probed.effects

    def _compare(self, effect):
        graph, waits = self._graph, self._waits(effect)
        if waits[0] and waits[0] == waits[1]:
            return
        node = graph._expression(effect.node)
        before, after = effect.before.value, effect.after.value
        names = ([graph._expression(id) for _, id in sorted(side)] for side in waits)
        raise CannotReplace(
            f"at tick {effect.tick} of the history, {self._called(effect.node)} "
            f"{differing(before, after, *names)}. The cases did not show that",
            (effect.tick, node, before, after))

    def _look_behind(self):
        """Refuse if values that were put in place of results hide a difference."""
        # An input or parameter that was changed is what the history is about, and hides
        # nothing. Both sides compute from it.
        declared = self._graph._declared
        put = self._graph.session.replaced(sorted(
            id for id in self._region if declared[id].label not in (INPUT, PARAMETER)))
        own = [tick for tick, id in put if id == self.node.id]
        if own:
            raise CannotReplace(
                f"a value was put in place of {self._called(self.node.id)} {at_ticks(own)}, "
                "so what it computes there cannot be compared. Take it back with `restore`, "
                "here or in a `fork`, and it can", (own[0], self.node, None, None))
        if not put:
            return
        # Inside what is replaced. Without these values, would the two still agree?
        names = listed(self._called(id) for id in sorted({id for _, id in put}))
        ticks = at_ticks(sorted({tick for tick, _ in put}))
        said = f"a value was put in place of {names} {ticks}"
        back = [("replace", (tick, id, None)) for tick, id in put]
        try:
            old, new = self._behind(back), self._behind(back + [("revise", self._commit)])
        except OperationRefused as refusal:
            raise CannotReplace(
                f"{said}, and without it an operation is refused: {refusal}. "
                "So the history cannot be compared",
                (put[0][0], self.node, None, None)) from refusal
        hidden = sorted(tick for tick in {**old, **new} if old.get(tick) != new.get(tick))
        if hidden:
            raise CannotReplace(
                f"{said}, and only that lets the history agree {at_ticks(hidden)}. Take it back with "
                "`restore`, here or in a `fork`, to compare them",
                (hidden[0], self.node, None, None))

    def _waits(self, effect):
        """The inputs waited for before and after. If they are the same, only the way
        there differs, which is no difference."""
        held = self._graph.session
        before = effect.before is not None and effect.before.waits is not None
        return [set(held.blockers(effect.tick, effect.node) if before else ()),
                set(effect.blockers or ())]

    def _behind(self, steps):
        """What would stand otherwise in place of what is replaced, by tick."""
        found = {}
        for effect in self._probe(steps):
            before, after = self._waits(effect)
            if effect.node == self.node.id and not (after and before == after):
                value = effect.after.value
                found[effect.tick] = (None if value is None else encode(value), after)
        return found

    def _called(self, id):
        return self._graph._expression(id).name or f"operation {id}"


class Substituting:
    """Replacing a part of the graph, as part of `Graph`."""

    @in_turn
    def _apply(self, attempt):
        attempt._apply()

    @in_turn
    def try_instead(self, old, new, cases, needed=None):
        """Try `new` in place of `old` on some cases, and return an `Attempt`.

        Each case is what `observe` takes. Together they are the ticks of an empty
        history, so a parameter begins with its start and keeps what a case gives it.
        `old` must have a value in as many of them as are `needed`, which is all
        unless you say so, and at least 1. The graph is not changed: operations that
        were written only for this leave it again and are kept by the attempt."""
        self._operand_row(old)
        if self._own(new).operation not in (*BINARY, NEGATE):
            raise ValueError(f"{new} computes nothing. Only an operation can replace another")
        if new.name is not None:
            raise ValueError(f"{new!r} has a name. A replacement gets that of what it replaces")
        if old.id in self._below([new.id], self._rows):
            raise ValueError(f"{new} reads what it would replace")
        cases = [self._given(case, {}) for case in cases]
        needed = whole(max(len(cases), 1) if needed is None else needed, "needed", 1, MOST)
        self._begin_work()
        graph, parts = (self._declared, self._rows), self._only_for(new)
        # They leave the graph, and come back only if it is refused without them.
        self._install(*replaced(*graph, dict.fromkeys(parts, (None, None))))
        try:
            self._commit()
        except BaseException:
            self._install(*graph)
            raise
        # The new operation takes the place of the old one, with its number and name.
        root = parts.pop(new.id) if new.id in parts else (self._declared[new.id],
                                                          self._rows[new.id])
        names = {key: value for key, value in self._declared[old.id].properties.items()
                 if key == NAME}
        parts[old.id] = (Declaration(root[0].label, names),
                         [self._use(use.target, OPERAND) for use in root[1]])
        read = {use.target for _, row in parts.values() for use in row} - set(parts)
        region = self._below([old.id], self._rows, read)
        declared, rows = self._with_parts(parts)
        before = {id: (self._declared.get(id), self._rows.get(id)) for id in parts}
        edits, still_read = edits_from(before, declared, rows), self._below([old.id], rows)
        tried = self.session.trial(region, edits, cases, [old.id], needed)
        shown = []
        inputs = [[id for id in sorted(self._below([old.id], held))
                   if known[id].label == INPUT]
                  for known, held in ((self._declared, self._rows), (declared, rows))]
        for given, seen in zip(cases, tried.seen):
            before, after = seen[old.id]
            # In an empty history, whatever reads an input without a value waits for it.
            waits = [[self._expression(id) for id in side if id not in given] for side in inputs]
            if before is None and after is None:
                is_same = None if waits[0] == waits[1] else False
            else:
                is_same = None not in (before, after) and encode(before) == encode(after)
            shown.append(Case({self._expression(id): value for id, value in given.items()},
                              before, after, is_same, *waits))
        unused = [id for id in tried.unused if id not in still_read]
        return Attempt(self, old, region, parts, edits, tried, shown, unused)

    @staticmethod
    def _below(ids, rows, but=()):
        """These and all that they read, without some and what only those read."""
        todo, found = list(ids), set()
        while todo:
            id = todo.pop()
            if id not in found and id not in but:
                found.add(id)
                todo += [use.target for use in rows.get(id, ())]
        return found

    def _only_for(self, new):
        """What was added for the replacement alone, by ID."""
        parts = {id for id in self._below([new.id], self._rows)
                 if self._before.get(id, (True,))[0] is None
                 and self._declared[id].label not in (INPUT, PARAMETER)}
        readers = {}
        for id, row in self._rows.items():
            for use in row:
                readers.setdefault(use.target, set()).add(id)
        shared = [id for id in parts if readers.get(id, set()) - parts]
        parts -= self._below(shared, self._rows)
        return {id: (self._declared[id], self._rows.get(id, [])) for id in parts}

    def _with_parts(self, parts):
        return replaced(self._declared, self._rows, parts)
