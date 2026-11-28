# add_months crashes at the end of a month

Kind: bugfix. Language: Python 3 (standard library only).

`dates.add_months(date, n)` raises an error for dates like 31 January + 1 month, and is wrong for negative `n` across a year boundary. The result must clamp to the last day of the target month. Fix it.

Rules:
- Do not change anything under `tests/` or `tools/`.
- When you think you are done, run exactly this command from the repository root and make it pass:

  ```
  python -m unittest
  ```
