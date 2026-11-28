class Inventory:
    def __init__(self):
        self._items = {}

    def add(self, item, qty):
        if qty <= 0:
            raise ValueError("qty must be positive")
        self._items[item] = self._items.get(item, 0) + qty

    def count(self, item):
        return self._items.get(item, 0)
