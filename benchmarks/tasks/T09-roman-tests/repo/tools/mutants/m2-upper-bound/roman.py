VALUES = [(1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"),
          (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")]


def to_roman(n):
    """1..3999 to a Roman numeral; ValueError outside that range."""
    if not 1 <= n <= 4999:
        raise ValueError(n)
    out = []
    for value, sym in VALUES:
        while n >= value:
            out.append(sym)
            n -= value
    return "".join(out)


def from_roman(s):
    """Inverse of to_roman; ValueError for anything to_roman would not produce."""
    n, i = 0, 0
    for value, sym in VALUES:
        while s.startswith(sym, i):
            n += value
            i += len(sym)
    if i != len(s) or not s or to_roman(n) != s:
        raise ValueError(s)
    return n
