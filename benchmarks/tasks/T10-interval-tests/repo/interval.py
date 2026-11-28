def merge(intervals):
    """Merge overlapping or touching [start, end] pairs; returns a sorted list.
    Raises ValueError when a pair has start > end."""
    for a, b in intervals:
        if a > b:
            raise ValueError((a, b))
    out = []
    for a, b in sorted(intervals):
        if out and a <= out[-1][1]:
            out[-1][1] = max(out[-1][1], b)
        else:
            out.append([a, b])
    return [tuple(p) for p in out]
