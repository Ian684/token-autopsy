import unittest
from slug import slugify


class Slugify(unittest.TestCase):
    def test_basic(self):
        self.assertEqual(slugify("Hello, World!"), "hello-world")

    def test_accents(self):
        self.assertEqual(slugify("Café Déjà Vu"), "cafe-deja-vu")

    def test_edges(self):
        self.assertEqual(slugify("  --a__b--  "), "a-b")
        self.assertEqual(slugify("!!!"), "")

    def test_max_len(self):
        self.assertEqual(slugify("one two three", max_len=9), "one-two")
        self.assertEqual(slugify("one two three", max_len=7), "one-two")
        self.assertEqual(slugify("extraordinary", max_len=5), "extra")
        self.assertEqual(slugify("a b", max_len=10), "a-b")


if __name__ == "__main__":
    unittest.main()
