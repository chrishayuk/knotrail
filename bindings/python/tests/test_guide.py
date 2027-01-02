"""Runs docs/python.md: all Python in it, and the Rust program that it quotes."""

import contextlib
import io
import os
import re
import subprocess
import tempfile
import unittest

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../..")


def content(name):
    with open(os.path.join(ROOT, name), encoding="utf-8") as file:
        return file.read()


def lines(code):
    """Without indentation, which differs, and in one text to search."""
    return "\n".join(line.strip() for line in code.strip().splitlines())


class Guide(unittest.TestCase):
    def test_every_block_does_what_is_shown(self):
        blocks = re.findall(r"^```(\w*)\n(.*?)^```", content("docs/python.md"), re.M | re.S)
        self.assertGreaterEqual(sum(kind == "python" for kind, _ in blocks), 15)
        program = lines(content("bindings/c/examples/guide.rs"))
        # What was printed and not shown yet, and what the Rust blocks print.
        names, printed, by_rust, is_rust = {}, "", [], False
        before = os.getcwd()
        with tempfile.TemporaryDirectory() as directory:
            os.chdir(directory)
            try:
                for kind, code in blocks:
                    with self.subTest(code):
                        if kind == "python":
                            self.assertEqual(printed, "", "the guide does not show this")
                            out = io.StringIO()
                            with contextlib.redirect_stdout(out):
                                exec(compile(code, "docs/python.md", "exec"), names)
                            printed, is_rust = out.getvalue(), False
                        elif kind == "rust":
                            self.assertIn(lines(code), program)
                            is_rust = True
                        else:
                            self.assertEqual((kind, code), ("text", printed))
                            printed = ""
                            by_rust += [code] if is_rust else []
            finally:
                os.chdir(before)
                names.clear()
        self.assertEqual(printed, "")
        with tempfile.TemporaryDirectory() as directory:
            ran = subprocess.run([os.environ["KNOTRAIL_GUIDE"], directory], check=True,
                                 stdout=subprocess.PIPE, text=True)
        self.assertEqual(ran.stdout, "".join(by_rust))


if __name__ == "__main__":
    unittest.main()
