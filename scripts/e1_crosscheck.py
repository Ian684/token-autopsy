#!/usr/bin/env python3
"""E1 accounting cross-check against ccusage (TASK E1-02).

Optional research tool (the product never needs Python). It imports a log
folder into a throwaway database with token-autopsy, gets ccusage's daily
totals for the same agent, and prints ONLY the differences, per UTC day and
field. Absolute totals are never printed, so the output can be shared.

    python scripts/e1_crosscheck.py --agent claude --path ~/.claude/projects \
        --ccusage-json ccusage-claude.json
    python scripts/e1_crosscheck.py --agent codex --path ~/.codex/sessions \
        --ccusage-cmd "npx --no-install ccusage codex daily --json --offline --timezone UTC"

ccusage is a third-party tool: install it yourself (see
benchmarks/results/E1-ccusage-2026-11-27.md) and set DO_NOT_TRACK=1.
Field mapping (verified in E1): inputTokens = uncached input,
cacheReadTokens, cacheCreationTokens, outputTokens; reasoning is compared
only when ccusage reports it.
Exit code: 0 when no comparable field differs, 1 otherwise.
"""
import argparse, json, os, shlex, subprocess, sys, tempfile

FIELDS = [
    ("input_uncached", "inputTokens"),
    ("input_cache_read", "cacheReadTokens"),
    ("input_cache_write", "cacheCreationTokens"),
    ("output_total", "outputTokens"),
]


def token_autopsy_daily(binary, agent, paths):
    with tempfile.TemporaryDirectory() as tmp:
        db = os.path.join(tmp, "e1.db")
        for p in paths:
            subprocess.run([binary, "--db", db, "scan", "--agent", agent, "--path", p, "--allow", "--json"],
                           check=True, stdout=subprocess.DEVNULL)
        out = subprocess.run([binary, "--db", db, "usage", "--agent", agent, "--daily", "--json"],
                             check=True, capture_output=True, text=True).stdout
    days = {}
    for d in json.loads(out)["daily"]:
        if d["day"] == "unknown":
            continue
        days[d["day"]] = {k: d["usage"][k] for k, _ in FIELDS}
    return days


def ccusage_daily(doc):
    rows = doc.get("daily", doc if isinstance(doc, list) else [])
    days = {}
    for r in rows:
        date = r.get("date") or r.get("day")
        if not date:
            continue
        date = date[:10] if "-" in date else f"{date[:4]}-{date[4:6]}-{date[6:8]}"
        missing = [c for _, c in FIELDS if c not in r]
        if missing:
            sys.exit(f"ccusage row for {date} lacks {missing}: check the field mapping")
        days[date] = {a: int(r[c]) for a, c in FIELDS}
    return days


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--agent", choices=["codex", "claude"], required=True)
    ap.add_argument("--path", action="append", required=True, help="log folder (repeatable)")
    ap.add_argument("--token-autopsy", default="token-autopsy", help="path to the token-autopsy binary")
    src = ap.add_mutually_exclusive_group(required=True)
    src.add_argument("--ccusage-json", help="saved output of ccusage ... daily --json")
    src.add_argument("--ccusage-cmd", help="command that prints ccusage daily JSON")
    ap.add_argument("--exclude-day", action="append", default=[], help="skip a UTC day (e.g. today, still being written)")
    a = ap.parse_args()

    ours = token_autopsy_daily(a.token-autopsy, a.agent, [os.path.expanduser(p) for p in a.path])
    if a.ccusage_json:
        with open(a.ccusage_json, encoding="utf-8") as f:
            doc = json.load(f)
    else:
        env = dict(os.environ, DO_NOT_TRACK="1")
        doc = json.loads(subprocess.run(shlex.split(a.ccusage_cmd), check=True, capture_output=True, text=True, env=env).stdout)
    theirs = ccusage_daily(doc)

    days = sorted((set(ours) | set(theirs)) - set(a.exclude_day))
    diffs = 0
    for day in days:
        if day not in ours or day not in theirs:
            print(f"{day}: only in {'token-autopsy' if day in ours else 'ccusage'}")
            diffs += 1
            continue
        for field, _ in FIELDS:
            o = ours[day][field]
            if o["unknown_count"]:
                print(f"{day} {field}: {o['unknown_count']} request(s) unknown in token-autopsy (not comparable)")
            delta = o["known"] - theirs[day][field]
            if delta:
                print(f"{day} {field}: token-autopsy - ccusage = {delta:+d}")
                diffs += 1
    print(f"compared {len(days)} UTC day(s) x {len(FIELDS)} fields: {diffs} difference(s)")
    sys.exit(1 if diffs else 0)


if __name__ == "__main__":
    main()
