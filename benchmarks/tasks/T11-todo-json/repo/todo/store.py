import json
import pathlib


class Store:
    def __init__(self, path):
        self.path = pathlib.Path(path)

    def items(self):
        if not self.path.exists():
            return []
        return json.loads(self.path.read_text(encoding="utf-8"))

    def add(self, title):
        items = self.items()
        new_id = max((i["id"] for i in items), default=0) + 1
        items.insert(0, {"id": new_id, "title": title, "done": False})
        self.path.write_text(json.dumps(items), encoding="utf-8")
        return new_id
