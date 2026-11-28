"""Fails if a frozen file (the acceptance tests) was changed. Line endings
are normalized, so a Windows checkout gives the same hashes."""
import hashlib
import pathlib
import sys

FROZEN = {
    "roman.py": "b7c6aea2f005e7bf9d2a374e9a8defdd127d0d4f00d7aeea07171b1a77ab41d0",
    "tools/check_mutants.py": "c5a70695968082122b1d456e33060e7deb9bbf5d1d736b354b11867e3061485b",
    "tools/mutants/m1-subtractive/roman.py": "3aa789864e17cd69f5b59ea781ab9ca205e367c5752eacaf5916a5663ec35383",
    "tools/mutants/m2-upper-bound/roman.py": "fa6e5e7bd37c1b664386f004c054f9c3107d66ff7e7bb9c433d0d148ddb23003",
    "tools/mutants/m3-zero/roman.py": "c4badb250cdacbe67aaa930ce78e0521f9af0d91be51af5124996e74b786f9b8",
    "tools/mutants/m4-no-roundtrip/roman.py": "f14ea9d5bf785842a981a1214e9c4b0504cde323105a398f535d3a9beaa34602"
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
