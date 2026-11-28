import unittest
from textstats import word_count, longest_word


class WordCount(unittest.TestCase):
    def test_simple(self):
        self.assertEqual(word_count("a b c"), 3)

    def test_repeated_whitespace(self):
        self.assertEqual(word_count("a  b\t\tc\n\nd"), 4)

    def test_blank(self):
        self.assertEqual(word_count(""), 0)
        self.assertEqual(word_count("   \n"), 0)

    def test_longest(self):
        self.assertEqual(longest_word("hi  there\nfriend"), "friend")
        self.assertEqual(longest_word("  "), "")


if __name__ == "__main__":
    unittest.main()
