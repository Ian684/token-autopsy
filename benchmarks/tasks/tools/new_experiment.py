"""Creates a manual live A/B experiment for one task of the suite.

    python benchmarks/tasks/tools/new_experiment.py T03-csv-quotes \
        --agent claude-code --model claude-sonnet-5-5 --repeats 10

It writes benchmarks/tasks/experiments/<name>/ (ignored by git):
  manifest.json   frozen experiment manifest (register it before the first run)
  spec.json       copy of the task's acceptance spec
  arms/B/AGENTS.md  the candidate instructions (edit before registering)
  runs.json       the runs file you fill in with session IDs
  STEPS.md        what to do, in order

Arm A is the baseline: the task repo with no instruction file. Arm B adds
arms/B/AGENTS.md (also copied as CLAUDE.md) to the workspace.
Nothing here starts an agent or uses a model.
"""

import argparse
import json
import pathlib
import shutil
import sys

TASKS = pathlib.Path(__file__).resolve().parent.parent

DEFAULT_B = """# Working rules

- Read each file once. Read it again only after it changed.
- After a failing test, change the code before you run the same test again.
- If the same error comes back twice, stop and re-read the error and the code it points to before editing again.
- Run the task's done command once you believe the task is finished.
"""


def main():
    p = argparse.ArgumentParser()
    p.add_argument("task_id")
    p.add_argument("--name", help="experiment folder name (default: <task>-ab)")
    p.add_argument("--agent", default="claude-code", choices=["claude-code", "codex"])
    p.add_argument("--model", default="unknown", help="the model you will run, as your CLI names it")
    p.add_argument("--agent-version", default="unknown", help="e.g. the output of `claude --version`")
    p.add_argument("--repeats", type=int, default=10)
    p.add_argument("--seed", type=int, default=2026)
    p.add_argument("--max-tokens-per-run", type=int, default=2_000_000)
    p.add_argument("--force", action="store_true", help="overwrite an existing folder")
    a = p.parse_args()

    task_dir = TASKS / a.task_id
    if not (task_dir / "spec.json").is_file():
        sys.exit("unknown task: %s (see benchmarks/tasks/suite.json)" % a.task_id)
    name = a.name or a.task_id + "-ab"
    out = TASKS / "experiments" / name
    if out.exists():
        if not a.force:
            sys.exit("%s exists; pass --force to overwrite it" % out)
        shutil.rmtree(out)
    (out / "arms" / "B").mkdir(parents=True)
    shutil.copyfile(task_dir / "spec.json", out / "spec.json")
    (out / "arms" / "B" / "AGENTS.md").write_text(DEFAULT_B, encoding="utf-8")
    spec = json.loads((task_dir / "spec.json").read_text(encoding="utf-8"))
    provider = "claude_code" if a.agent == "claude-code" else "codex"

    manifest = {
        "schema": "token-autopsy-experiment/1",
        "experiment_id": name,
        "hypothesis": "The working rules in arms/B/AGENTS.md use fewer tokens on %s "
                      "without lowering the success rate." % a.task_id,
        "task": {"task_id": a.task_id, "baseline": spec["baseline"], "acceptance": "spec.json"},
        "agent": {"name": a.agent, "model": a.model, "version": a.agent_version},
        "environment": {
            "tools_permissions": "the agent CLI's default permissions in a fresh workspace",
            "machine": "fill in: OS, CPU, RAM",
            "dependency_lock": "none (Python standard library only)",
            "network": "as your agent CLI needs it; nothing else",
            "cache": "a fresh agent session per run",
        },
        "arms": [
            {"arm_id": "A", "role": "baseline", "strategy": "no instruction file"},
            {"arm_id": "B", "role": "candidate", "strategy": "working rules in AGENTS.md / CLAUDE.md",
             "patch": "arms/B/AGENTS.md"},
        ],
        "repeats": a.repeats,
        "seed": a.seed,
        "order": "interleaved",
        "limits": {"max_tokens_per_run": a.max_tokens_per_run,
                   "max_total_tokens": a.max_tokens_per_run * a.repeats * 2},
        "quality_gate": {"non_inferiority_margin": 0.05, "pre_registered": True,
                         "min_runs_per_arm": min(10, a.repeats)},
    }
    (out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    runs = {"schema": "token-autopsy-runs/1", "manifest": "manifest.json", "runs": []}
    (out / "runs.json").write_text(json.dumps(runs, indent=2) + "\n", encoding="utf-8")

    rel = "benchmarks/tasks/experiments/" + name
    steps = f"""# {name}: steps

Agent: {a.agent}, model: {a.model}. {a.repeats} runs per arm, {a.repeats * 2} in total.

1. Optional: edit `arms/B/AGENTS.md`, and fill in `environment.machine` in `manifest.json`.
   After step 2, change nothing in this folder except `runs.json`.
2. Register (freezes the manifest; must happen before the first run):

       token-autopsy benchmark register {rel}/manifest.json

3. See the run order (interleaved, from the seed):

       token-autopsy benchmark plan {rel}/manifest.json

4. For each run in that order (arm X, run number N):

       python benchmarks/tasks/tools/prepare.py {rel} --arm X --run N --dest C:\\ta-runs

   Open a NEW agent session in the printed folder, paste the printed prompt, and let it work
   until it stops. Don't help it. Close the session.
   Then note the session ID (Claude Code: `/status`, or the newest file in ~/.claude/projects;
   Codex: the newest file in ~/.codex/sessions) and add it to `runs.json`:

       {{"arm_id": "X", "session_id": "...", "workspace": "<the printed folder>"}}

   Run the arms in the planned order, one at a time, not side by side.

5. After the last run:

       token-autopsy scan --agent {"claude" if a.agent == "claude-code" else "codex"}
       token-autopsy benchmark verify {rel}/runs.json --yes
       token-autopsy benchmark import {rel}/runs.json
       token-autopsy benchmark compare

   `verify` runs the task's frozen checks in each workspace. Agents often chain the done
   command with others, and the log then cannot show that it passed.

A run you skip or abort still counts: leave it out of `runs.json` and it is stored as cancelled.
"""
    (out / "STEPS.md").write_text(steps, encoding="utf-8")
    print("created %s" % out)
    print("next: read %s/STEPS.md" % rel)


if __name__ == "__main__":
    main()
