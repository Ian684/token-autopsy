import re
import unicodedata


def slugify(text, max_len=None):
    """Return a URL slug for text."""
    ascii_text = unicodedata.normalize("NFKD", text).encode("ascii", "ignore").decode()
    s = re.sub(r"[^a-z0-9]+", "-", ascii_text.lower()).strip("-")
    if max_len is not None and len(s) > max_len:
        cut = s[: max_len + 1].rfind("-")
        s = s[:cut] if cut > 0 else s[:max_len]
        s = s.strip("-")
    return s
