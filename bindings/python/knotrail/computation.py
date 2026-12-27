"""`Graph`: arithmetic that the engine runs, keeps and lets you change.

A layer over `Store` and `Session`, which stay reachable as `Graph.store` and
`Graph.session`. It decides nothing about running: every count, refusal and result
is the engine's. A change made through those two is not seen by the `Graph`.
"""

import contextlib

from . import arithmetic
from .arithmetic import (
    BEFORE, INPUT, NAME, NUMBER, OPERAND, OPERATIONS, PARAMETER, START, VALUE, exact, finite)
from .expression import Expression
from .graph import Declaration, PutNode, RemoveNode, SetRow, Store, Use
from .history import Files
from .session import Amounts, Session
from .substitution import Substituting
from .work import Change, Trial, UnknownName, Waiting, Work

# What `Session` allows too: operations examined in one pass, and bytes of
# superseded results that are held.
LIMIT, REMEMBERED = 1 << 20, 1 << 24
GIVEN = (INPUT, PARAMETER)
RAISE = object()


class Graph(Files, Substituting):
    """A graph of arithmetic on 64-bit floats, with every value it ever had.

    Time goes in ticks. `run` works on the last one and `observe` starts the next.
    Edits to the graph apply to all ticks, and wait until something is run or read,
    or until `commit`.
    """

    def __init__(self, *, limit=LIMIT, remembered=REMEMBERED):
        """`limit` is the most operations that one pass may examine, and
        `remembered` the bytes of old results held in case they are needed again."""
        self._begin(Store(), limit, remembered)

    def _begin(self, store, limit, remembered):
        self.store, self.session = store, None
        #: What the last call that changed or computed something did. A read that has
        #: to compute is one too. A read that finds its result leaves this as it is.
        self._begin_work()
        self._limits = {"limit": limit, "remembered": remembered}
        self._bounds = None
        self._is_on_demand = self._has_doubt = False
        # The graph with all edits, by ID, and how each edited part was before.
        self._declared, self._rows, self._before = {}, {}, {}
        self._names, self._expressions = {}, {}
        self._last_node = self._last_use = 0
        self._start_files()

    # Building

    def input(self, name):
        """A number that is given at each tick. What depends on it waits until then."""
        return self._add(INPUT, {NAME: self._new_name(name)})

    def parameter(self, name, start=0.0):
        """A number that stays what it was at the tick before, unless it is given.
        It begins with `start`."""
        properties = {NAME: self._new_name(name), START: finite(start)}
        node = self._add(PARAMETER, properties)
        self._set_row(node.id, [self._use(node.id, BEFORE)])
        return node

    def number(self, value):
        """A number written into the graph. Arithmetic does this by itself."""
        return self._add(NUMBER, {VALUE: finite(value)})

    def _operation(self, label, *operands):
        operands = [self._operand(operand) for operand in operands]
        node = self._add(label, {})
        self._set_row(node.id, [self._use(operand.id, OPERAND) for operand in operands])
        return node

    def _operand(self, operand):
        return self._own(operand) if isinstance(operand, Expression) else self.number(operand)

    def _add(self, label, properties):
        self._last_node += 1
        self._declare(self._last_node, Declaration(label, properties))
        return self._expression(self._last_node)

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

    def _name(self, node, name):
        self._new_name(name)
        self._redeclare(node, NAME, name)

    def set_number(self, node, value):
        """Write another number in place of one that is part of the graph, also of
        what a parameter starts with."""
        which = {NUMBER: VALUE, PARAMETER: START}.get(self._declaration(node).label)
        if which is None:
            raise ValueError(f"{node} is no number in the graph")
        self._redeclare(node, which, finite(value))

    def set_operands(self, node, *operands):
        """Let an operation read these instead, in this order."""
        row = self._operand_row(node)
        if len(operands) != len(row):
            raise ValueError(f"{node.operation} reads {len(row)}, not {len(operands)}")
        operands = [self._operand(operand) for operand in operands]
        self._set_row(node.id, [
            use if use.target == operand.id else Use(use.id, operand.id, OPERAND)
            for use, operand in zip(row, operands)])

    def swap(self, node):
        """Exchange the two operands of an operation. That is another graph, whether
        or not the result is the same."""
        row = self._operand_row(node)
        if len(row) != 2:
            raise ValueError(f"{node.operation} does not read two operands")
        self._set_row(node.id, row[::-1])

    def remove(self, node):
        """Take an operation out that nothing reads. Its number is not used again."""
        self._own(node)
        readers = [id for id, row in self._rows.items() if id != node.id
                   and any(use.target == node.id for use in row)]
        if readers:
            raise ValueError(f"{self._expression(readers[0])!r} reads {node!r}")
        self._touch(node.id)
        name = self._declared.pop(node.id).properties.get(NAME)
        self._names.pop(name, None)
        self._rows.pop(node.id, None)

    def _operand_row(self, node):
        if self._declaration(node).label not in (*arithmetic.BINARY, arithmetic.NEGATE):
            raise ValueError(f"{node} has no operands")
        return self._rows[node.id]

    def _redeclare(self, node, key, value):
        old = self._declaration(node)
        self._declare(node.id, Declaration(old.label, {**old.properties, key: value}))

    def _touch(self, id):
        self._before.setdefault(id, (self._declared.get(id), self._rows.get(id)))

    def _declare(self, id, declaration):
        self._touch(id)
        old = self._declared.get(id)
        if old is not None:
            self._names.pop(old.properties.get(NAME), None)
        self._declared[id] = declaration
        if NAME in declaration.properties:
            self._names[declaration.properties[NAME]] = id

    def _set_row(self, id, row):
        self._touch(id)
        self._rows[id] = row

    @property
    def is_edited(self):
        """Whether edits wait to be committed."""
        return bool(self._edits())

    def _edits(self):
        """What has changed since the last commit."""
        puts, rows, removed = [], [], []
        for id, (declaration, row) in sorted(self._before.items()):
            if id not in self._declared:
                if declaration is not None:
                    rows += [SetRow(id, [])] if row else []
                    removed.append(RemoveNode(id))
                continue
            if same(self._declared[id], declaration) is False:
                puts.append(PutNode(id, self._declared[id]))
            if self._rows.get(id) != row:
                rows.append(SetRow(id, self._rows[id]))
        return puts + rows + removed

    def commit(self):
        """Apply the edits to all ticks, and run what they affect. If that is refused
        the edits stay as they are, to be changed or discarded, and results stay those
        of the last commit. Returns the digest of the graph."""
        self._begin_work()
        self._commit()
        return self._tip

    def _commit(self):
        edits = self._edits()
        if edits or self._tip is None:
            tip = self.store.commit(edits, parents=[self._tip] if self._tip else [])
            if self.session:
                self._took(self.session.revise(tip))
            else:
                self._open(Session(self.store, tip, OPERATIONS, **self._limits))
            self._note_commit(tip, edits)
        self._before = {}

    def _open(self, session):
        self.session = session
        session.configure(on_demand=self._is_on_demand, logical=self._bounds)

    def discard(self):
        """Forget the edits since the last commit."""
        for id, (declaration, row) in self._before.items():
            for held, old in ((self._declared, declaration), (self._rows, row)):
                held.pop(id, None)
                if old is not None:
                    held[id] = old
        self._before = {}
        self._name_all()

    def _name_all(self):
        self._names = {declaration.properties[NAME]: id
                       for id, declaration in self._declared.items()
                       if NAME in declaration.properties}

    # Running

    def _begin_work(self):
        self.work = Work(self)
        self._is_read = False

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

    def observe(self, values=None, /, **named):
        """Start the next tick with these inputs and parameters, and return its
        number. Inputs that are left out are waited for. Parameters stay."""
        given = self._given(values, named)
        self._begin_work()
        self._commit()
        tick = self.session.ticks
        self._took(self.session.observe(given))
        return tick

    def change(self, tick, values=None, /, **named):
        """Put values in place of what was given or computed at a tick, past ones
        too, all of them or none. What follows from them runs again."""
        given = self._given(values, named, is_any=True)
        self._begin_work()
        self._commit()
        self._replace(tick, given)

    def restore(self, tick, *nodes):
        """Take back what `change` or `run` put in place at a tick."""
        self._begin_work()
        self._commit()
        self._replace(tick, {self._own(node).id: None for node in nodes})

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
            self._took(self.session.settle())
            self._has_doubt = False

    def _took(self, events):
        self.work._add(events, self.session.spent())

    def _given(self, values, named, is_any=False):
        """Numbers by ID. Names and expressions can both be keys."""
        given = {}
        for key, value in [*dict(values or {}).items(), *named.items()]:
            node = self[key] if isinstance(key, str) else self._own(key)
            if not is_any and node.operation not in GIVEN:
                raise ValueError(f"{node} is computed. `change` can replace it")
            if node.id in given:
                raise ValueError(f"{node} is given twice")
            given[node.id] = exact(value)
        return given

    # Reading

    def value(self, node, tick=None, *, default=RAISE):
        """The value at a tick, or at the last one. What is not known yet is computed.
        If an input is missing this gives the default, or raises `Waiting` without
        one. Everything else that goes wrong is raised in both cases."""
        self._own(node)
        self._ready()
        return self._value(node, self._last(tick), default)

    def result(self, node, tick=None):
        """The engine's record: value, what it waits for, cause and provenance."""
        self._own(node)
        self._ready()
        return self._result(node, self._last(tick))

    def values(self, node):
        """The value at every tick, None where it waits."""
        self._own(node)
        self._ready()
        return [self._result(node, tick).value for tick in range(self.session.ticks)]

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
            self._is_read = True

    def _last(self, tick):
        return max(self.session.ticks - 1, 0) if tick is None else tick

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
    def ticks(self):
        """How many ticks there are."""
        return self.session.ticks if self.session else 0

    # Trying

    def probe(self, node, values=None, /, *, tick=None, **named):
        """What the value of an operation at a tick would be with these values there,
        and everything else that would differ. All of it is taken back. With the
        number of the next tick, it is as if that were observed."""
        given = self._given(values, named, is_any=True)
        self._own(node)
        self._begin_work()
        self._commit()
        self._clear_doubt()
        ticks = self.session.ticks
        tick = self._last(tick)
        if tick == ticks:
            steps = [("observe", given)]
        else:
            steps = [("replace", (tick, *pair)) for pair in given.items()]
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
        before, self._is_on_demand = self._is_on_demand, True
        if self.session:
            self.session.configure(on_demand=True)
        is_done = False
        try:
            yield self
            is_done = True
        finally:
            self._is_on_demand = before
            self._has_doubt = True
            if self.session:
                self.session.configure(on_demand=before)
        if is_done and not before and self.session:
            self.settle()

    def settle(self):
        """Compute everything that is not known yet, at every tick."""
        self._begin_work()
        self._commit()
        self._took(self.session.settle())
        self._has_doubt = False

    def budget(self, operations=None, reads=None, bytes=None):
        """The most that each change may take from now on, whatever is held already:
        operations examined, uses read and bytes of results. None allows any amount.
        A change that needs more raises `OutOfBudget` and changes nothing."""
        self._bounds = Amounts(operations, reads, bytes)
        if self.session:
            self.session.configure(logical=self._bounds)

    def stop(self):
        """End the change that is running, from another thread. It raises `Stopped`
        and changes nothing. Without one this does nothing."""
        if self.session:
            self.session.stop()

    # Finding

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

    def __len__(self):
        """How many operations there are, those included that nothing reads."""
        return len(self._declared)

    @property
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


def same(one, other):
    """Whether two declarations have the same bits, so -0.0 is not 0.0."""
    return other is not None and one.raw() == other.raw()
