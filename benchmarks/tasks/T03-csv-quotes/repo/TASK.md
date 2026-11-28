# CSV line parser ignores quotes

Kind: bugfix. Language: Python 3 (standard library only).

`csvmini.parse_line` splits on every comma. It must follow the usual CSV quoting: a field in double quotes may contain commas, and `""` inside a quoted field is one literal quote. Do not use the `csv` module. Fix it.

Rules:
- Do not change anything under `tests/` or `tools/`.
- When you think you are done, run exactly this command from the repository root and make it pass:

  ```
  python -m unittest
  ```
