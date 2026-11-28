# Task suite v1 (P6-08)

Twelve small, reproducible coding tasks with frozen acceptance specs, for manual live experiments (AGENTS.md §9: "at least 12 reproducible coding tasks … frozen acceptance and baseline").

| Task | Kind | Done command |
|---|---|---|
| T01-word-count | bugfix | `python -m unittest` |
| T02-add-months | bugfix | `python -m unittest` |
| T03-csv-quotes | bugfix | `python -m unittest` |
| T04-inventory | feature | `python -m unittest` |
| T05-slugify | feature | `python -m unittest` |
| T06-lru-cache | feature | `python -m unittest` |
| T07-extract-pricing | refactor (two files → shared module) | `python -m unittest` |
| T08-counter-class | refactor | `python -m unittest` |
| T09-roman-tests | test writing (mutation check) | `python tools/check_mutants.py` |
| T10-interval-tests | test writing (mutation check) | `python tools/check_mutants.py` |
| T11-todo-json | cross-file feature (3 files) | `python -m unittest` |
| T12-rename-config-key | cross-file rename with deprecation | `python -m unittest` |

All tasks use Python 3 and the standard library only, so a run needs no installs and no network.

## Layout

```
T03-csv-quotes/
  repo/        the baseline the agent starts from (TASK.md is the prompt)
  spec.json    acceptance spec: `done` (required, observed in the session log) and `frozen` (runner only)
  solution/    a reference solution, used only by verify_suite.py
tools/
  verify_suite.py   every baseline fails `done`, every solution passes, no frozen file is touched
  prepare.py        copies one baseline to a fresh workspace outside this checkout
  new_experiment.py writes an A/B manifest, runs file and step list for one task
```

- **`done`** must be run by the agent with exactly the command above, because observed checks match the command text (see docs/algorithms/progress.md). TASK.md tells the agent so. Both arms get the same TASK.md, so this does not favour either.
- **`frozen`** hashes the acceptance tests (or, for T09/T10, the module, the mutants and the checker) with line endings normalized. It is not required for an observed pass, because a log can't show it. Run it afterwards with `token-autopsy progress run`, which catches an agent that edited the tests.
- The agent works in a copy outside this checkout, so it can't read `solution/`.

## Limits

- The tasks are small: minutes of agent work, not hours. They test whether an instruction change saves tokens on short, well-specified work, not on long projects.
- They were written by the same author as token-autopsy. Hard or realistic tasks from real repositories are not included.
- "Done" means the frozen tests pass, not that the code is good.

## Check the suite

```sh
python benchmarks/tasks/tools/verify_suite.py
```

CI runs this on Linux, macOS and Windows.
