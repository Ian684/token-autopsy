import json
import os
import tempfile
import unittest

from todo.cli import main
from todo.format import to_json


def run(path, *argv):
    lines = []
    main(["--file", path, *argv], out=lines.append)
    return "\n".join(lines)


class Todo(unittest.TestCase):
    def setUp(self):
        fd, self.path = tempfile.mkstemp(suffix=".json")
        os.close(fd)
        os.remove(self.path)

    def tearDown(self):
        if os.path.exists(self.path):
            os.remove(self.path)

    def test_text_unchanged(self):
        run(self.path, "add", "milk")
        run(self.path, "add", "eggs")
        self.assertEqual(run(self.path, "list"), "  1 [ ] milk\n  2 [ ] eggs")

    def test_json(self):
        run(self.path, "add", "milk")
        run(self.path, "add", "eggs")
        data = json.loads(run(self.path, "list", "--json"))
        self.assertEqual([d["id"] for d in data], [1, 2])
        self.assertEqual(data[0], {"id": 1, "title": "milk", "done": False})

    def test_to_json_keys(self):
        items = [{"id": 3, "title": "t", "done": True, "extra": 1}]
        self.assertEqual(json.loads(to_json(items)), [{"id": 3, "title": "t", "done": True}])


if __name__ == "__main__":
    unittest.main()
