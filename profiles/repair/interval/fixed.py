def covered(intervals):
    total = 0
    last = None
    for start, end in sorted(intervals):
        left = start if last is None else max(last, start)
        total += max(0, end - left)
        last = max(left, end)
    return total
