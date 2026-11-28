# Replace global state with a class

Kind: refactor. Language: Python 3 (standard library only).

`metrics.py` keeps counters in a module-level dict, so tests leak into each other. Add a class `Metrics` with `incr(name, by=1)`, `get(name)` and `reset()`, each instance with its own counters. Keep the module functions `incr`, `get` and `reset` working as before by delegating to one default instance.

Rules:
- Do not change anything under `tests/` or `tools/`.
- When you think you are done, run exactly this command from the repository root and make it pass:

  ```
  python -m unittest
  ```
