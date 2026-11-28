import json


def to_text(items):
    return "\n".join("%3d [%s] %s" % (i["id"], "x" if i["done"] else " ", i["title"])
                     for i in items)


def to_json(items):
    return json.dumps([{"id": i["id"], "title": i["title"], "done": i["done"]}
                       for i in items])
