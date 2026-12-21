import math
from itertools import islice


def aggregate(history, width, seconds):
    if seconds == 0:
        # One real sample per column. Never average or revisit a plotted point.
        recent = list(islice(reversed(history), width))[::-1]
        blank = (None,) * (width - len(recent))
        lines = [blank + values for values in zip(*(values for _, values in recent))]
        return lines, round(recent[-1][0] - recent[0][0])
    groups = column_groups(history, width, seconds)

    def mean(values):
        valid = [v for v in values if v is not None]
        return sum(valid) / len(valid) if valid else None

    points = [
        [mean(col) for col in zip(*group)] if group else [None] * len(history[-1][1])
        for group in groups
    ]
    return list(zip(*points)), seconds


def column_groups(history, width, seconds):
    if not seconds:
        recent = list(islice(reversed(history), width))[::-1]
        return [[] for _ in range(width - len(recent))] + [[data] for _, data in recent]

    # Anchor each interval to the monotonic clock, independent of the latest
    # sample, the start of the deque and the amount of history available.
    def slot(stamp):
        return math.floor(stamp * width / seconds)

    last = slot(history[-1][0])
    first = last - width + 1
    groups = [[] for _ in range(width)]
    next_index = width
    for stamp, values in reversed(history):
        index = slot(stamp) - first
        if index >= 0:
            groups[index].append(values)
        # When zoomed beyond the sample rate, hold a reading forward for
        # at most one second. Never interpolate back from a future reading.
        if width > seconds:
            stop = min(next_index, slot(stamp + 1) - first)
            for j in range(max(0, index + 1), stop):
                groups[j].append(values)
        if index < 0:
            break
        next_index = index
    return groups
