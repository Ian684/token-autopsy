import calendar
import datetime


def add_months(day, n):
    """Return `day` moved by n months (n may be negative)."""
    index = day.year * 12 + (day.month - 1) + n
    year, month = divmod(index, 12)
    month += 1
    last = calendar.monthrange(year, month)[1]
    return datetime.date(year, month, min(day.day, last))
