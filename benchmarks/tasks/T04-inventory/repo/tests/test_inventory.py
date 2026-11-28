import unittest
from inventory import Inventory


class Remove(unittest.TestCase):
    def setUp(self):
        self.inv = Inventory()
        self.inv.add("bolt", 5)

    def test_remove(self):
        self.inv.remove("bolt", 2)
        self.assertEqual(self.inv.count("bolt"), 3)

    def test_unknown(self):
        with self.assertRaises(KeyError):
            self.inv.remove("nut", 1)

    def test_bad_qty_keeps_stock(self):
        for q in (0, -1, 6):
            with self.assertRaises(ValueError):
                self.inv.remove("bolt", q)
        self.assertEqual(self.inv.count("bolt"), 5)

    def test_low_stock(self):
        self.inv.add("nut", 1)
        self.inv.add("gear", 10)
        self.assertEqual(self.inv.low_stock(6), ["bolt", "nut"])
        self.assertEqual(self.inv.low_stock(1), [])


if __name__ == "__main__":
    unittest.main()
