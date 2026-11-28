"""Fails if a frozen file (the acceptance tests) was changed. Line endings
are normalized, so a Windows checkout gives the same hashes."""
import hashlib
import pathlib
import sys

FROZEN = {
    "tests/test_lru.py": "6b4bd4f6ba678e2a748d6dcbd6fdf68c7d49d9418d3683221b3a7ac05e3e9ff5"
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
