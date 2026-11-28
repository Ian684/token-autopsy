"""Fails if a frozen file (the acceptance tests) was changed. Line endings
are normalized, so a Windows checkout gives the same hashes."""
import hashlib
import pathlib
import sys

FROZEN = {
    "tests/test_metrics.py": "89e04f7e510aece798a6b67cf7915d50f6351af82480faecc8efe686dae08520"
}

root = pathlib.Path(__file__).resolve().parent.parent
bad = []
for rel, want in sorted(FROZEN.items()):
    p = root / rel
    got = None
    if p.is_file():
        got = hashlib.sha256(p.read_bytes().replace(b"\r\n", b"\n")).hexdigest()
    if got != want:
        bad.append(rel)
if bad:
    print("frozen files changed or missing: " + ", ".join(bad))
    sys.exit(1)
print("frozen files unchanged (%d)" % len(FROZEN))
