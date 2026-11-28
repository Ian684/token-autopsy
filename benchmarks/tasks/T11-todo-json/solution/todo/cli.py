import argparse

from todo.format import to_json, to_text
from todo.store import Store


def main(argv=None, out=print):
    p = argparse.ArgumentParser(prog="todo")
    p.add_argument("--file", default="todo.json")
    sub = p.add_subparsers(dest="cmd", required=True)
    ls = sub.add_parser("list")
    ls.add_argument("--json", action="store_true")
    a = sub.add_parser("add")
    a.add_argument("title")
    args = p.parse_args(argv)
    store = Store(args.file)
    if args.cmd == "add":
        out(str(store.add(args.title)))
    elif args.json:
        out(to_json(store.items()))
    else:
        out(to_text(store.items()))
    return 0
