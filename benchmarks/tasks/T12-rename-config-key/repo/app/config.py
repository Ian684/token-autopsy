import json

DEFAULTS = {"host": "localhost", "timeout": 30}


def load(text):
    cfg = dict(DEFAULTS)
    cfg.update(json.loads(text) if text.strip() else {})
    return cfg
