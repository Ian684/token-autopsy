import pathlib
import unittest

import invoice
import orders
from pricing import apply_discount

ROOT = pathlib.Path(__file__).resolve().parent.parent


class Pricing(unittest.TestCase):
    def test_rules(self):
        self.assertAlmostEqual(apply_discount(50, "TEN"), 45)
        self.assertEqual(apply_discount(50, "HALF"), 50)
        self.assertEqual(apply_discount(200, "HALF"), 100)
        self.assertEqual(apply_discount(80, None), 80)

    def test_both_modules_agree(self):
        lines = [(2, 30)]
        self.assertEqual(orders.total(lines, "HALF"), 60)
        self.assertEqual(invoice.invoice_total(lines, "HALF"), 60)
        self.assertEqual(invoice.invoice_total([(1, 200)], "HALF", shipping=5), 105)

    def test_no_duplicate_rules(self):
        for name in ("orders.py", "invoice.py"):
            src = (ROOT / name).read_text(encoding="utf-8")
            self.assertNotIn('"HALF"', src, name)
            self.assertIn("apply_discount", src, name)


if __name__ == "__main__":
    unittest.main()
