"""Sessions whose operations are Python functions."""

from dataclasses import dataclass, field
from typing import Callable, NamedTuple, Optional

from ._library import CAPACITY, Handle, call, optional
from .graph import Occurrence, Use, a_use, occurrence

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

    def raw(self):
        return {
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
        events = self._call(do, answer=self._answer, **fields)
        return [Event(tick, node, outcome, optional(cause))
                for tick, node, outcome, cause in events]

    def observe(self, values=()):
        """Start the next tick with these values, by occurrence. Like every change
        it says what happened to each operation that was looked at."""
        return self._change("observe", values=[
            {"node": node, "value": self._encode(value)} for node, value in dict(values).items()])

    def intervene(self, tick, node, value):
        """Put a value in place of a result."""
        return self._change("intervene", tick=tick, node=node, value=self._encode(value))

    def restore(self, tick, node):
        """Take an intervention back."""
        return self._change("intervene", tick=tick, node=node, value=None)

    def revise(self, commit):
        """Go on with another commit in the same store."""
        return self._change("revise", commit=commit.hex())

    def settle(self):
        """Compute whatever is not known yet, as after `resume`."""
        return self._change("settle")

    def results(self, tick, nodes):
        """The result of each occurrence at a tick, or None where none is known."""
        def result(raw):
            value = None if raw["value"] is None else self._operations.decode(
                bytes.fromhex(raw["value"]))
            return Result(value, raw["waits"], bytes.fromhex(raw["cause"]),
                          optional(raw["provenance"]))

        found = self._call("results", tick=tick, nodes=list(nodes))
        return [None if raw is None else result(raw) for raw in found]

    def result(self, tick, node):
        return self.results(tick, [node])[0]

    @property
    def commit(self):
        return bytes.fromhex(self._call("describe_session")["commit"])

    @property
    def ticks(self):
        return self._call("describe_session")["ticks"]

    def save(self, name, capacity=CAPACITY):
        """Save under a name, in the repository of the store. Whatever commit the session
        followed has to be on a branch there. `capacity` bounds the bytes of results that
        all sessions of the repository keep together."""
        self._call("save", name=name, capacity=capacity)

    def stop(self):
        """End the change that is running, from another thread or an operation.
        Without one this does nothing, also to a change that begins later."""
        self._call("stop")
