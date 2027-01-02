"""Sessions whose operations are Python functions."""

from dataclasses import dataclass, field
from typing import Callable, NamedTuple, Optional

from ._library import CAPACITY, Handle, call, optional
from .graph import Occurrence, Use, a_use, entry, occurrence

# What an operation can wait for, besides a use, which goes by its ID.
OBSERVATION = "observation"
DECLARATION = "declaration"


@dataclass(frozen=True)
class Role:
    """What all uses with one label mean."""

    # How many ticks back they read.
    delay: int = 0
    # Read only if `select` picks them.
    candidate: bool = False
    # The reader goes on while the input waits.
    accepts_pending: bool = False
    # The reader depends on the value alone, not on how it came about.
    value_only: bool = False


@dataclass(frozen=True)
class Operations:
    """What the graph computes. Every function must depend on its call alone.

    `version` is a digest that names the code and everything it reads. `methods`
    has the digest of how operations of a label are carried out, where that can
    differ. Neither may change while a session is open.
    """

    version: bytes
    run: Callable
    # Which candidates to read, as a list of use IDs. Without it, all.
    select: Optional[Callable] = None
    # What a call still waits for. It runs once this is empty.
    waits: Optional[Callable] = None
    roles: dict = field(default_factory=dict)
    methods: dict = field(default_factory=dict)
    encode: Callable = bytes
    decode: Callable = bytes
    # Labels of occurrences that wait until something is observed there. The
    # library knows this without asking, which `waits` takes a call for.
    observed: frozenset = frozenset()

    def raw(self):
        observed = {"observed": sorted(self.observed)} if self.observed else {}
        return {
            **observed,
            "version": self.version.hex(),
            "roles": {label: vars(role) for label, role in self.roles.items()},
            "methods": {label: method.hex() for label, method in self.methods.items()},
            "selects": self.select is not None, "waits": self.waits is not None}


class Input(NamedTuple):
    """One ordered input. `read` is value, before_start, blocked or pending."""

    use: Use
    read: str
    value: object
    # The provenance of the target, unless the role is `value_only`.
    history: Optional[bytes]


class Call(NamedTuple):
    node: Occurrence
    inputs: list
    # The value supplied for this occurrence at this tick, or None.
    observed: object
    # Whether the caller wants the change to end. A long operation asks now and
    # then and returns early with anything.
    is_stopped: Callable


class Result(NamedTuple):
    """Either a value or what the operation waits for."""

    value: object
    waits: Optional[list]
    cause: bytes
    provenance: Optional[bytes]


class Event(NamedTuple):
    """What happened to one operation, such as ran, same_cause or recalled."""

    tick: int
    node: int
    outcome: str
    cause: Optional[bytes]


class Amounts(NamedTuple):
    """Amounts of work. As a bound, None allows anything."""

    operations: Optional[int] = None
    reads: Optional[int] = None
    bytes: Optional[int] = None

    def raw(self):
        return {name: most for name, most in self._asdict().items() if most is not None}


class Spent(NamedTuple):
    """What the last call took. `logical` is what the answer takes, whatever was
    held already, and `physical` what was really done."""

    logical: Amounts
    physical: Amounts
    # Results newly put in doubt, and changes that were taken back.
    invalidated: int
    undone: int


class Status(NamedTuple):
    """Either a value or what is waited for."""

    value: object
    waits: Optional[list]


class Effect(NamedTuple):
    """An operation that would stand differently. None where there is no result."""

    tick: int
    node: int
    before: Optional[Status]
    after: Optional[Status]
    # Where the waiting afterwards starts, as ticks and occurrences, if that was asked.
    blockers: Optional[list] = None


class Probed(NamedTuple):
    """What some changes would do. All of them were taken back."""

    events: list
    effects: list
    results: list
    spent: Spent


class Tried(NamedTuple):
    """What came of trying a replacement."""

    #: accepted, rejected or insufficient. It is about the cases and nothing else.
    verdict: str
    #: What the evidence lacks, if it is insufficient.
    missing: object
    #: The first difference: its tick, and use or occurrence with its ID.
    difference: object
    #: For each tick, the values of what was watched, by occurrence: before and after.
    seen: list
    #: Occurrences of the replacement that nothing outside depends on.
    unused: list
    #: The edited graph. It is in the store and on no branch.
    commit: bytes


