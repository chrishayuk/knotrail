"""What a `Graph` holds of its graph: declarations and rows, by ID. Nothing here
changes what it is given, so an interrupt leaves nothing half done."""

from .arithmetic import NAME
from .graph import PutNode, RemoveNode, SetRow


def names_in(declared):
    return {declaration.properties[NAME]: id for id, declaration in declared.items()
            if NAME in declaration.properties}


def replaced(declared, rows, parts):
    """A graph with some parts as they are given: a declaration and a row by ID."""
    declared, rows = dict(declared), dict(rows)
    for id, (declaration, row) in parts.items():
        for held, new in ((declared, declaration), (rows, row)):
            held.pop(id, None)
            if new:
                held[id] = new
    return declared, rows


def edits_from(before, declared, rows):
    """The edits that lead to a graph from how these parts of it were before."""
    puts, sets, removed = [], [], []
    for id, (declaration, row) in sorted(before.items()):
        if id not in declared:
            if declaration is not None:
                sets += [SetRow(id, [])] if row else []
                removed.append(RemoveNode(id))
            continue
        if same(declared[id], declaration) is False:
            puts.append(PutNode(id, declared[id]))
        if rows.get(id) != row:
            sets.append(SetRow(id, rows[id]))
    return puts + sets + removed


def same(one, other):
    """Whether two declarations have the same bits, so -0.0 is not 0.0."""
    return other is not None and one.raw() == other.raw()
