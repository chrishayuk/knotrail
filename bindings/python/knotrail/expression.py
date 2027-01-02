"""What `3 * x + 7` is before anything runs: operations in a graph."""

from .arithmetic import INPUT, NAME, NEGATE, NUMBER, PARAMETER, SYMBOLS, VALUE, is_number

# How much of a formula to write out. What is shared can make it very long.
DEEPEST, LONGEST = 40, 400
LOOSE, TIGHT, WHOLE = range(3)
BINDS = {"Add": LOOSE, "Subtract": LOOSE, "Multiply": TIGHT, "Divide": TIGHT}


class Expression:
    """One operation of a `Graph`. Arithmetic on it adds operations to the graph.

    The order of operands is kept: `x + y` and `y + x` are different graphs.
    Two expressions are equal only if they are the same operation, so that they can
    be keys: `x == 1` is False, whatever the value of x.
    """

    __slots__ = ("graph", "id")

    def __init__(self, graph, id):
        self.graph, self.id = graph, id

    def __add__(self, other):
        return self._with("Add", other)

    def __radd__(self, other):
        return self._with("Add", other, is_right=True)

    def __sub__(self, other):
        return self._with("Subtract", other)

    def __rsub__(self, other):
        return self._with("Subtract", other, is_right=True)

    def __mul__(self, other):
        return self._with("Multiply", other)

    def __rmul__(self, other):
        return self._with("Multiply", other, is_right=True)

    def __truediv__(self, other):
        return self._with("Divide", other)

    def __rtruediv__(self, other):
        return self._with("Divide", other, is_right=True)

    def __neg__(self):
        return self.graph._operation(NEGATE, self)

    def __reduce_ex__(self, _):
        raise TypeError("an expression is part of its graph and cannot be copied. "
                        "`graph.fork()` copies the graph, and `fork[node]` finds this in it")

    def __bool__(self):
        raise TypeError("an expression is neither true nor false. Run it to get a number")

    def _compared(self, _other):
        raise TypeError("expressions cannot be compared, since they are numbers only once "
                        "they have run. Compare what `graph.run` or `graph.value` gives")

    __lt__ = __le__ = __gt__ = __ge__ = _compared

    def _with(self, label, other, is_right=False):
        if not isinstance(other, Expression) and not is_number(other):
            return NotImplemented
        operands = (other, self) if is_right else (self, other)
        return self.graph._operation(label, *operands)

    def named(self, name):
        """Name this and return it: `error = (y - prediction).named("error")`. It is
        then found as `graph["error"]`. A name that is taken is refused. The name is
        part of the graph, so the operation runs again if it had run."""
        self.graph._name(self, name)
        return self

    @property
    def operation(self):
        """What it does: Input, Parameter, Number, Negate, Add, Subtract, Multiply or
        Divide."""
        return self.graph._declaration(self).label

    @property
    def name(self):
        """Its name, or None."""
        return self.graph._declaration(self).properties.get(NAME)

    @property
    def number(self):
        """The number that is written into the graph here, or None."""
        return self.graph._declaration(self).properties.get(VALUE)

    @property
    def operands(self):
        """What it reads, in order."""
        return self.graph._operands(self)

    def __str__(self):
        return Formula().write(self, is_top=True)[0]

    def __repr__(self):
        if self.graph._holds(self):
            return f"<{self.operation} {self.id}: {self}>"
        return f"<operation {self.id}, which is not in its graph>"


class Formula:
    """Writes an expression with only the brackets that it needs. Brackets show the
    order in which it is computed, which matters for floats."""

    def __init__(self):
        self.left = LONGEST

    def write(self, node, is_top=False, depth=0):
        self.left -= 1
        if node.name is not None and not is_top or node.operation in (INPUT, PARAMETER):
            return node.name, WHOLE
        if node.operation == NUMBER:
            text = format(node.number, ".17g")
            text = min((repr(node.number), text), key=len)
            text = text[:-2] if text.endswith(".0") else text
            return text, WHOLE if not text.startswith("-") else LOOSE
        if depth > DEEPEST or self.left < 0:
            return "...", WHOLE
        sides = [self.write(side, depth=depth + 1) for side in node.operands]
        if node.operation == NEGATE:
            return "-" + bracketed(sides[0], WHOLE), LOOSE
        binds = BINDS[node.operation]
        (left, right) = bracketed(sides[0], binds), bracketed(sides[1], binds + 1)
        return f"{left} {SYMBOLS[node.operation]} {right}", binds


def bracketed(side, least):
    text, binds = side
    return text if binds >= least else f"({text})"
