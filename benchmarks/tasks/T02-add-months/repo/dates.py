import datetime


def add_months(day, n):
    """Return `day` moved by n months (n may be negative)."""
    month = day.month + n
    year = day.year + month // 12
    month = month % 12
    return datetime.date(year, month, day.day)
