def to_text(items):
    return "\n".join("%3d [%s] %s" % (i["id"], "x" if i["done"] else " ", i["title"])
                     for i in items)
