"""`Graph`: arithmetic that the engine runs, keeps and lets you change.

A layer over `Store` and `Session`, which stay reachable as `Graph.store` and
`Graph.session`. It decides nothing about running: every count, refusal and result
is the engine's. A change made through those two is not seen by the `Graph`.
"""

import contextlib
import threading
from collections.abc import Mapping

from . import arithmetic
from .arithmetic import (
    BEFORE, INPUT, NAME, NUMBER, OPERAND, OPERATIONS, PARAMETER, START, VALUE, exact, finite,
    whole)
from .edits import edits_from, names_in, replaced
from .expression import Expression
from .graph import Declaration, Store, Use
from .history import Files
from .session import Amounts, Session
from .substitution import Substituting
from .turns import in_turn
from .work import Change, Trial, UnknownName, Waiting, Work

# What `Session` allows too: operations examined in one pass, and bytes of
# superseded results that are held.
LIMIT, REMEMBERED = 1 << 20, 1 << 24
GIVEN = (INPUT, PARAMETER)
RAISE = object()
# The largest amount that a request can name.
MOST = (1 << 64) - 1


class Graph(Files, Substituting):
    """A graph of arithmetic on 64-bit floats, with every value it ever had.

    Time goes in ticks. `run` works on the last one and `observe` starts the next.
    Edits to the graph apply to all ticks, and wait until something is run or read,
    or until `commit`.
    """

    def __init__(self, *, limit=LIMIT, remembered=REMEMBERED):
        """`limit` is the most operations that one pass may examine, and
        `remembered` the bytes of old results held in case they are needed again."""
        self.store, self.session = Store(), None
        self._lock = threading.RLock()
        #: What the last call that changed or computed something did. A read that has
        #: to compute is one too. A read that finds its result leaves this as it is.
        self._begin_work()
        self._limits = {"limit": whole(limit, "limit", 0, MOST),
                        "remembered": whole(remembered, "remembered", 0, MOST)}
        self._bounds = Amounts()
        self._is_on_demand = self._has_doubt = False
        # The bounds and the mode that the session is known to have.
        self._set = None
        # The graph with all edits, by ID, and how each edited part was before.
        self._declared, self._rows, self._before = {}, {}, {}
        # A commit that the session is about to follow: its digest, its edits, and
        # how the edited parts are in it.
        self._pending = None
        # An edit that has begun, see `_edit`.
        self._editing = None
        self._names, self._expressions = {}, {}
        self._last_node = self._last_use = 0
        self._start_files()

    # Building

    @in_turn
    def input(self, name):
        """A number that is given at each tick. What depends on it waits until then."""
        return self._add(INPUT, {NAME: self._new_name(name)})

    @in_turn
    def parameter(self, name, start=0.0):
        """A number that stays what it was at the tick before, unless it is given.
        It begins with `start`."""
        properties = {NAME: self._new_name(name), START: finite(start)}
        return self._add(PARAMETER, properties, [self._use(self._last_node + 1, BEFORE)])

    @in_turn
    def number(self, value):
        """A number written into the graph. Arithmetic does this by itself."""
        return self._add(NUMBER, {VALUE: finite(value)})

    @in_turn
    def _operation(self, label, *operands):
        operands = [self._operand(operand) for operand in operands]
        return self._add(label, {}, [self._use(operand.id, OPERAND) for operand in operands])

    def _operand(self, operand):
        return self._own(operand) if isinstance(operand, Expression) else self.number(operand)

    def _add(self, label, properties, row=()):
        self._last_node += 1
        id = self._last_node
        self._edit(id, Declaration(label, properties), row or None)
        return self._expression(id)

    def _use(self, target, label):
        self._last_use += 1
        return Use(self._last_use, target, label)

    def _new_name(self, name):
        if not isinstance(name, str) or not name:
            raise TypeError("a name is a text that is not empty")
        if name in self._names:
            raise ValueError(f"there is something called {name} already")
        return name

    # Changing the graph

    @in_turn
    def _name(self, node, name):
        self._new_name(name)
        self._redeclare(node, NAME, name)

    @in_turn
    def set_number(self, node, value):
        """Write another number in place of one that is part of the graph, also of
        what a parameter starts with."""
        which = {NUMBER: VALUE, PARAMETER: START}.get(self._declaration(node).label)
        if which is None:
            raise ValueError(f"{node} is no number in the graph")
        self._redeclare(node, which, finite(value))

    @in_turn
    def set_operands(self, node, *operands):
        """Let an operation read these instead, in this order."""
        row = self._operand_row(node)
        if len(operands) != len(row):
            raise ValueError(f"{node.operation} reads {len(row)}, not {len(operands)}")
        operands = [self._operand(operand) for operand in operands]
        self._set_row(node, [
            use if use.target == operand.id else Use(use.id, operand.id, OPERAND)
            for use, operand in zip(row, operands)])

    @in_turn
    def swap(self, node):
        """Exchange the two operands of an operation. That is another graph, whether
        or not the result is the same."""
        row = self._operand_row(node)
        if len(row) != 2:
            raise ValueError(f"{node.operation} does not read two operands")
        self._set_row(node, row[::-1])

    def _set_row(self, node, row):
        self._edit(node.id, self._declared[node.id], row)

    @in_turn
    def remove(self, node):
        """Take an operation out that nothing reads. As long as this graph is open its
        number is not used again."""
        self._own(node)
        readers = [id for id, row in self._rows.items() if id != node.id
                   and any(use.target == node.id for use in row)]
        if readers:
            raise ValueError(f"{self._expression(readers[0])!r} reads {node!r}")
        self._edit(node.id, None, None)

    def _operand_row(self, node):
        if self._declaration(node).label not in (*arithmetic.BINARY, arithmetic.NEGATE):
            raise ValueError(f"{node} has no operands")
        return self._rows[node.id]

    def _redeclare(self, node, key, value):
        old = self._declaration(node)
        new = Declaration(old.label, {**old.properties, key: value})
        self._edit(node.id, new, self._rows.get(node.id))

    def _edit(self, id, declaration, row):
        """Let an operation be this, or let it go. Once it is noted it happens, also if
        an interrupt ends this: the next call begins with it."""
        old = self._declared.get(id)
        self._before.setdefault(id, (old, self._rows.get(id)))
        try:
            self._editing = (id, declaration, row, old and old.properties.get(NAME))
            self._finish_edit()
        finally:
            self._finish_edit()  # Does nothing unless that was interrupted.

    def _finish_edit(self):
        """Every step can be taken twice."""
        if self._editing is None:
            return
        id, declaration, row, old_name = self._editing
        for held, new in ((self._declared, declaration), (self._rows, row)):
            if new is None:
                held.pop(id, None)
            else:
                held[id] = new
        name = declaration and declaration.properties.get(NAME)
        if old_name != name:
            self._names.pop(old_name, None)
        if name is not None:
            self._names[name] = id
        self._editing = None

    @property
    @in_turn
    def is_edited(self):
        """Whether edits wait to be committed."""
        return bool(self._edits())

    def _edits(self):
        """What has changed since the last commit."""
        return edits_from(self._before, self._declared, self._rows)

    def _install(self, declared, rows):
        """Take another graph in one step, so that an interrupt cannot leave a half."""
        names = names_in(declared)
        self._declared, self._rows, self._names = declared, rows, names

    @in_turn
    def commit(self):
        """Apply the edits to all ticks, and run what they affect. If that is refused
        the edits stay as they are, to be changed or discarded, and results stay those
        of the last commit. Returns the digest of the graph."""
        self._begin_work()
        self._commit()
        return self._tip

    def _commit(self):
        self._set_up()
        edits = self._edits()
        if edits or self._tip is None:
            tip = self.store.commit(edits, parents=[self._tip] if self._tip else [])
            self._follow(tip, edits, self._declared, self._rows)
        self._before = {}

    def _follow(self, tip, edits, declared, rows):
        """Let the session go on with a commit, whose graph is this."""
        self._pending = (tip, edits, declared, rows)
        if self.session:
            self._took(self.session.revise(tip))
        else:
            self._open(Session(self.store, tip, OPERATIONS, **self._limits))
        self._note_followed()

    def _catch_up(self):
        """Finish what an interrupt may have left."""
        self._finish_edit()
        self._note_followed()

    def _note_followed(self):
        """Note the last commit if the session follows it. An interrupt can end this
        too, so every step can be taken twice, and nothing is edited before."""
        if self._pending is None:
            return
        tip, edits, declared, rows = self._pending
        if self.session is not None and self.session.commit == tip:
            if self._tip != tip:
                self._note_commit(tip, edits)
            self._install(declared, rows)
            self._before = {}
        self._pending = None

    def _open(self, session):
        self._set, self.session = None, session
        self._set_up()

    def _set_up(self):
        """Give the session its bounds and mode if it may have others."""
        wanted = (self._is_on_demand, self._bounds)
        if self.session and self._set != wanted:
            self._set = None
            self.session.configure(on_demand=wanted[0], logical=wanted[1])
            self._set = wanted

    @in_turn
    def discard(self):
        """Forget the edits since the last commit."""
        self._install(*replaced(self._declared, self._rows, self._before))
        self._before = {}

    def _name_all(self):
        self._names = names_in(self._declared)

    # Running

    def _begin_work(self):
        self.work = Work(self)
        self._is_read = False

    @in_turn
    def run(self, node, values=None, /, **named):
        """The value of an operation at the last tick, with these inputs and
        parameters given there. The first call starts the first tick. A later one
        replaces what was given before, all values together or none, and runs what
        depends on them."""
        given = self._given(values, named)
        self._own(node)
        self._begin_work()
        self._commit()
        if not self.session.ticks:
            self._took(self.session.observe(given))
        elif given:
            self._replace(self.session.ticks - 1, given)
        return self._value(node, self.session.ticks - 1)

    @in_turn
    def observe(self, values=None, /, **named):
        """Start the next tick with these inputs and parameters, and return its
        number. Inputs that are left out are waited for. Parameters stay."""
        given = self._given(values, named)
        self._begin_work()
        self._commit()
        tick = self.session.ticks
        self._took(self.session.observe(given))
        return tick

    @in_turn
    def change(self, tick, values=None, /, **named):
        """Put values in place of what was given or computed at a tick, past ones
        too, all of them or none. What follows from them runs again."""
        given = self._given(values, named, is_any=True)
        self._begin_work()
        self._commit()
        self._replace(whole(tick, "a tick", 0, MOST), given)

    @in_turn
    def restore(self, tick, *nodes):
        """Take back what `change` or `run` put in place at a tick."""
        self._begin_work()
        self._commit()
        self._replace(whole(tick, "a tick", 0, MOST), {self._own(node).id: None for node in nodes})

    def _replace(self, tick, given):
        if len(given) == 1:
            [(node, value)] = given.items()
            self._took(self.session.intervene(tick, node, value) if value is not None
                       else self.session.restore(tick, node))
        elif given:
            if not self._is_on_demand:
                self._clear_doubt()
            self._took(self.session.replace([(tick, *pair) for pair in given.items()]))

    def _clear_doubt(self):
        if self._has_doubt or self._is_on_demand:
            self._settle()

    def _settle(self):
        self._took(self.session.settle())
        self._has_doubt = self._is_on_demand

    def _took(self, events):
        self.work._add(events, self.session.spent())

    def _given(self, values, named, is_any=False):
        """Numbers by ID. Names and expressions can both be keys."""
        given = {}
        for key, value in [*pairs(values), *named.items()]:
            node = self[key] if isinstance(key, str) else self._own(key)
            if not is_any and node.operation not in GIVEN:
                raise ValueError(f"{node} is computed. `change` can replace it")
            if node.id in given:
                raise ValueError(f"{node} is given twice")
            given[node.id] = exact(value)
        return given

    # Reading

    @in_turn
    def value(self, node, tick=None, *, default=RAISE):
        """The value at a tick, or at the last one. What is not known yet is computed.
        If an input is missing this gives the default, or raises `Waiting` without
        one. Everything else that goes wrong is raised in both cases."""
        self._own(node)
        self._ready()
        return self._value(node, self._last(tick), default)

    @in_turn
    def result(self, node, tick=None):
        """The engine's record: value, what it waits for, cause and provenance."""
        self._own(node)
        self._ready()
        return self._result(node, self._last(tick))

    @in_turn
    def values(self, node):
        """The value at every tick, None where it waits."""
        self._own(node)
        self._ready()
        return [self._result(node, tick).value for tick in range(self.session.ticks)]

    @in_turn
    def waits_for(self, node, tick=None):
        """The inputs at a tick that a result waits for. Empty if it has a value."""
        self._own(node)
        self._ready()
        tick = self._last(tick)
        self._result(node, tick)
        return self._blockers(node, tick)

    def _ready(self):
        if self._tip is None or self._before:
            self._begin_work()
            self._commit()
        else:
            self._set_up()
            self._is_read = True

    def _last(self, tick):
        return max(self.session.ticks - 1, 0) if tick is None else whole(tick, "a tick", 0, MOST)

    def _result(self, node, tick):
        result = self.session.result(tick, node.id)
        if result is None:
            if self._is_read:
                self._begin_work()
            self._took(self.session.demand(tick, [node.id]))
            result = self.session.result(tick, node.id)
        return result

    def _value(self, node, tick, default=RAISE):
        result = self._result(node, tick)
        if result.waits is not None:
            if default is not RAISE:
                return default
            raise Waiting(node, tick, self._blockers(node, tick))
        return result.value

    def _blockers(self, node, tick):
        places = self.session.blockers(tick, node.id)
        return [self._expression(id) for _, id in places]

    @property
    @in_turn
    def ticks(self):
        """How many ticks there are."""
        return self.session.ticks if self.session else 0

    # Trying

    @in_turn
    def probe(self, node, values=None, /, *, tick=None, **named):
        """What the value of an operation at a tick would be with these values there,
        and everything else that would differ. All of it is taken back. With the
        number of the next tick, it is as if that were observed.

        `tick` is always the time. A value for an input of that name goes into
        `values`, by its expression."""
        given = self._given(values, named, is_any=True)
        if tick is not None and self._names.get("tick", None) not in (None, *given):
            raise ValueError("tick is the time here, and this graph has something else called "
                             "tick. Give that a value too, as {expression: value}")
        self._own(node)
        self._begin_work()
        self._commit()
        self._clear_doubt()
        ticks = self.session.ticks
        tick = self._last(tick)
        steps = [("replace", (tick, *pair)) for pair in given.items()]
        if tick == ticks:
            # What is computed cannot be observed, but it can be replaced then.
            seen = {id: value for id, value in given.items()
                    if self._declared[id].label in GIVEN}
            steps = [("observe", seen)] + [step for step in steps if step[1][1] not in seen]
        probed = self.session.probe(steps, tick, [node.id])
        work = Work(self)
        work._add(probed.events, probed.spent)
        [result] = probed.results
        changes = [Change(effect.tick, self._expression(effect.node),
                          effect.before and effect.before.value,
                          effect.after and effect.after.value) for effect in probed.effects]
        return Trial(result and result.value, changes, work)

    # How to work

    @contextlib.contextmanager
    def on_demand(self):
        """Inside this, a change only marks what it puts in doubt. Reading a value
        computes what that needs. At the end the rest is computed, unless an error
        ends the block: then it is computed when it is read."""
        before = self._is_on_demand
        # Said twice at the end, since an interrupt can come before the first.
        try:
            try:
                self._has_doubt = self._is_on_demand = True
                with self._lock:
                    self._set_up()
                yield self
            finally:
                self._is_on_demand = before
        finally:
            self._is_on_demand = before
            with self._lock:
                self._set_up()
        if not before and self.session:
            self.settle()

    @in_turn
    def settle(self):
        """Compute everything that is not known yet, at every tick."""
        self._begin_work()
        self._commit()
        self._settle()

    @in_turn
    def budget(self, operations=None, reads=None, bytes=None):
        """The most that each change may take from now on, whatever is held already:
        operations examined, uses read and bytes of results. None allows any amount.
        A change that needs more raises `OutOfBudget` and changes nothing."""
        most = Amounts(operations, reads, bytes)._asdict()
        self._bounds = Amounts(**{kind: amount if amount is None else whole(amount, kind, 0, MOST)
                                  for kind, amount in most.items()})
        self._set_up()

    def stop(self):
        """End the change that is running, from another thread. It raises `Stopped`
        and changes nothing. Without one this does nothing."""
        if self.session:
            self.session.stop()

    # Finding

    @in_turn
    def __getitem__(self, name):
        """The operation with this name. In a fork, also the one that an expression
        of the graph it came from stands for, if neither has changed it since."""
        if isinstance(name, Expression):
            return self._shared(name)
        if name not in self._names:
            known = ", ".join(sorted(self._names)) or "none"
            raise UnknownName(f"nothing is called {name}. The names are: {known}")
        return self._expression(self._names[name])

    def __contains__(self, name):
        return name in self._names

    def __bool__(self):
        return True

    def __reduce_ex__(self, _):
        raise TypeError("a copy would share this graph's computation. `fork()` gives a second "
                        "graph with the same history, and `save` keeps it on file")

    def __len__(self):
        """How many operations there are, those included that nothing reads."""
        return len(self._declared)

    @property
    @in_turn
    def nodes(self):
        """All operations, in the order in which they were added."""
        return [self._expression(id) for id in sorted(self._declared)]

    def __repr__(self):
        return f"<Graph of {len(self)} operations and {self.ticks} ticks>"

    def _expression(self, id):
        if id not in self._expressions:
            self._expressions[id] = Expression(self, id)
        return self._expressions[id]

    def _holds(self, node):
        return node.graph is self and node.id in self._declared

    def _own(self, node):
        if not isinstance(node, Expression):
            raise TypeError(f"this takes an expression, not {type(node).__name__}")
        if node.graph is not self:
            raise ValueError(f"{node!r} belongs to another graph")
        if node.id not in self._declared:
            raise ValueError(f"{node!r} was removed or discarded")
        return node

    def _declaration(self, node):
        return self._declared[self._own(node).id]

    def _operands(self, node):
        self._own(node)
        return [self._expression(use.target) for use in self._rows.get(node.id, ())
                if use.label == OPERAND]


def pairs(values):
    """What was given, as a list of keys and values. Nothing given twice is lost."""
    if values is None:
        return []
    if isinstance(values, Mapping):
        return list(values.items())
    said = "values are given as a dict, or as a list of pairs"
    if isinstance(values, (str, bytes)) or not hasattr(values, "__iter__"):
        raise TypeError(f"{said}, not {type(values).__name__}")
    values = list(values)
    if not all(isinstance(pair, (tuple, list)) and len(pair) == 2 for pair in values):
        raise TypeError(said)
    return values
