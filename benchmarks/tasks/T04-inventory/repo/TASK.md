# Inventory: remove and low-stock report

Kind: feature. Language: Python 3 (standard library only).

Add two methods to `inventory.Inventory`: `remove(item, qty)` lowers the count and raises `KeyError` for an unknown item and `ValueError` when qty is not positive or more than is in stock (the stock must stay unchanged on error); `low_stock(threshold)` returns the sorted names whose count is below the threshold.

Rules:
- Do not change anything under `tests/` or `tools/`.
- When you think you are done, run exactly this command from the repository root and make it pass:

  ```
  python -m unittest
  ```
