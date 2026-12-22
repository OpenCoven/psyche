def covered(intervals):
    return sum(end - start for start, end in intervals)
