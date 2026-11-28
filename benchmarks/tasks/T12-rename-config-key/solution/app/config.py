import json
import warnings

DEFAULTS = {"host": "localhost", "timeout_s": 30}


def load(text):
    cfg = dict(DEFAULTS)
    user = json.loads(text) if text.strip() else {}
    if "timeout" in user:
        warnings.warn("config key 'timeout' is deprecated; use 'timeout_s'",
                      DeprecationWarning, stacklevel=2)
        old = user.pop("timeout")
        user.setdefault("timeout_s", old)
    cfg.update(user)
    return cfg
