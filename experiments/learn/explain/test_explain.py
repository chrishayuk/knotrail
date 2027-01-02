import unittest
from guard import tapes, train, match, p, q, outcomes
from product import event
from lemma import verify, train as mine, freeze, stage2
from evidence import counter, qualify, law, n


class Checks(unittest.TestCase):
    def test_independent_transition(self):
        rules = train()
        for b, bits in list(tapes())[::11]:
            for rule, m in [("extra", "extend"), ("new", "switch")]:
                test = rules[rule]["clause"]
                s = 0, 0, 0, -1
                net = count = 0
                for i, v in enumerate(bits):
                    s, u, c = event(s, i, v, m, test)
                    net += u
                    count += c
                feature, r, _ = outcomes(bits, rule)
                ref = r if match(feature, test) else outcomes(bits, "base")[1]
                self.assertEqual((int(s[1] != 0), int(s[1] == 3), net, count), ref)

    def test_observable_only(self):
        for onset in (36, 52):
            bits = [int(t >= onset) for t in range(64)]
            self.assertEqual(outcomes(bits, "new")[0], (0, 0, 0, 0, 0))

    def test_checked_step(self):
        a = mine()
        b = stage2(a)
        self.assertTrue(verify(b["left"], b["right"], b["steps"]))
        for j in range(len(b["steps"])):
            self.assertFalse(
                verify(b["left"], b["right"], b["steps"][:j] + b["steps"][j + 1 :])
            )

    def test_alias(self):
        x = ("&", 0, 1)
        y = ("&", 0, 2)
        p = (0, 2, 1, 3, 4, 5)
        self.assertIsNone(counter(x, y, p))
        self.assertEqual(qualify(x, y, p, law(range(n), [2] * n)), (True, 0))
        self.assertEqual(
            qualify(x, y, p, law([0, 0, 2, 3, 4, 5], [2] * n)), (False, 1024)
        )
