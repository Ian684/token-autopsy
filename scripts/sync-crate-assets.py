"""Copy the repository files that crates embed with include_str! into each
crate's own assets/ folder, so `cargo package` can include them.

The repository copy is the source of truth. crates/bench/tests/crate_assets.rs
fails when a crate copy differs from it; run this script to fix that.

    python scripts/sync-crate-assets.py
"""

import pathlib
import re
import shutil

ROOT = pathlib.Path(__file__).resolve().parent.parent
PATTERN = re.compile(r'include_str!\(\s*"\.\./assets/([^"]+)"\s*\)')


def main() -> None:
    copied = 0
    for src in sorted((ROOT / "crates").glob("*/src/**/*.rs")):
        crate = src.parents[len(src.relative_to(ROOT / "crates").parts) - 2]
        for rel in PATTERN.findall(src.read_text(encoding="utf-8")):
            origin = ROOT / rel
            target = crate / "assets" / rel
            target.parent.mkdir(parents=True, exist_ok=True)
            if not target.exists() or target.read_bytes() != origin.read_bytes():
                shutil.copyfile(origin, target)
                copied += 1
    print(f"updated {copied} file(s)")


if __name__ == "__main__":
    main()
