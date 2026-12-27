"""Where histories of a `Graph` are kept, and how they branch.

A directory has two files: `graph`, a repository with a branch for each history, and
`results`, with the ticks and results of each. Both are the engine's own formats.
"""

import os
import shutil
import tempfile
import weakref

from .arithmetic import LABELS, OPERATIONS
from .errors import Missing
from .graph import Declaration, Store
from .session import Session
from .turns import in_turn

GRAPH, RESULTS = "graph", "results"


class HistoryChanged(Exception):
    """A history on file is not where this graph opened it or left it, so somebody
    else has saved there. Nothing was written."""


class OpenedElsewhere(Exception):
    """A graph that was opened knows its edits only since then, so it cannot begin a
    history where the commits before that are not. Nothing was written."""


class Files:
    """Saving, opening and forking, as part of `Graph`."""

    def _start_files(self):
        # Every commit since this graph began here, oldest first, with the edits
        # that made it. None for the one that it was opened at.
        self._line = []
        # The digest of the ticks of each history that this graph opened, by directory
        # and name. The session knows those that it saved.
        self._homes = {}
        # The graph that this is a fork of, and how the operations were then.
        self._source, self._forked = None, {}

    @property
    def _tip(self):
        return self._line[-1][0] if self._line else None

    def _note_commit(self, commit, edits):
        self._line.append((commit, edits))

    @in_turn
    def save(self, path, history="main", *, replace=False):
        """Keep the graph and every tick in a directory, under the name of a history.

        Nothing is written before this. A history that this graph did not open or
        save itself raises `FileExistsError`, and one that somebody else has saved
        since then `HistoryChanged`. `replace` insists, and throws away every tick
        and value that is there. It cannot take back a change of the graph: if there
        is one that this graph does not come from, that is refused all the same.

        A graph that was opened, and a fork of one, can be saved only in a directory
        that has the commits it was opened at. Elsewhere this raises
        `OpenedElsewhere`."""
        # The same place for all that follows, wherever the process goes.
        path = os.path.realpath(path)
        self._begin_work()
        self._commit()
        file, results = os.path.join(path, GRAPH), os.path.join(path, RESULTS)
        is_there = os.path.exists(file)
        if not is_there and self._line[0][1] is None:
            self._refuse_place(path)
        os.makedirs(path, exist_ok=True)
        with Store(file) if is_there else Store.create(file) as repository:
            head, ticks = repository.heads().get(history), Session.saved(results, history)
            self._check(path, history, head, ticks, replace)
            # The graph first: a session without its commit cannot be opened.
            self._publish(repository, path, history, head)
        self.session.save(results, history)

    def _check(self, path, history, head, ticks, replace):
        """Refuse to write over what this graph does not come from. An earlier save
        may have been interrupted, so the graph there can be newer than its ticks."""
        if head is not None and all(head != commit for commit, _ in self._line):
            raise HistoryChanged(f"the graph of {history} in {path} was changed by somebody "
                                 "else, and this one does not come from it. Save under "
                                 "another name")
        if replace or ticks is None:
            return
        # What the session says, since a note made here after a save could be missing.
        known = self.session.last_saved(os.path.join(path, RESULTS), history)
        known = known or self._homes.get((path, history))
        if known is None:
            raise FileExistsError(f"there is a history {history} in {path} already")
        if ticks != known:
            raise HistoryChanged(f"somebody else saved {history} in {path}. Save under another "
                                 "name, open it again, or replace what they saved")

    def _publish(self, repository, path, history, head):
        line = [commit for commit, _ in self._line]
        start = self._branch(repository, history, line) if head is None else line.index(head) + 1
        if start == 0 and self._line[0][1] is None:
            self._refuse_place(path)
        for at in range(start, len(line)):
            commit, edits = self._line[at]
            parents = line[at - 1:at] if at else []
            if repository.commit(edits, parents, history) != commit:
                raise RuntimeError("the same edits gave another commit")

    @staticmethod
    def _refuse_place(path):
        # Looking for the commits is no part of what the caller should see.
        raise OpenedElsewhere(f"this graph was opened in another directory, and {path} does not "
                              "have what came before. Save it there, or copy that directory "
                              "as a whole and save into the copy") from None

    @staticmethod
    def _branch(repository, history, line):
        """Start at the newest commit that is there. Returns how many are."""
        for at in range(len(line) - 1, -1, -1):
            try:
                repository.start_branch(history, line[at])
                return at + 1
            except Missing:
                continue
        return 0

    @classmethod
    def open(cls, path, history="main", **limits):
        """Go on with a saved history, in any process. Nothing is computed by
        opening. Results come from the file when they are needed."""
        path = os.path.realpath(path)
        store = Store(os.path.join(path, GRAPH))
        heads = store.heads()
        if history not in heads:
            known = ", ".join(sorted(heads)) or "none"
            raise LookupError(f"no history is called {history}. In {path} there are: {known}")
        graph = cls(**limits)
        graph.store = store
        file = os.path.join(path, RESULTS)
        # Before the ticks are read: if somebody saves meanwhile, a save of this
        # graph is refused, although it could have been allowed.
        saved = Session.saved(file, history)
        graph._resume(file, history)
        if graph.session.commit != heads[history]:
            # The graph was saved and its results were not, as after a crash.
            graph._took(graph.session.revise(heads[history]))
        graph._read(heads[history])
        graph._line = [(heads[history], None)]
        graph._homes = {(path, history): saved}
        return graph

    @staticmethod
    def histories(path):
        """The names of the histories in a directory."""
        with Store(os.path.join(path, GRAPH)) as store:
            return sorted(store.heads())

    @in_turn
    def fork(self):
        """Another graph with the same history. From here on neither sees what
        happens to the other. This writes to a temporary directory, from which the
        new one reads old results."""
        self._ready()
        other = type(self)(**self._limits)
        other.store = self.store
        kept = tempfile.mkdtemp(prefix="knotrail-")
        weakref.finalize(other, shutil.rmtree, kept, ignore_errors=True)
        file = os.path.join(kept, RESULTS)
        self.session.save(file, "fork")
        other._bounds = self._bounds
        other._resume(file, "fork")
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

    def _resume(self, file, history):
        self._open(Session.resume(self.store, file, history, OPERATIONS, **self._limits))
        self._has_doubt = True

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
