"""The two C functions and the one that they call back."""

import ctypes
import hashlib
import json
import os
import struct
import sys
import weakref

from .errors import BadRequest, WrongFormat, refused

# The format of requests and replies that this package speaks.
FORMAT = 1

# Names the library file if it is not beside this package.
VARIABLE = "KNOTRAIL_LIBRARY"
NAMES = {"darwin": "libknotrail_c.dylib", "win32": "knotrail_c.dll"}
# Bytes of results that a file of saved sessions keeps.
CAPACITY = 1 << 30
FLOAT = struct.Struct(">d")


class Bytes(ctypes.Structure):
    _fields_ = [("data", ctypes.c_void_p), ("length", ctypes.c_size_t)]


CALLBACK = ctypes.CFUNCTYPE(
    None, ctypes.c_uint64, ctypes.c_void_p, ctypes.c_size_t, ctypes.POINTER(Bytes))
NOBODY = CALLBACK()


def load():
    beside = os.path.join(os.path.dirname(os.path.abspath(__file__)),
                          NAMES.get(sys.platform, "libknotrail_c.so"))
    library = ctypes.CDLL(os.environ.get(VARIABLE, beside))
    library.knotrail_call.argtypes = [
        ctypes.c_char_p, ctypes.c_size_t, CALLBACK, ctypes.c_uint64, ctypes.POINTER(Bytes)]
    library.knotrail_call.restype = None
    library.knotrail_free.argtypes = [ctypes.POINTER(Bytes)]
    library.knotrail_free.restype = None
    check_format(library)
    return library


class Host:
    """Answers the library during one call, and keeps what must outlive a reply."""

    def __init__(self, answer):
        self.answer = answer
        self.raised = None
        self.reply = None

    def __call__(self, _context, request, length, reply):
        try:
            answer = self.answer(json.loads(ctypes.string_at(request, length)))
            self.reply = json.dumps(answer).encode()
        except BaseException as error:  # Raised again once the library has returned.
            self.raised = error
            self.reply = json.dumps({"error": type(error).__name__}).encode()
        # The library copies this before it asks again or returns.
        reply[0].data = ctypes.cast(ctypes.c_char_p(self.reply), ctypes.c_void_p).value
        reply[0].length = len(self.reply)


def exchange(library, request, callback):
    request = json.dumps(request).encode()
    reply = Bytes()
    try:
        library.knotrail_call(request, len(request), callback, 0, ctypes.byref(reply))
        answer = json.loads(ctypes.string_at(reply.data, reply.length))
    finally:
        library.knotrail_free(ctypes.byref(reply))
    if "refused" in answer:
        raise refused(answer["refused"])
    return answer["done"]


def check_format(library):
    """Refuse a library that speaks another format than this package."""
    try:
        its = exchange(library, {"do": "format", "caller": FORMAT}, NOBODY)
        said = f"format {its}"
    except BadRequest:
        its, said = None, "a format from before they had numbers"
    if its != FORMAT:
        raise WrongFormat({
            "kind": "format", "library": its, "caller": FORMAT,
            "message": f"this library speaks {said}, the caller format {FORMAT}"})


LIBRARY = load()


def call(do, answer=None, **fields):
    """Make one request. `answer` runs what the library asks for meanwhile."""
    request = {"do": do, **fields}
    if answer is None:
        return exchange(LIBRARY, request, NOBODY)
    host = Host(answer)
    try:
        return exchange(LIBRARY, request, CALLBACK(host))
    except Exception as refusal:
        if host.raised is None:
            raise
        if not isinstance(host.raised, Exception):
            raise host.raised  # Such as KeyboardInterrupt.
        raise refusal from host.raised
    finally:
        host.raised = None


class Handle:
    """Something open in the library, closed with the last reference to it."""

    def __init__(self, number):
        self.number = number
        self._finalizer = weakref.finalize(self, call, "close", handle=number)

    def close(self):
        self._finalizer()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()


def pin(data):
    """The digest that names some bytes."""
    return hashlib.sha256(data).digest()


def bits(number):
    return FLOAT.pack(number).hex()


def from_bits(text):
    return FLOAT.unpack(bytes.fromhex(text))[0]


def optional(text):
    return None if text is None else bytes.fromhex(text)
