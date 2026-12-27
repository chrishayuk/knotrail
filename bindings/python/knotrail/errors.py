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


class Invalid(Refused):
    """A record, value or use is malformed."""


class Missing(Refused):
    """Something required is not there."""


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


class WrongSyntax(Refused):
    """The query syntax is not supported."""


class Conflict(Refused):
    """Two histories changed the same `places`."""

    def __init__(self, details):
        super().__init__(details)
        self.places = [tuple(place) for place in details["places"]]


class FileFailed(Refused):
    """A file could not be read or written."""


class NoFile(FileFailed):
    """There is no such file. `Store.create` makes a new repository."""


class FileExists(FileFailed):
    """The file for a new repository holds something already."""


class DatabaseFailed(Refused):
    """SQLite failed. Open the repository again before retrying."""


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


class Closed(Refused):
    """The store or session was closed."""


class Busy(Refused):
    """Another call is using this store or session, perhaps the one that is
    running this operation."""


class Panicked(Refused):
    """The engine has a defect. What the call used cannot be used again."""


KINDS = {
    "unsupported": Unsupported, "stale": Stale, "invalid": Invalid, "missing": Missing,
    "absent": Absent, "stranded": Stranded, "foreign": Foreign, "other_graph": OtherGraph,
    "no_file": NoFile, "file_exists": FileExists, "limit": LimitExceeded, "syntax": WrongSyntax, "conflict": Conflict, "file": FileFailed,
    "database": DatabaseFailed, "cycle": Cycle, "operations": TooManyOperations,
    "budget": OutOfBudget, "stopped": Stopped, "operation": OperationRefused,
    "request": BadRequest, "closed": Closed, "busy": Busy, "panicked": Panicked}


def refused(details):
    return KINDS.get(details["kind"], Refused)(details)
