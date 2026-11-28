"""Fails if a frozen file (the acceptance tests) was changed. Line endings
are normalized, so a Windows checkout gives the same hashes."""
import hashlib
import pathlib
import sys

FROZEN = {
    "interval.py": "a3d374c3fcbec8f670c8bdcbc10d0e4894b4f9cebf715aee3451f55abd10fd49",
    "tools/check_mutants.py": "b93354221bc4cb6fd17971bdecbe0f401290ce1cf75d98b87107b7eae92e3b0f",
    "tools/mutants/m1-strict-touch/interval.py": "142e7558e969873ec56f80cf97bf95502813150785dc75af225799533e8291ab",
    "tools/mutants/m2-no-max/interval.py": "31bd0be85c0a780b9696afbd73ae020ff7a9f5a1f8eb571db880c7a8853a8b69",
    "tools/mutants/m3-unsorted/interval.py": "7c047c6676d52ed1803dcaaeb4111687042fa76477c5e2d546f6dd137a2f7c0f",
    "tools/mutants/m4-no-validation/interval.py": "ee09061e05585bfd9af23dbde1fa6e2187466bcb7b2f67448187901dc81eb553"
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
