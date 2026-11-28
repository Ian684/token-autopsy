class Inventory:
    def __init__(self):
        self._items = {}

    def add(self, item, qty):
        if qty <= 0:
            raise ValueError("qty must be positive")
        self._items[item] = self._items.get(item, 0) + qty

    def count(self, item):
        return self._items.get(item, 0)

    def remove(self, item, qty):
        if item not in self._items:
            raise KeyError(item)
        if qty <= 0 or qty > self._items[item]:
            raise ValueError("bad qty")
        self._items[item] -= qty

    def low_stock(self, threshold):
        return sorted(k for k, v in self._items.items() if v < threshold)
