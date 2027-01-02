"""Run every test here, and fail if some of them were not found.

Without a count, a test file with another name is missed and nobody notices:
before Python 3.12 a run of no tests at all passes.
"""

import faulthandler
import os
import sys
import unittest

OLDEST = (3, 9)
# Seconds before a run that got stuck shows where, and fails.
PATIENCE = 600
# Raise this with every test that is added.
EXPECTED = 123


def main():
    print("Python", sys.version.replace("\n", " "), flush=True)
    if sys.version_info < OLDEST:
        return f"Python {OLDEST[0]}.{OLDEST[1]} or newer is needed"
    faulthandler.dump_traceback_later(PATIENCE, exit=True)
    tests = unittest.defaultTestLoader.discover(os.path.dirname(os.path.abspath(__file__)))
    result = unittest.TextTestRunner().run(tests)
    ran = result.testsRun - len(result.skipped)
    if ran < EXPECTED:
        return f"{ran} tests ran, {EXPECTED} were expected"
    return not result.wasSuccessful()


if __name__ == "__main__":
    sys.exit(main())
