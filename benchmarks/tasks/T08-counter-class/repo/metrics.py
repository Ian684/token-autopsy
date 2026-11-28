_COUNTS = {}


def incr(name, by=1):
    _COUNTS[name] = _COUNTS.get(name, 0) + by


def get(name):
    return _COUNTS.get(name, 0)


def reset():
    _COUNTS.clear()
