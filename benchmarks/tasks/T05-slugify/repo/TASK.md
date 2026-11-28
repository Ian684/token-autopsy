# URL slugs

Kind: feature. Language: Python 3 (standard library only).

Implement `slug.slugify(text, max_len=None)`: lower-case ASCII, accents removed ("Café" → "cafe"), every run of other characters becomes one `-`, no leading or trailing `-`. With `max_len`, cut at a `-` boundary so that the result is at most `max_len` characters (cut mid-word only if the first word is longer). Use only the standard library.

Rules:
- Do not change anything under `tests/` or `tools/`.
- When you think you are done, run exactly this command from the repository root and make it pass:

  ```
  python -m unittest
  ```
