import pathlib
import unittest
import warnings

from app import config
from app.client import Client

ROOT = pathlib.Path(__file__).resolve().parent.parent


class Rename(unittest.TestCase):
    def test_new_key(self):
        self.assertEqual(config.load('{"timeout_s": 5}')["timeout_s"], 5)
        self.assertEqual(config.load("")["timeout_s"], 30)
        self.assertNotIn("timeout", config.load(""))

    def test_old_key_warns(self):
        with warnings.catch_warnings(record=True) as w:
            warnings.simplefilter("always")
            cfg = config.load('{"timeout": 7}')
        self.assertEqual(cfg["timeout_s"], 7)
        self.assertTrue(any(issubclass(x.category, DeprecationWarning) for x in w))

    def test_new_wins(self):
        with warnings.catch_warnings():
            warnings.simplefilter("ignore")
            self.assertEqual(config.load('{"timeout": 7, "timeout_s": 9}')["timeout_s"], 9)

    def test_client(self):
        self.assertEqual(Client('{"timeout_s": 3}').timeout, 3)

    def test_readme(self):
        text = (ROOT / "README.md").read_text(encoding="utf-8")
        self.assertIn("timeout_s", text)


if __name__ == "__main__":
    unittest.main()
