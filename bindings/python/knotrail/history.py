"""Where histories of a `Graph` are kept, and how they branch.

A directory has one file, `graph`: a repository with a branch and a session for each
history. Its format is the engine's own.
"""

import os
import weakref
from typing import NamedTuple

from .arithmetic import LABELS, OPERATIONS
from .errors import Missing, Stale
from .graph import Declaration, Store
from .session import Session
from .turns import in_turn

GRAPH = "graph"


class HistoryChanged(Exception):
    """Somebody else has saved this history since this graph opened or saved it.
    None of what they saved was replaced."""


class OpenedElsewhere(Exception):
    """A graph that was opened knows its edits only since then, so it cannot begin a
    history where the commits before that are not. Nothing was written."""


class Home(NamedTuple):
    """The history that a graph goes on with when it is saved."""

    # Which file it is, wherever that is called from and whatever it is called now.
    file: tuple
    history: str
    store: Store


def identity(file):
    """What tells a file from another one that has taken its place, or None."""
    try:
        found = os.stat(file)
    except FileNotFoundError:
        return None
    return found.st_dev, found.st_ino


class Files:
    """Saving, opening and forking, as part of `Graph`."""

    def _start_files(self):
        # Every commit since this graph began here, oldest first, with the edits
        # that made it. None for the one that it was opened at.
        self._line = []
        self._home = None
        # The graph that this is a fork of, and how the operations were then.
        self._source, self._forked = None, {}

    @property
    def _tip(self):
        return self._line[-1][0] if self._line else None

    def _note_commit(self, commit, edits):
        self._line.append((commit, edits))

    @in_turn
    def save(self, path, history="main"):
        """Keep the graph and every tick in a directory, under the name of a history.

        The first history that a graph is saved as, or the one that it was opened
        from, is its own, and saving there again goes on with it. If somebody else
        has saved there meanwhile, this raises `HistoryChanged`.

        Anywhere else this keeps a copy of how things are now, under a name that is
        free. A name that is taken raises `FileExistsError`. To go on with the copy,
        open it.

        A graph that was opened, and a fork of one, can be saved only in a directory
        that has the commits it was opened at. Elsewhere this raises
        `OpenedElsewhere`."""
        # The same place for all that follows, wherever the process goes.
        path = os.path.realpath(path)
        self._begin_work()
        self._commit()
        file = os.path.join(path, GRAPH)
        found = identity(file)
        if found is None and self._line[0][1] is None:
            self._refuse_place(path)
        is_kept = self.session.last_saved is not None
        home = self._home
        if home and found == home.file:
            store = home.store
        else:
            os.makedirs(path, exist_ok=True)
            store = Store(file) if found else Store.create(file)
        if is_kept and (found, history) == home[:2]:
            self._go_on(store, path, history)
            return
        line = [commit for commit, _ in self._line]
        head = store.heads().get(history)
        # A save that was interrupted can have left the graph without its ticks.
        if store.saved(history) or head is not None and head not in line:
            raise FileExistsError(f"there is a history {history} in {path} already")
        self._publish(store, path, history, head)
        if is_kept:
            with self.session.copy() as copy:
                self._keep(copy, store, path, history)
            return
        # Noted first. If this is interrupted, the session says whether it was saved.
        self._home = Home(identity(file), history, store)
        self._keep(self.session, store, path, history)

    def _go_on(self, store, path, history):
        head = store.heads().get(history)
        if all(head != commit for commit, _ in self._line):
            raise HistoryChanged(f"the graph of {history} in {path} was changed by somebody "
                                 "else, and this one does not come from it. Save under "
                                 "another name")
        # The engine looks again when it writes. This is so that no edit is published
        # to what somebody else has saved.
        if store.saved(history) != self.session.last_saved:
            raise self._changed(path, history)
        # The graph first: a session without its commit cannot be saved.
        self._publish(store, path, history, head)
        self._keep(self.session, store, path, history)

    def _keep(self, session, store, path, history):
        try:
            session.save(history, store=store)
        except Stale:
            raise self._changed(path, history) from None

    @staticmethod
    def _changed(path, history):
        return HistoryChanged(f"somebody else saved {history} in {path}. Save under another "
                              "name, or open it again")

    def _publish(self, store, path, history, head):
        line = [commit for commit, _ in self._line]
        start = self._branch(store, history, line) if head is None else line.index(head) + 1
        if start == 0 and self._line[0][1] is None:
            self._refuse_place(path)
        for at in range(start, len(line)):
            commit, edits = self._line[at]
            parents = line[at - 1:at] if at else []
            try:
                made = store.commit(edits, parents, history)
            except Stale:
                raise self._changed(path, history) from None
            if made != commit:
                raise RuntimeError("the same edits gave another commit")

    @staticmethod
    def _refuse_place(path):
        # Looking for the commits is no part of what the caller should see.
        raise OpenedElsewhere(f"this graph was opened in another directory, and {path} does not "
                              "have what came before. Save it there, or copy that directory "
                              "as a whole and save into the copy") from None

    @staticmethod
    def _branch(store, history, line):
        """Start at the newest commit that is there. Returns how many are."""
        for at in range(len(line) - 1, -1, -1):
            try:
                store.start_branch(history, line[at])
                return at + 1
            except Missing:
                continue
        return 0

    @classmethod
    def open(cls, path, history="main", **limits):
        """Go on with a saved history, in any process. Nothing is computed by
        opening."""
        path = os.path.realpath(path)
        file = os.path.join(path, GRAPH)
        found, store = identity(file), Store(file)
        # The ticks first. If somebody saves meanwhile, the graph is at least as new.
        graph = cls(**limits)
        heads = {}
        if store.saved(history):
            graph.store = store
            graph._open(Session.resume(store, history, OPERATIONS, **graph._limits))
            graph._has_doubt = True
            heads = store.heads()
        if history not in heads:
            known = ", ".join(graph._kept(store)) or "none"
            raise LookupError(f"no history is called {history}. In {path} there are: {known}")
        head = heads[history]
        if graph.session.commit != head:
            # The graph was saved and its results were not, as after a crash.
            graph._took(graph.session.revise(head))
        graph._read(head)
        graph._line = [(head, None)]
        graph._home = Home(found, history, store)
        return graph

    @staticmethod
    def _kept(store):
        return sorted(name for name in store.heads() if store.saved(name))

    @staticmethod
    def histories(path):
        """The names of the histories in a directory."""
        with Store(os.path.join(path, GRAPH)) as store:
            return Files._kept(store)

    @in_turn
    def fork(self):
        """Another graph with the same history. From here on neither sees what
        happens to the other. It has every result that this one holds, and nothing
        runs for it."""
        self._ready()
        other = type(self)(**self._limits)
        other.store = self.store
        other._bounds = self._bounds
        other._open(self.session.copy())
        other._has_doubt = True
        other._read(self._tip)
        other._line = list(self._line)
        # A number that either gives to something new must not mean an old one.
        other._last_node, other._last_use = self._last_node, self._last_use
        other._source = weakref.ref(self)
        other._forked = {id: other._part(id) for id in other._declared}
        return other

    def _part(self, id):
        declared = self._declared.get(id)
        return declared and (declared.raw(), self._rows.get(id))

    def _shared(self, node):
        """What an expression of the graph this was forked from is here."""
        if self._source is None or self._source() is not node.graph:
            raise ValueError(f"this graph is no fork of the one that {node!r} is in")
        node.graph._own(node)
        then = self._forked.get(node.id)
        if then is None:
            raise ValueError(f"{node!r} was added after the fork")
        if not then == node.graph._part(node.id) == self._part(node.id):
            raise ValueError(f"{node!r} was changed or removed since the fork")
        return self._expression(node.id)

    def _read(self, commit):
        """Take the graph from a commit."""
        nodes = self.store.nodes(commit)
        for node in nodes:
            if node.label not in LABELS:
                raise ValueError(f"{node.label} is no arithmetic. Use Store and Session")
            self._declared[node.id] = Declaration(node.label, node.properties, node.origin)
            row = self.store.row(commit, node.id)
            if row:
                self._rows[node.id] = row
        self._last_node = max(self._declared, default=0)
        self._last_use = max((use.id for row in self._rows.values() for use in row), default=0)
        self._name_all()
