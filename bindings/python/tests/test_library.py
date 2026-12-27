"""What is said when the native library is not there or is not the right one."""

import os
import re
import tempfile
import unittest
from unittest import mock

import knotrail as kt
from test_requests import Pretended, content

LIBRARY = kt._library


class Library(unittest.TestCase):
    def named(self, path):
        with mock.patch.dict(os.environ, {LIBRARY.VARIABLE: path}):
            with self.assertRaises(ImportError) as caught:
                LIBRARY.load()
        self.assertIn(path, str(caught.exception))
        self.assertIn(LIBRARY.VARIABLE, str(caught.exception))
        return str(caught.exception)

    def test_a_library_that_is_missing_or_damaged_is_named(self):
        with tempfile.TemporaryDirectory() as directory:
            path = os.path.join(directory, "library")
            self.assertIn("not a file", self.named(path))
            with open(path, "wb") as file:
                file.write(b"no library")
            self.assertIn("damaged", self.named(path))
            with open(LIBRARY.find()[0], "rb") as whole, open(path, "wb") as file:
                file.write(whole.read()[:1_000_000])
            self.assertIn("damaged", self.named(path))
            self.assertFalse(LIBRARY.is_cut_off(LIBRARY.find()[0]))

    def test_a_library_of_another_version_is_refused_by_both_versions(self):
        self.assertIsNone(LIBRARY.check_version(LIBRARY.LIBRARY, "here"))
        old = {"refused": {"kind": "request", "message": "there is no request version"}}
        for reply, its in (({"done": "0.0.1"}, "0.0.1"), (old, "before it could say")):
            with self.assertRaises(ImportError) as caught:
                LIBRARY.check_version(Pretended(reply), "there")
            for part in (its, LIBRARY.VERSION, "there"):
                self.assertIn(part, str(caught.exception))

    def test_every_manifest_names_the_version_of_the_package(self):
        for name in ("Cargo.toml", "bindings/c/Cargo.toml"):
            version = re.search(r'^version = "(.+)"$', content(name), re.M)[1]
            self.assertEqual(version, LIBRARY.VERSION, name)


if __name__ == "__main__":
    unittest.main()
