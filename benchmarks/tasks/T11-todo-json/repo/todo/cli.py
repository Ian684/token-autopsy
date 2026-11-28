import argparse

from todo.format import to_text
from todo.store import Store


def main(argv=None, out=print):
    p = argparse.ArgumentParser(prog="todo")
    p.add_argument("--file", default="todo.json")
    sub = p.add_subparsers(dest="cmd", required=True)
    sub.add_parser("list")
    a = sub.add_parser("add")
    a.add_argument("title")
    args = p.parse_args(argv)
    store = Store(args.file)
    if args.cmd == "add":
        out(str(store.add(args.title)))
    else:
        out(to_text(store.items()))
    return 0
