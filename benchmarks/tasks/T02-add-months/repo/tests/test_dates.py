import datetime as dt
import unittest
from dates import add_months


class AddMonths(unittest.TestCase):
    def test_plain(self):
        self.assertEqual(add_months(dt.date(2026, 3, 15), 2), dt.date(2026, 5, 15))

    def test_december(self):
        self.assertEqual(add_months(dt.date(2026, 11, 10), 1), dt.date(2026, 12, 10))
        self.assertEqual(add_months(dt.date(2026, 12, 10), 1), dt.date(2027, 1, 10))

    def test_clamp(self):
        self.assertEqual(add_months(dt.date(2026, 1, 31), 1), dt.date(2026, 2, 28))
        self.assertEqual(add_months(dt.date(2028, 1, 31), 1), dt.date(2028, 2, 29))

    def test_negative(self):
        self.assertEqual(add_months(dt.date(2026, 1, 15), -1), dt.date(2025, 12, 15))
        self.assertEqual(add_months(dt.date(2026, 3, 31), -13), dt.date(2025, 2, 28))


if __name__ == "__main__":
    unittest.main()
