"""One exception for each reason to refuse. None of them changes anything."""


class Refused(Exception):
    """Any refusal. `details` is what the library said."""

    def __init__(self, details):
        super().__init__(details["message"])
        self.details = details


class Unsupported(Refused):
    """This representation or operation is not supported."""


class Stale(Refused):
    """The content or a branch is not what the caller expected."""


class Damaged(Refused):
    """The content does not have the digest that names it."""


class Unread(Refused):
    """The storage could not be read. This says nothing about what is in it."""


class Invalid(Refused):
    """A record, value or use is malformed."""


class Missing(Refused):
    """What was asked for is not there."""


class Incomplete(Refused):
    """The store lacks something that a graph or a session names. This says nothing
    about whether what was asked for exists."""


class Lost(Refused):
    """A result was let go or lost. It existed, and `Session.settle` brings it back."""


class Absent(Missing):
    """The change names something that is not there. `what` is tick, occurrence,
    observation or result. `node` is None for a tick."""

    def __init__(self, details):
        super().__init__(details)
        self.what = details["what"]
        self.node = details["node"]
        self.tick = details["tick"]


class LimitExceeded(Refused):
    """A declared bound of the graph is exceeded."""


class Conflict(Refused):
    """Two histories changed the same `places`."""

    def __init__(self, details):
        super().__init__(details)
        self.places = [tuple(place) for place in details["places"]]


class Misfit(Refused):
    """The edits do not replace a region of the graph and nothing else. `what` is
    occurrence, use, input or unchanged, and `id` that of the first two or of the
    use that reads something new."""

    def __init__(self, details):
        super().__init__(details)
        self.what = details["what"]
        self.id = details["id"]


class FileFailed(Refused):
    """A file could not be read or written."""


class NoFile(FileFailed):
    """There is no such file. `Store.create` makes a new repository."""


class FileExists(FileFailed):
    """The file for a new repository holds something already."""


class DatabaseFailed(Refused):
    """SQLite failed. Open the repository again before retrying."""


class Committed(Refused):
    """It was written, and something failed after that: the file was moved or replaced
    meanwhile. Do not write it again. Open the repository where it is now."""


class Unpublished(Refused):
    """The session follows or followed `commit`, which is not in the repository.
    Nothing was saved, and the session goes on. Publish it and save again."""

    def __init__(self, details):
        super().__init__(details)
        self.commit = bytes.fromhex(details["commit"])


class OtherContract(Refused):
    """The session was saved with operations of another version."""


class OtherGraph(Refused):
    """The session follows another graph."""


class Stranded(Refused):
    """A value was given to `node`, which the new graph lacks."""

    def __init__(self, details):
        super().__init__(details)
        self.node = details["node"]


class Foreign(Refused):
    """The operation at `node` selected or waits for a use it does not have."""

    def __init__(self, details):
        super().__init__(details)
        self.node = details["node"]
        self.tick = details["tick"]


class Cycle(Refused):
    """Undelayed uses form a cycle."""


class TooManyOperations(Refused):
    """The change would examine more operations than the session allows."""


class OutOfBudget(Refused):
    """The change would need more than its budget."""


class NoProgress(Refused):
    """A limit is too small for the next step alone, so the same call without a larger
    limit would do the same work for nothing. The message says how much the step needs.
    `tick` is where it stands, or None."""

    def __init__(self, details):
        super().__init__(details)
        self.tick = details.get("tick")


class Stopped(Refused):
    """`Session.stop` ended the change."""


class OperationRefused(Refused):
    """An operation raised or gave a reply that cannot be used.

    What it raised is the `__cause__`.
    """

    def __init__(self, details):
        super().__init__(details)
        self.node = details["node"]
        self.tick = details["tick"]
        self.reason = details["reason"]


class BadRequest(Refused):
    """The request makes no sense, whatever the graph holds."""


class WrongFormat(Refused):
    """The library speaks another format of requests than the package. Use the two
    from one build. `library` is None if it is older than these numbers."""

    def __init__(self, details):
        super().__init__(details)
        self.library = details["library"]
        self.caller = details["caller"]


class Closed(Refused):
    """The store or session was closed."""


class Busy(Refused):
    """Another call is using this session, or a session of this store is computing
    and nothing can be committed. That may be the one that is running this
    operation. From elsewhere, try again."""


class Panicked(Refused):
    """The engine has a defect. What the call used cannot be used again."""


KINDS = {
    "absent": Absent, "budget": OutOfBudget, "busy": Busy, "closed": Closed,
    "committed": Committed, "conflict": Conflict, "contract": OtherContract, "cycle": Cycle,
    "damaged": Damaged, "database": DatabaseFailed, "file": FileFailed,
    "file_exists": FileExists, "foreign": Foreign, "format": WrongFormat,
    "incomplete": Incomplete, "invalid": Invalid, "limit": LimitExceeded, "lost": Lost,
    "misfit": Misfit, "missing": Missing, "no_file": NoFile, "no_progress": NoProgress,
    "operation": OperationRefused, "operations": TooManyOperations, "other": Refused, "other_graph": OtherGraph,
    "panicked": Panicked, "request": BadRequest, "stale": Stale, "stopped": Stopped,
    "stranded": Stranded, "unpublished": Unpublished, "unread": Unread, "unsupported": Unsupported}


def refused(details):
    return KINDS.get(details["kind"], Refused)(details)
