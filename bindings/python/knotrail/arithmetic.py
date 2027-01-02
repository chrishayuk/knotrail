"""What plus, minus, times and divided by compute, for the engine to call.

Values are 64-bit floats and nothing else. Nothing here decides when an operation
runs, what it reads or what is kept. That is up to the engine.
"""

import operator
import struct

from ._library import pin
from .session import Operations, Role

INPUT, PARAMETER, NUMBER, NEGATE = "Input", "Parameter", "Number", "Negate"
SYMBOLS = {"Add": "+", "Subtract": "-", "Multiply": "*", "Divide": "/"}
BINARY = {"Add": operator.add, "Subtract": operator.sub, "Multiply": operator.mul,
          "Divide": operator.truediv}
LABELS = {INPUT, PARAMETER, NUMBER, NEGATE, *BINARY}
# What a use is for: an operand, or what the parameter was one tick ago.
OPERAND, BEFORE = "OPERAND", "BEFORE"
# Properties: the number, what a parameter starts with, and a name.
VALUE, START, NAME = "value", "start", "name"

FLOAT = struct.Struct(">d")
# Which of its many bit patterns a NaN has differs between processors.
NAN = bytes.fromhex("7ff8000000000000")


def run(call):
    label = call.node.label
    if label in BINARY:
        left, right = call.inputs
        return BINARY[label](left.value, right.value)
    if label == INPUT:
        return call.observed
    if label == NUMBER:
        return call.node.properties[VALUE]
    if label == NEGATE:
        return -call.inputs[0].value
    if label == PARAMETER:
        if call.observed is not None:
            return call.observed
        before = call.inputs[0]
        is_first = before.read == "before_start"
        return call.node.properties[START] if is_first else before.value
    raise ValueError(f"no arithmetic is called {label}")


def encode(value):
    return NAN if value != value else FLOAT.pack(value)


def decode(raw):
    return FLOAT.unpack(raw)[0]


# Change the version whenever `run` or `encode` gives another result. Saved results
# of another version are not used again.
OPERATIONS = Operations(
    version=pin(b"knotrail python arithmetic 1"), run=run, encode=encode, decode=decode,
    roles={OPERAND: Role(value_only=True), BEFORE: Role(delay=1, value_only=True)},
    observed=frozenset({INPUT}))


def exact(value):
    """The float for a number. An integer that no float equals is refused, and so
    is anything else that would have to be rounded or guessed."""
    if isinstance(value, float):
        return float(value)
    if isinstance(value, bool) or not hasattr(value, "__index__"):
        raise TypeError(f"a value is a float or an integer, not {type(value).__name__}. "
                        "Convert it with float() if that is what you mean")
    whole = operator.index(value)
    try:
        rounded = float(whole)
    except OverflowError:
        rounded = None
    if rounded != whole:
        raise ValueError(f"no 64-bit float equals {whole}. "
                         "Convert it with float() if rounding is what you want")
    return rounded


def whole(value, what, least=None, most=None):
    """An integer of any kind, such as one of NumPy, as Python's own."""
    if isinstance(value, bool) or not hasattr(value, "__index__"):
        raise TypeError(f"{what} is an integer, not {type(value).__name__}")
    value = operator.index(value)
    if least is not None and not least <= value <= most:
        raise ValueError(f"{what} is from {least} to {most}, not {value}")
    return value


def is_number(value):
    return isinstance(value, float) or (
        hasattr(value, "__index__") and not isinstance(value, bool))


def finite(value):
    """A number that is part of the graph. The storage format has no others."""
    value = exact(value)
    if value - value != 0:
        raise ValueError(f"a number in the graph must be finite, not {value}. "
                         "An input can take any float")
    return value
