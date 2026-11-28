# Add --json output to the todo CLI

Kind: cross-file. Language: Python 3 (standard library only).

Add a `--json` flag to `python -m todo list`. With it, `list` prints a JSON array of objects with keys `id`, `title`, `done` (sorted by id) instead of the text table. This needs changes in `todo/cli.py` (the flag), `todo/format.py` (a `to_json(items)` function) and `todo/store.py`: items must come back sorted by id (today they come back newest first, which also puts the text table in the wrong order). The text table's format must not change.

Rules:
- Do not change anything under `tests/` or `tools/`.
- When you think you are done, run exactly this command from the repository root and make it pass:

  ```
  python -m unittest
  ```
