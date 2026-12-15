"""Numbers in plain words, with the standard library alone, so the live
proof of the lab can say them the same way without the packages of the lab."""


def duration_words(seconds: float) -> str:
    """A time in plain units: 4.4 s, 19 min 32 s, 1 h 55 min."""
    if seconds < 60:
        return f"{seconds:.1f} s"
    if seconds < 3600:
        minutes, rest = divmod(round(seconds), 60)
        return f"{minutes} min" + (f" {rest} s" if rest else "")
    hours, minutes = divmod(int(seconds // 60), 60)
    return f"{hours} h" + (f" {minutes} min" if minutes else "")
