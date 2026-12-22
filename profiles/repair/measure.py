"""Run only the nine source-controlled controls. No packet, path or code input."""
from hashlib import sha256
from itertools import combinations_with_replacement, product
import json
from pathlib import Path
import runpy
import sys
from time import perf_counter_ns

ROOT = Path(__file__).resolve().parent


def pin(data):
    return "sha256:" + sha256(data).hexdigest()


def cases(target):
    if target == "interval":
        spans = [(a, b) for a in range(-2, 4) for b in range(a, 4)]
        for group in [(), *((s,) for s in spans), *product(spans, repeat=3)]:
            yield (group,), len(set().union(*(range(a, b) for a, b in group)))
    elif target == "lower":
        for size in range(6):
            for seq in combinations_with_replacement(range(4), size):
                for key in range(-1, 5):
                    yield (seq, key), sum(x < key for x in seq)
    else:
        for x in range(-20, 21):
            for width in range(1, 8):
                yield (x, width), next(i for i in range(-20, 21) if i * width <= x < (i + 1) * width)


def collect():
    reports = {}
    for target, function in (("interval", "covered"), ("lower", "locate"), ("floor", "bucket")):
        reports[target] = {}
        for variant in ("base", "wrong", "fixed"):
            path = ROOT / target / (variant + ".py")
            started = perf_counter_ns()
            program = runpy.run_path(str(path))[function]
            trace, failures = [], 0
            for args, expected in cases(target):
                try:
                    observed = program(*args)
                except ValueError:
                    observed = None
                failures += observed != expected
                trace.append(observed)
            if (failures == 0) != (variant == "fixed"):
                raise RuntimeError("oracle control failed")
            reports[target][variant] = dict(
                artifact=pin(path.read_bytes()), elapsed_ms=(perf_counter_ns()-started)//1_000_000+1,
                failures=failures, comparisons=len(trace),
                trace=pin(json.dumps(trace, separators=(",", ":")).encode()))
    environment = [pin(Path(sys.executable).read_bytes()), sys.version, sys.platform, "-I -B -S"]
    return dict(verifier=pin(Path(__file__).read_bytes()), reports=reports,
                environment=pin(json.dumps(environment, separators=(",", ":")).encode()))


if __name__ == "__main__":
    print(json.dumps(collect(), sort_keys=True))
