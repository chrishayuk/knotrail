"""One call at a time on a `Graph`, and nothing forgotten in between."""

import functools


def in_turn(method):
    """Let a call wait until those of other threads on the same graph have ended.

    An interrupt can end any call between a step of the engine and the note of it. So
    each begins by asking the engine whether a step that was not noted was taken."""

    @functools.wraps(method)
    def call(self, /, *args, **named):
        with self._lock:
            self._catch_up()
            return method(self, *args, **named)
    return call
