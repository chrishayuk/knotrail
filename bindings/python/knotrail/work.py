"""What happened in a change, as the engine reports it."""

from collections import Counter
from typing import NamedTuple

from .expression import Expression

# How a result can be found instead of computed, as `Trace::reused` counts it.
REUSED = ("same_cause", "new_provenance", "unread", "remembered", "recalled")


class Waiting(Exception):
    """There is no value, because something was not given. `node` and `tick` say
    what waits, and `inputs` what for. Nothing is lost: give it, and it runs."""

    def __init__(self, node, tick, inputs):
        names = ", ".join(str(one) for one in inputs)
        super().__init__(f"{node} at tick {tick} waits for {names}")
        self.node, self.tick, self.inputs = node, tick, inputs


class UnknownName(LookupError):
    """The graph has no input or parameter of this name."""


class Event(NamedTuple):
    """What happened to one operation: ran, replaced, suspended (it waits), or one
    of the ways to be kept: same_cause, new_provenance, unread, remembered, recalled."""

    tick: int
    node: Expression
    outcome: str


class Work:
    """What a call on a `Graph` did, in all changes that it took."""

    def __init__(self, graph):
        self._graph = graph
        self._events = []
        #: Operations that the engine looked at.
        self.examined = 0
        #: Uses that it looked at, counted once for each operation examined.
        self.reads = 0
        #: Results that the change put in doubt.
        self.invalidated = 0

    def _add(self, events, spent):
        self._events += events
        self.examined += spent.logical.operations
        self.reads += spent.logical.reads
        self.invalidated += spent.invalidated

    def _count(self, *outcomes):
        counts = Counter(event.outcome for event in self._events)
        return sum(counts[outcome] for outcome in outcomes)

    @property
    def ran(self):
        """Operations that ran."""
        return self._count("ran")

    @property
    def reused(self):
        """Operations whose result was found instead of computed."""
        return self._count(*REUSED)

    @property
    def events(self):
        """What happened to each operation, by change, tick and operation."""
        return [Event(event.tick, self._graph._expression(event.node), event.outcome)
                for event in self._events]

    def __repr__(self):
        return f"<Work: examined {self.examined}, ran {self.ran}, reused {self.reused}>"


class Change(NamedTuple):
    """How a result would differ. None where there is none, or where it waits."""

    tick: int
    node: Expression
    before: object
    after: object


class Trial(NamedTuple):
    """What a probe found. All of it was taken back."""

    #: The value that was asked for, or None if it would wait.
    value: object
    #: Every result that would differ.
    changes: list
    work: Work
