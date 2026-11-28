"""Makes a clean workspace for one run of a task, and prints the prompt.

Single task, no experiment:
    python benchmarks/tasks/tools/prepare.py T03-csv-quotes --dest C:\\ta-runs

One run of an A/B experiment made by new_experiment.py:
    python benchmarks/tasks/tools/prepare.py benchmarks/tasks/experiments/T03-csv-quotes-ab \
        --arm B --run 3 --dest C:\\ta-runs

The workspace is a copy of the task's baseline repo, outside this checkout,
so the agent cannot see the reference solution. When git is installed the
baseline is committed, so `git diff` shows what the agent changed.
"""

import argparse
import json
import pathlib
import shutil
import subprocess
import sys

TASKS = pathlib.Path(__file__).resolve().parent.parent
PROMPT = "Read TASK.md in this folder and complete the task it describes."


def main():
    p = argparse.ArgumentParser()
    p.add_argument("target", help="a task id, or an experiment folder")
    p.add_argument("--arm", help="arm id (experiments only)")
    p.add_argument("--run", type=int, help="run number (experiments only)")
    p.add_argument("--dest", required=True, help="folder for workspaces, outside this checkout")
    a = p.parse_args()

    dest_root = pathlib.Path(a.dest).resolve()
    if TASKS.parent.parent.resolve() in [dest_root, *dest_root.parents]:
        sys.exit("--dest must be outside the token-autopsy checkout, or the agent could read the solutions")

    target = pathlib.Path(a.target)
    patch = None
    if (target / "manifest.json").is_file():
        manifest = json.loads((target / "manifest.json").read_text(encoding="utf-8"))
        if not a.arm or not a.run:
            sys.exit("an experiment needs --arm and --run")
        arms = {x["arm_id"]: x for x in manifest["arms"]}
        if a.arm not in arms:
            sys.exit("unknown arm %s (have: %s)" % (a.arm, ", ".join(arms)))
        if not 1 <= a.run <= manifest["repeats"]:
            sys.exit("--run must be 1..%d" % manifest["repeats"])
        task_id = manifest["task"]["task_id"]
        if arms[a.arm].get("patch"):
            patch = target / arms[a.arm]["patch"]
        name = "%s-%s-%02d" % (manifest["experiment_id"], a.arm, a.run)
    else:
        task_id = a.target
        name = task_id
    src = TASKS / task_id / "repo"
    if not src.is_dir():
        sys.exit("unknown task: %s" % task_id)

    ws = dest_root / name
    if ws.exists():
        sys.exit("%s already exists: every run needs a fresh workspace (delete it or pick another --run)" % ws)
    shutil.copytree(src, ws, ignore=shutil.ignore_patterns("__pycache__"))
    if patch is not None:
        text = patch.read_text(encoding="utf-8")
        (ws / "AGENTS.md").write_text(text, encoding="utf-8")
        (ws / "CLAUDE.md").write_text(text, encoding="utf-8")
    if shutil.which("git"):
        q = {"cwd": ws, "stdout": subprocess.DEVNULL, "stderr": subprocess.DEVNULL}
        subprocess.run(["git", "init", "-q"], check=True, **q)
        subprocess.run(["git", "add", "-A"], check=True, **q)
        subprocess.run(["git", "-c", "user.name=baseline", "-c", "user.email=baseline@invalid",
                        "commit", "-q", "-m", "baseline " + task_id], check=True, **q)

    print("workspace: %s" % ws)
    print("prompt:    %s" % PROMPT)
    print("afterwards, optional check (add-spec once per task):")
    print("  token-autopsy progress add-spec %s" % (TASKS / task_id / "spec.json"))
    print("  token-autopsy progress run %s@<version printed by add-spec> --repo %s --yes" % (task_id, ws))


if __name__ == "__main__":
    main()
