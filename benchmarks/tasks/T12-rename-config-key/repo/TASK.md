# Rename a config key with a deprecation path

Kind: cross-file. Language: Python 3 (standard library only).

Rename the config key `timeout` to `timeout_s` everywhere: `app/config.py` (loading and defaults), `app/client.py` (which reads it) and `README.md`. Old config files that still use `timeout` must keep working: the value is used and a `DeprecationWarning` is issued. If both keys are present, `timeout_s` wins.

Rules:
- Do not change anything under `tests/` or `tools/`.
- When you think you are done, run exactly this command from the repository root and make it pass:

  ```
  python -m unittest
  ```
