"""Fails if a frozen file (the acceptance tests) was changed. Line endings
are normalized, so a Windows checkout gives the same hashes."""
import hashlib
import pathlib
import sys

FROZEN = {
    "tests/test_inventory.py": "1b6bdf1dcd67b51d66ccec6225a8019e71764180c462fbb4b860c3ba47e5a18e"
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
