"""Checks that every task in the suite is a fair task: the baseline repo fails
its done command, the reference solution passes it, and the frozen-file check
passes on both. Runs in a temporary copy; nothing here is changed.

    python benchmarks/tasks/tools/verify_suite.py
"""

import json
import pathlib
import shutil
import subprocess
import sys
import tempfile

TASKS = pathlib.Path(__file__).resolve().parent.parent


def run(argv, cwd):
    argv = [sys.executable if a == "python" else a for a in argv]
    r = subprocess.run(argv, cwd=cwd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=300)
    return r.returncode == 0


def check(task_id):
    spec = json.loads((TASKS / task_id / "spec.json").read_text(encoding="utf-8"))
    checks = {c["check_id"]: c["runner"]["argv"] for c in spec["checks"]}
    problems = []
    with tempfile.TemporaryDirectory() as tmp:
        repo = pathlib.Path(tmp) / "repo"
        shutil.copytree(TASKS / task_id / "repo", repo)
        if run(checks["done"], repo):
            problems.append("baseline already passes")
        if not run(checks["frozen"], repo):
            problems.append("frozen check fails on the baseline")
        solution = TASKS / task_id / "solution"
        for f in solution.rglob("*"):
            if f.is_file():
                dest = repo / f.relative_to(solution)
                dest.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(f, dest)
        if not run(checks["done"], repo):
            problems.append("reference solution does not pass")
        if not run(checks["frozen"], repo):
            problems.append("reference solution changes a frozen file")
    return problems


def main():
    suite = json.loads((TASKS / "suite.json").read_text(encoding="utf-8"))
    failed = 0
    for t in suite["tasks"]:
        problems = check(t["task_id"])
        print("%-24s %s" % (t["task_id"], "ok" if not problems else "; ".join(problems)))
        failed += bool(problems)
    print("%d of %d tasks ok" % (len(suite["tasks"]) - failed, len(suite["tasks"])))
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
