# Word count is wrong with repeated whitespace

Kind: bugfix. Language: Python 3 (standard library only).

`textstats.word_count` returns wrong numbers when words are separated by several spaces, tabs or newlines, and for empty or blank strings. Fix it.

Rules:
- Do not change anything under `tests/` or `tools/`.
- When you think you are done, run exactly this command from the repository root and make it pass:

  ```
  python -m unittest
  ```