def events(raw):
    return [Event(tick, node, outcome, optional(cause)) for tick, node, outcome, cause in raw]


def places(raw):
    return None if raw is None else [tuple(place) for place in raw]


def spent(raw):
    return Spent(Amounts(**raw["logical"]), Amounts(**raw["physical"]), raw["invalidated"],
                 raw["undone"])


class Session(Handle):
    """Results of a graph over all observations so far."""

    def __init__(self, store, commit, operations, limit=1 << 20, remembered=1 << 24):
        """Follow a commit. `limit` bounds the operations one change examines, and
        `remembered` the bytes of old results held in case they are needed again."""
        self._start(operations, call(
            "session", store=store.number, commit=commit.hex(), operations=operations.raw(),
            limits={"operations": limit, "remembered": remembered}))

    @classmethod
    def resume(cls, store, name, operations, limit=1 << 20, remembered=1 << 24,
               capacity=CAPACITY):
        """Continue a session saved in the repository of this store, in any process.
        Results that are whole there hold at once. The next change or `settle`
        computes the rest."""
        session = cls.__new__(cls)
        session._start(operations, call(
            "resume", store=store.number, name=name, operations=operations.raw(),
            capacity=capacity,
            limits={"operations": limit, "remembered": remembered}))
        return session

    def _start(self, operations, number):
        super().__init__(number)
        self._operations = operations

    def _call(self, do, **fields):
        return call(do, session=self.number, **fields)

    def _answer(self, request):
        operations = self._operations

        def value(raw):
            return None if raw is None else operations.decode(bytes.fromhex(raw))

        inputs = [Input(a_use(raw), raw["read"], value(raw["value"]), optional(raw["history"]))
                  for raw in request["inputs"]]
        asked = Call(occurrence(request["node"]), inputs, value(request["observed"]),
                     lambda: self._call("is_stopped"))
        if request["ask"] == "run":
            return {"value": self._encode(operations.run(asked))}
        if request["ask"] == "select":
            return {"uses": list(operations.select(asked))}
        return {"waits": list(operations.waits(asked))}

    def _encode(self, value):
        raw = self._operations.encode(value)
        if not isinstance(raw, bytes):
            raise TypeError(f"encode gave a {type(raw).__name__}, not bytes")
        return raw.hex()

    def _change(self, do, **fields):
        return events(self._call(do, answer=self._answer, **fields))

    def _observed(self, values):
        return [{"node": node, "value": self._encode(value)}
                for node, value in dict(values).items()]

    def _replaced(self, tick, node, value):
        return {"tick": tick, "node": node,
                "value": None if value is None else self._encode(value)}

    def observe(self, values=()):
        """Start the next tick with these values, by occurrence. Like every change
        it says what happened to each operation that was looked at."""
        return self._change("observe", values=self._observed(values))

    def intervene(self, tick, node, value):
        """Put a value in place of a result."""
        return self._change("intervene", tick=tick, node=node, value=self._encode(value))

    def replace(self, values):
        """Put several values in place of results as one change, given as (tick,
        node, value). None takes one back. Nothing is computed with only some of
        them, and a refusal leaves none. Unless this session computes on demand,
        whatever is in doubt is computed first."""
        return self._change("replace", values=[self._replaced(*value) for value in values])

    def restore(self, tick, node):
        """Take an intervention back."""
        return self._change("intervene", tick=tick, node=node, value=None)

    def revise(self, commit):
        """Go on with another commit in the same store."""
        return self._change("revise", commit=commit.hex())

    def settle(self):
        """Compute whatever is not known yet, as after `resume`."""
        return self._change("settle")

    def demand(self, tick, nodes):
        """Compute what is not known yet of these at a tick, and what they need."""
        return self._change("demand", tick=tick, nodes=list(nodes))

    def configure(self, on_demand=None, logical=None, physical=None):
        """Work in another way from the next call on. What is None stays.

        `on_demand` lets a change only mark what it puts in doubt, until `demand`
        or `settle`. `logical` and `physical` are the most `Amounts` that each call
        may take. One that needs more is refused and changes nothing."""
        bounds = {name: work.raw() for name, work in
                  (("logical", logical), ("physical", physical)) if work is not None}
        self._call("configure", on_demand=on_demand, **bounds)

    def spent(self):
        """What the last change took, also if it was refused."""
        return spent(self._call("spent"))

    def probe(self, steps, tick=None, nodes=(), blockers=False):
        """Try some changes together, and take them back. A step is ("observe",
        values), ("replace", (tick, node, value)) or ("revise", commit). `nodes`
        are read at a tick, or at the last one. Whatever is in doubt is computed
        first, and that stays. With `blockers`, each effect that waits says for what."""
        write = {"observe": self._observed, "replace": lambda new: self._replaced(*new),
                 "revise": bytes.hex}
        raw = self._call("probe", answer=self._answer, tick=tick, nodes=list(nodes),
                         blockers=blockers,
                         steps=[{name: write[name](what)} for name, what in steps])
        return Probed(
            events(raw["events"]),
            [Effect(one["tick"], one["node"], self._status(one["before"]),
                    self._status(one["after"]), places(one.get("blockers")))
             for one in raw["effects"]],
            [self._result(one) for one in raw["results"]], spent(raw["spent"]))

    def trial(self, region, edits, cases, watched=(), needed=0):
        """Try edits that replace a region. Both graphs run on the same cases, which
        are ticks of an empty history with the values observed at each, and every
        result outside the region is compared, and what is watched. This session
        stays as it is, and its store is busy meanwhile.

        Agreement is enough only if each use of the region and everything watched had
        a value in as many ticks as are `needed`."""
        raw = self._call("trial", answer=self._answer, region=list(region),
                         edits=[edit.raw() for edit in edits], cases=[self._observed(case) for case in cases], watched=list(watched),
                         needed=needed)
        decode = self._operations.decode

        def value(side):
            return None if side is None else decode(bytes.fromhex(side))

        difference = raw["difference"] and (raw["difference"][0], *raw["difference"][1])
        seen = [{node: (value(before), value(after)) for node, before, after in tick}
                for tick in raw["seen"]]
        return Tried(raw["verdict"], raw["missing"], difference, seen, raw["unused"],
                     bytes.fromhex(raw["commit"]))

    def blockers(self, tick, node):
        """Where the waiting of an operation starts, as ticks and occurrences."""
        return places(self._call("blockers", tick=tick, node=node))

    def replaced(self, nodes):
        """Where a value was put in place of the result of these occurrences, as ticks
        and occurrences. A result in doubt is not listed."""
        return places(self._call("replaced", nodes=list(nodes)))

    def _status(self, raw):
        if raw is None:
            return None
        value = raw["value"]
        return Status(None if value is None else self._operations.decode(bytes.fromhex(value)),
                      raw["waits"])

    def _result(self, raw):
        if raw is None:
            return None
        return Result(*self._status(raw), bytes.fromhex(raw["cause"]), optional(raw["provenance"]))

    def results(self, tick, nodes):
        """The result of each occurrence at a tick, or None where none is known."""
        found = self._call("results", tick=tick, nodes=list(nodes))
        return [self._result(raw) for raw in found]

    def result(self, tick, node):
        return self.results(tick, [node])[0]

    @property
    def commit(self):
        return bytes.fromhex(self._call("describe_session")["commit"])

    @property
    def ticks(self):
        return self._call("describe_session")["ticks"]

    def save(self, name, capacity=CAPACITY, store=None):
        """Save under a name, in the repository of the store, or of another one. Whatever
        commit the session followed has to be on a branch there. `capacity` bounds the
        bytes of results that all sessions of the repository keep together.

        From then on it keeps this place and this name. Another one is refused as
        `Stale`, and so is a name that somebody else has saved under. `copy` gives a
        session that can have a name of its own."""
        named = {} if store is None else {"store": store.number}
        self._call("save", name=name, capacity=capacity, **named)

    @property
    def last_saved(self):
        """What `Store.saved` gives if nobody has saved this session since it did, or
        None if it never was."""
        return entry(self._call("describe_session")["saved"])

    def copy(self):
        """Another session on the same store that was told the same, and is saved
        nowhere. It takes every result that this one holds, so nothing runs. What is in
        doubt here is in doubt there. If this one was opened, what it was told is read
        from that file."""
        other = type(self).__new__(type(self))
        other._start(self._operations, self._call("copy", answer=self._answer))
        return other

    def stop(self):
        """End the change that is running, from another thread or an operation.
        Without one this does nothing, also to a change that begins later."""
        self._call("stop")
