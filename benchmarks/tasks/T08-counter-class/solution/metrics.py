class Metrics:
    def __init__(self):
        self._counts = {}

    def incr(self, name, by=1):
        self._counts[name] = self._counts.get(name, 0) + by

    def get(self, name):
        return self._counts.get(name, 0)

    def reset(self):
        self._counts.clear()


_DEFAULT = Metrics()


def incr(name, by=1):
    _DEFAULT.incr(name, by)


def get(name):
    return _DEFAULT.get(name)


def reset():
    _DEFAULT.reset()
