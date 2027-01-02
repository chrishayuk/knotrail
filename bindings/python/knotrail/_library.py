"""The two C functions and the one that they call back."""

import ctypes
import hashlib
import json
import os
import struct
import sys
import weakref

from ._version import VERSION
from .errors import BadRequest, WrongFormat, refused

# The format of requests and replies that this package speaks.
FORMAT = 2

# Names another library file than the one beside this package, for development.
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


AGAIN = f"python -m pip install --force-reinstall --no-cache-dir knotrail=={VERSION}"


def find():
    """The path of the library, and how to speak of it."""
    named = os.environ.get(VARIABLE)
    if named:
        if not os.path.isfile(named):
            raise ImportError(f"{VARIABLE} names {named}, which is not a file. An installed "
                              "package does not need that variable")
        return named, f"{named}, which {VARIABLE} names,"
    beside = os.path.join(os.path.dirname(os.path.abspath(__file__)),
                          NAMES.get(sys.platform, "libknotrail_c.so"))
    if not os.path.isfile(beside):
        raise ImportError(
            f"the native library of Knotrail is missing: {beside}. If you installed Knotrail, "
            f"install it again: {AGAIN}. In a checkout, bindings/check.sh builds the library, "
            f"and {VARIABLE} names it")
    return beside, beside


def is_cut_off(path):
    """Whether an ELF file ends before its last part. Linux loads such a file and
    then ends the process, so nobody could say why. Other systems refuse it."""
    with open(path, "rb") as file:
        head = file.read(64)
        size = file.seek(0, os.SEEK_END)
    if len(head) < 64 or head[:6] != b"\x7fELF\x02\x01":
        return False  # The system will say what it is.
    offset, = struct.unpack_from("<Q", head, 40)
    length, count = struct.unpack_from("<HH", head, 58)
    return offset + length * count > size


def load():
    path, where = find()
    try:
        if is_cut_off(path):
            raise OSError("the file is too short")
        library = ctypes.CDLL(path)
        declare(library)
    except (OSError, AttributeError) as error:
        raise ImportError(
            f"the native library {where} cannot be used. It is damaged, for another system, or "
            f"not Knotrail's. Try {AGAIN}. The system says: {error}") from error
    check_format(library)
    check_version(library, where)
    return library


def declare(library):
    library.knotrail_call.argtypes = [
        ctypes.c_char_p, ctypes.c_size_t, CALLBACK, ctypes.c_uint64, ctypes.POINTER(Bytes)]
    library.knotrail_call.restype = None
    library.knotrail_free.argtypes = [ctypes.POINTER(Bytes)]
    library.knotrail_free.restype = None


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


def check_version(library, where):
    """Refuse a library of another version, even if it speaks the same format."""
    try:
        its = exchange(library, {"do": "version"}, NOBODY)
    except BadRequest:
        its = "from before it could say its version"
    if its != VERSION:
        raise ImportError(f"this package is Knotrail {VERSION}, but the native library {where} "
                          f"is {its}. Use the two from one build, or try {AGAIN}")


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
