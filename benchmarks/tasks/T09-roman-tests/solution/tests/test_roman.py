import unittest
from roman import from_roman, to_roman


class Roman(unittest.TestCase):
    def test_values(self):
        for n, s in [(1, "I"), (4, "IV"), (9, "IX"), (14, "XIV"), (40, "XL"),
                     (1994, "MCMXCIV"), (3999, "MMMCMXCIX")]:
            self.assertEqual(to_roman(n), s)
            self.assertEqual(from_roman(s), n)

    def test_range(self):
        for n in (0, -1, 4000):
            with self.assertRaises(ValueError):
                to_roman(n)

    def test_invalid(self):
        for s in ("", "IIII", "IM", "ABC", "VX"):
            with self.assertRaises(ValueError):
                from_roman(s)


if __name__ == "__main__":
    unittest.main()
