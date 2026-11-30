"""Builds the read-only online demo (GitHub Pages) of the Web Studio.

    python scripts/static-demo/snapshot.py BINARY WEB_DIST OUT_DIR

BINARY is a token-autopsy binary, WEB_DIST the output of
`pnpm build:static-demo`. The script starts `BINARY dashboard --demo`, which
serves only bundled synthetic data, saves the GET responses the pages ask for
into OUT_DIR/api/<key>.json, and copies the web build next to them. Keys are
the same hash as `staticKey` in apps/web/src/api.ts. Nothing here reads the
user's data: `--demo` never opens the database.
"""

import json
import re
import shutil
import subprocess
import sys
import time
import urllib.parse
import urllib.request
from pathlib import Path


def fnv(data: bytes, seed: int) -> str:
    h = seed
    for b in data:
        h ^= b
        h = (h * 0x01000193) & 0xFFFFFFFF
    return f"{h:08x}"


def static_key(path: str) -> str:
    b = path.encode("utf-8")
    return fnv(b, 0x811C9DC5) + fnv(b, 0x2166136B)


def enc(s: str) -> str:
    """encodeURIComponent."""
    return urllib.parse.quote(s, safe="-_.!~*'()")


def qs(params: dict) -> str:
    """The web client's qs(): drops empty values, keeps insertion order."""
    kept = {k: str(v) for k, v in params.items() if v not in (None, "")}
    return "?" + urllib.parse.urlencode(kept) if kept else ""


def main() -> int:
    if len(sys.argv) != 4:
        print(__doc__)
        return 2
    binary, web_dist, out = (Path(a) for a in sys.argv[1:])
    if not (web_dist / "index.html").is_file():
        print(f"{web_dist} has no index.html; run `pnpm build:static-demo` first")
        return 1
    if out.exists():
        shutil.rmtree(out)
    shutil.copytree(web_dist, out)
    (out / "api").mkdir()

    proc = subprocess.Popen(
        [str(binary), "dashboard", "--demo"],
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    )
    try:
        base = token = None
        start = time.time()
        while time.time() - start < 60:
            line = proc.stdout.readline()
            m = re.search(r"(http://127\.0\.0\.1:\d+)/#token=([0-9a-f]+)", line or "")
            if m:
                base, token = m.group(1), m.group(2)
                break
        if not token:
            print("dashboard did not print its link")
            return 1

        saved = {}

        def get(path: str):
            if path in saved:
                return saved[path]
            req = urllib.request.Request(
                f"{base}/api/v1{path}", headers={"Authorization": f"Bearer {token}"}
            )
            try:
                with urllib.request.urlopen(req, timeout=60) as r:
                    body = r.read()
            except urllib.error.HTTPError as e:
                print(f"  skip {path}: HTTP {e.code}")
                saved[path] = None
                return None
            (out / "api" / f"{static_key(path)}.json").write_bytes(body)
            saved[path] = json.loads(body)
            return saved[path]

        def get_file(path: str):
            """Downloads (share card, reports), read by the client's blob()."""
            req = urllib.request.Request(
                f"{base}/api/v1{path}", headers={"Authorization": f"Bearer {token}"}
            )
            try:
                with urllib.request.urlopen(req, timeout=60) as r:
                    (out / "api" / f"{static_key(path)}.bin").write_bytes(r.read())
                    saved[path + "#file"] = True
            except urllib.error.HTTPError as e:
                print(f"  skip {path}: HTTP {e.code}")

        for period in ["week", "month", "all"]:
            for fmt in ["png", "svg", "json"]:
                get_file("/wrapped" + qs({"period": period, "format": fmt}))
        for fmt in ["html", "json", "csv"]:
            get_file("/reports" + qs({"format": fmt}))

        for p in [
            "/capabilities", "/usage", "/flamegraph", "/findings",
            "/progress/specs", "/experiments", "/experiments/manifests",
            "/experiments/pareto", "/models", "/projects", "/attribution",
            "/settings", "/watch",
        ]:
            get(p)
        for metric in ["total", "input", "input_uncached", "cache_read", "cache_write", "output", "cost", "time"]:
            for group in [None, "task"]:
                get("/flamegraph" + qs({"metric": metric, "group": group}))
        for conf in ["low", "medium", "high"]:
            get("/findings" + qs({"min_confidence": conf}))
        for period in ["week", "month", "all"]:
            get("/wrapped" + qs({"period": period}))

        sessions = (get("/sessions") or {}).get("items", [])
        get("/sessions" + qs({"limit": 50}))
        for s in sessions:
            sid = s.get("session_id")
            if not sid:
                continue
            e = enc(sid)
            get(f"/sessions/{e}")
            get(f"/sessions/{e}/events" + qs({"limit": 500}))
            get(f"/sessions/{e}/graph")
            for p in ["/usage", "/flamegraph", "/findings", "/attribution"]:
                get(p + qs({"session": sid}))
        for f in (get("/findings" + qs({"min_confidence": "low"})) or {}).get("items", []):
            fid = f.get("finding_id")
            if fid:
                get(f"/findings/{enc(fid)}/explain")
        for b in (get("/experiments") or {}).get("items", []):
            bid = b.get("batch_id")
            if bid:
                get(f"/experiments/{enc(bid)}")
        for sp in (get("/progress/specs") or {}).get("items", []):
            spec = sp.get("spec_id")
            if not spec:
                continue
            get(f"/progress/{enc(spec)}")
            for s in sessions:
                get(f"/progress/{enc(spec)}" + qs({"session": s.get("session_id")}))
        n = sum(1 for v in saved.values() if v is not None)
        print(f"saved {n} responses ({len(sessions)} sessions) into {out / 'api'}")
        return 0
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()


if __name__ == "__main__":
    sys.exit(main())
