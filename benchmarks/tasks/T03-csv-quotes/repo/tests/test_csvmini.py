import unittest
from csvmini import parse_line


class ParseLine(unittest.TestCase):
    def test_plain(self):
        self.assertEqual(parse_line("a,b,c\n"), ["a", "b", "c"])

    def test_quoted_comma(self):
        self.assertEqual(parse_line('x,"1,5",y'), ["x", "1,5", "y"])

    def test_escaped_quote(self):
        self.assertEqual(parse_line('"say ""hi""",2'), ['say "hi"', "2"])

    def test_empty_fields(self):
        self.assertEqual(parse_line(",,"), ["", "", ""])
        self.assertEqual(parse_line('""'), [""])


if __name__ == "__main__":
    unittest.main()
