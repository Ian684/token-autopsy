def parse_line(line):
    """Split one CSV line into fields."""
    return line.rstrip("\n").split(",")
