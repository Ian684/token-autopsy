import unittest

import metrics
from metrics import Metrics


class Instances(unittest.TestCase):
    def test_independent(self):
        a, b = Metrics(), Metrics()
        a.incr("x")
        a.incr("x", by=4)
        self.assertEqual(a.get("x"), 5)
        self.assertEqual(b.get("x"), 0)
        a.reset()
        self.assertEqual(a.get("x"), 0)

    def test_module_functions(self):
        metrics.reset()
        metrics.incr("hits", 2)
        self.assertEqual(metrics.get("hits"), 2)
        self.assertEqual(Metrics().get("hits"), 0)
        metrics.reset()
        self.assertEqual(metrics.get("hits"), 0)

    def test_no_module_dict(self):
        self.assertFalse(hasattr(metrics, "_COUNTS"))


if __name__ == "__main__":
    unittest.main()
