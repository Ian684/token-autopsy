# LRU cache

Kind: feature. Language: Python 3 (standard library only).

Implement `lru.LRUCache(capacity)` with `get(key, default=None)`, `put(key, value)` and `len()`. When full, `put` of a new key evicts the least recently used entry; both `get` hits and `put` count as a use. `capacity` must be at least 1 (`ValueError` otherwise). Do not use `functools.lru_cache`.

Rules:
- Do not change anything under `tests/` or `tools/`.
- When you think you are done, run exactly this command from the repository root and make it pass:

  ```
  python -m unittest
  ```
