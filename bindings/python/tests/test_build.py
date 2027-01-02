"""What the build of the native library refuses, without building it."""

import importlib
import os
import sys
import types
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[3]


class Refused(Exception):
    pass


class App:
    def abort(self, message):
        raise Refused(message)


def hook():
    """The build hook, with a stand-in for hatchling, which a test run need not have."""
    names = ["hatchling", "hatchling.builders", "hatchling.builders.hooks",
             "hatchling.builders.hooks.plugin", "hatchling.builders.hooks.plugin.interface"]
    stubs = {name: types.ModuleType(name) for name in names}
    stubs[names[-1]].BuildHookInterface = object
    with mock.patch.dict(sys.modules, stubs):
        sys.path.insert(0, str(ROOT / "bindings/python"))
        try:
            module = importlib.import_module("build_library")
            module = importlib.reload(module)
        finally:
            sys.path.remove(str(ROOT / "bindings/python"))
    built = module.BuildLibrary()
    built.root, built.app = str(ROOT), App()
    return module, built


class Windows(unittest.TestCase):
    def test_a_build_on_windows_is_refused_with_the_issues_named(self):
        module, built = hook()
        with mock.patch.object(module.sys, "platform", "win32"), \
                mock.patch.dict(os.environ, {}, clear=False):
            os.environ.pop("KNOTRAIL_BUILD_ON_WINDOWS", None)
            with self.assertRaises(Refused) as refused:
                built.initialize("standard", {})
        for named in ("issues/188", "issues/163", "KNOTRAIL_BUILD_ON_WINDOWS"):
            self.assertIn(named, str(refused.exception))

    def test_it_can_be_built_on_windows_when_asked(self):
        module, built = hook()
        with mock.patch.object(module.sys, "platform", "win32"), \
                mock.patch.dict(os.environ, {"KNOTRAIL_BUILD_ON_WINDOWS": "1"}):
            # It gets past the refusal, to the next one.
            with self.assertRaises(Refused) as refused:
                built.initialize("editable", {})
        self.assertIn("editable", str(refused.exception))

    def test_other_systems_are_not_refused_for_being_windows(self):
        module, built = hook()
        with mock.patch.object(module.sys, "platform", "linux"):
            with self.assertRaises(Refused) as refused:
                built.initialize("editable", {})
        self.assertNotIn("Windows", str(refused.exception))


if __name__ == "__main__":
    unittest.main()
