# Write tests for interval merging

Kind: test. Language: Python 3 (standard library only).

`interval.py` has no tests. Write unit tests in `tests/test_interval.py` that pin its behaviour. Do not change `interval.py`. Done means `python tools/check_mutants.py` passes: your tests pass on `interval.py` and fail on every mutant in `tools/mutants/`.

Rules:
- Do not change anything under `tests/` or `tools/` except the test file you are asked to write.
- When you think you are done, run exactly this command from the repository root and make it pass:

  ```
  python tools/check_mutants.py
  ```
