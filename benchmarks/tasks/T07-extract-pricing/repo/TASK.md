# Remove duplicated discount logic

Kind: refactor. Language: Python 3 (standard library only).

`orders.py` and `invoice.py` each contain a copy of the coupon discount rules, and the copies have drifted apart. Move the rules into one function `apply_discount(subtotal, coupon)` in a new module `pricing.py` and make both modules use it. The behaviour in `orders.py` is the correct one. Keep the public functions `orders.total` and `invoice.invoice_total` working.

Rules:
- Do not change anything under `tests/` or `tools/`.
- When you think you are done, run exactly this command from the repository root and make it pass:

  ```
  python -m unittest
  ```
