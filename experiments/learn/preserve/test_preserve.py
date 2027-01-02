from unittest import TestCase
from algebra import example
from check import verify
from finite import BASE, domain
from search import discover


class Check(TestCase):
    def test_unresolved(self):
        a, b = example("x", "y")
        trace, work, _ = discover(a, b, 1)
        self.assertIsNone(trace)
        self.assertEqual(work, 1)
        self.assertFalse(verify(a, b, trace))

    def test_repeated_variable(self):
        a = ("+", ("*", "u", "x"), ("*", "v", "y"))
        b = ("*", "u", ("+", "x", "y"))
        self.assertFalse(verify(a, b, [dict(rule=4, path=[])]))
        self.assertTrue(
            verify(("+", a[1], ("*", "u", "y")), b, [dict(rule=4, path=[])])
        )

    def test_bad_rules_and_ports(self):
        a, b = ("+", "x", "y"), ("+", "y", "x")
        for step in [
            dict(rule=99, path=[]),
            dict(rule=0, path=[2]),
            dict(rule=0, path=[0]),
            dict(rule=0, path=[], result=b),
        ]:
            self.assertFalse(verify(a, b, [step]))
        self.assertTrue(verify(a, b, [dict(rule=0, path=[])]))
        self.assertFalse(verify(a, b, [dict(rule=0, path=[])], "checked-i16"))

    def test_clock_assumption(self):
        q = BASE[:3] + (52,) + BASE[4:]
        for disabled in [None, 52]:
            tree, project, _, joint, clear = domain(36, False, disabled)
            a, b = tree(BASE)[0], tree(q)[0]
            self.assertNotEqual(project(a, 1, False), project(b, 1, False))
            self.assertEqual(
                project(a, 1, True) == project(b, 1, True), disabled is None
            )
            self.assertTrue(any(flags[1] for flags, *_ in joint(a, b)))
            clear()
