"""Runs the tests in tests/ against the real module and against each
mutant in tools/mutants/. Passes when the tests pass on the real module
and fail on every mutant."""
import pathlib
import shutil
import subprocess
import sys
import tempfile

MODULE = "interval"
root = pathlib.Path(__file__).resolve().parent.parent


def run(src_dir):
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        shutil.copytree(root / "tests", tmp / "tests")
        shutil.copyfile(src_dir / (MODULE + ".py"), tmp / (MODULE + ".py"))
        r = subprocess.run([sys.executable, "-m", "unittest", "-q"], cwd=tmp,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=120)
        return r.returncode == 0


tests = list((root / "tests").glob("test_*.py"))
if not tests:
    print("no tests found in tests/")
    sys.exit(1)
if not run(root):
    print("the tests fail on the real module")
    sys.exit(1)
survivors = [m.name for m in sorted((root / "tools" / "mutants").iterdir())
             if m.is_dir() and run(m)]
total = len([m for m in (root / "tools" / "mutants").iterdir() if m.is_dir()])
if survivors:
    print("%d of %d mutants survived: %s" % (len(survivors), total, ", ".join(survivors)))
    sys.exit(1)
print("all %d mutants killed" % total)
