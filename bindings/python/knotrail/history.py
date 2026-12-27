"""Where histories of a `Graph` are kept, and how they branch.

A directory has two files: `graph`, a repository with a branch for each history, and
`results`, with the ticks and results of each. Both are the engine's own formats.
"""

import os
import tempfile
import weakref

from .arithmetic import LABELS, OPERATIONS
from .errors import Missing
from .graph import Declaration, Store
from .session import Session

GRAPH, RESULTS = "graph", "results"


class Files:
    """Saving, opening and forking, as part of `Graph`."""

    def _start_files(self):
        # Every commit since this graph began here, oldest first, with the edits
        # that made it. None for the one that it was opened at.
        self._line = []
        # Directory and name of each history that this graph may write to.
        self._homes = set()
        # Keeps the files that a fork reads old results from.
        self._kept = None
        # The graph that this is a fork of, and how the operations were then.
        self._source, self._forked = None, {}

    @property
    def _tip(self):
        return self._line[-1][0] if self._line else None

    def _note_commit(self, commit, edits):
        self._line.append((commit, edits))

    def save(self, path, history="main", *, replace=False):
        """Keep the graph and every tick in a directory, under the name of a history.

        Nothing is written before this. A history that this graph did not open or
        save itself is refused, unless `replace` is true and its graph is one that
        this one comes from."""
        self.work = type(self.work)(self)
        self._commit()
        os.makedirs(path, exist_ok=True)
        home = (os.path.realpath(path), history)
        file = os.path.join(path, GRAPH)
        with Store(file) if os.path.exists(file) else Store.create(file) as repository:
            head = repository.heads().get(history)
            if head is not None and home not in self._homes and not replace:
                raise FileExistsError(f"there is a history {history} in {path} already")
            # The graph first: a session without its commit cannot be opened.
            self._publish(repository, history, head)
        self.session.save(os.path.join(path, RESULTS), history)
        self._homes.add(home)

    def _publish(self, repository, history, head):
        line = [commit for commit, _ in self._line]
        if head is not None:
            # If it is not in line, the first commit is refused as stale.
            start = line.index(head) + 1 if head in line else 1
        else:
            start = self._branch(repository, history, line)
        for at in range(start, len(line)):
            commit, edits = self._line[at]
            parents = line[at - 1:at] if at else []
            if repository.commit(edits, parents, history) != commit:
                raise RuntimeError("the same edits gave another commit")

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
        store = Store(os.path.join(path, GRAPH))
        heads = store.heads()
        if history not in heads:
            known = ", ".join(sorted(heads)) or "none"
            raise LookupError(f"no history is called {history}. In {path} there are: {known}")
        graph = cls(**limits)
        graph.store = store
        graph._resume(os.path.join(path, RESULTS), history)
        if graph.session.commit != heads[history]:
            # The graph was saved and its results were not, as after a crash.
            graph._took(graph.session.revise(heads[history]))
        graph._read(heads[history])
        graph._line = [(heads[history], None)]
        graph._homes = {(os.path.realpath(path), history)}
        return graph

    @staticmethod
    def histories(path):
        """The names of the histories in a directory."""
        with Store(os.path.join(path, GRAPH)) as store:
            return sorted(store.heads())

    def fork(self):
        """Another graph with the same history. From here on neither sees what
        happens to the other. This writes to a temporary directory, from which the
        new one reads old results."""
        self._commit()
        other = type(self)(**self._limits)
        other.store = self.store
        other._kept = tempfile.TemporaryDirectory(prefix="knotrail-")
        file = os.path.join(other._kept.name, RESULTS)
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
