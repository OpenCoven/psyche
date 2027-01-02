"""Offline checker. Supply independent source, tree, executable and final row pins."""
import hashlib
import json
from pathlib import Path
import os
import re
import stat
import sys


CONTROLS = {
    "cold_process_cohort": "canonical requests=4 answers=4 uses=2 revoked=1 acknowledged=0",
    "interrupted_host_and_settlement":
        "interruptions=6 reservations=5 entries=4 markers=3 receipts=2 settlements=1",
    "final_slot_and_all_retained_decisions_survive_competing_writers":
        "full requests=32 answers=32 uses=32 revoked=32 acknowledged=32 events=161",
    "model::all_answer_use_acknowledgement_and_revocation_orders_follow_the_same_model":
        "verified 24 orderings with historical replay",
}
DISCOVERY = "bounded_discovery_reports_size_and_preserves_capacity"


def require(condition, reason):
    if not condition:
        raise SystemExit(reason)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def read_file(path, limit, label):
    try:
        flags = os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK
        with os.fdopen(os.open(path, flags), "rb") as stream:
            info = os.fstat(stream.fileno())
            require(stat.S_ISREG(info.st_mode), f"unavailable {label}")
            require(info.st_size <= limit, f"oversized {label}")
            data = stream.read(limit + 1)
    except OSError:
        raise SystemExit(f"unavailable {label}") from None
    require(len(data) == info.st_size, f"changed {label}")
    return data


def decode_text(data, label):
    try:
        return data.decode("utf-8")
    except UnicodeDecodeError:
        raise SystemExit(f"invalid UTF-8 in {label}") from None


def decode_row(line, index):
    require(len(line) <= 4096, f"oversized row {index}")

    def unique(pairs):
        obj = {}
        for key, value in pairs:
            require(key not in obj, f"duplicate key in row {index}")
            obj[key] = value
        return obj

    def invalid_number(_):
        raise SystemExit(f"invalid number in row {index}")

    require(line.endswith(b"\n"), f"truncated row {index}")
    try:
        return json.loads(line.decode("utf-8"), object_pairs_hook=unique,
                          parse_constant=invalid_number)
    except (ValueError, RecursionError):
        raise SystemExit(f"invalid JSON in row {index}") from None


def inventory(data):
    lines = decode_text(data, "listing").splitlines()
    count = len(lines) - 2
    require(count > 0 and lines[-2:] == ["", f"{count} tests, 0 benchmarks"],
            "invalid listing summary")
    names = set()
    for line in lines[:-2]:
        match = re.fullmatch(r"(\w+(?:::\w+)*): test", line, re.ASCII)
        require(match and match[1] not in names, "invalid or duplicate test name")
        names.add(match[1])
    require({"crash_matrix", "fresh_reader_explains_each_disposition_without_client_state",
             "vectors", DISCOVERY, *CONTROLS} <= names,
            "wrong feature set")
    return names


def check_measurement(suffix, count, index):
    sample = re.fullmatch(r" bytes=([1-9][0-9]{0,5}) micros=([0-9]{1,9})", suffix)
    require(sample and int(sample[1]) <= 8192 * count and int(sample[2]) <= 300_000_000,
            f"invalid discovery measurement in pass {index}")


def check_results(lines, names, index):
    remaining = names.copy()
    results = iter(lines)
    reason = f"invalid test or control in pass {index}"
    for line in results:
        name, separator, output = line.partition(" ... ")
        require(separator and name.startswith("test ") and name[5:] in remaining, reason)
        name = name[5:]
        remaining.remove(name)
        if name == DISCOVERY:
            for count in (1, 16, 32):
                prefix = f"discovery requests={count}"
                require(output.startswith(prefix), reason)
                check_measurement(output[len(prefix):], count, index)
                output = next(results, "")
        elif name in CONTROLS:
            marker = CONTROLS[name]
            if marker.startswith("full "):
                require(output.startswith(marker), reason)
                check_measurement(output[len(marker):], 32, index)
            else:
                require(output == marker, reason)
            output = next(results, "")
        require(output == "ok", reason)
        if not remaining:
            require(list(results) == [""], reason)
            return
    raise SystemExit(reason)


def check(base, source, tree, binary, last, listing):
    for field, value, length in (("source", source, 40), ("tree", tree, 40),
                                 ("binary", binary, 64), ("final", last, 64)):
        require(isinstance(value, str) and len(value) == length
                and re.fullmatch("[0-9a-f]+", value), f"invalid pin for {field}")
    test_list = read_file(listing, 128 * 1024, "listing")
    names = inventory(test_list)
    listing_sha = sha(test_list)
    summary = f"test result: ok. {len(names)} passed; 0 failed; 0 ignored; 0 measured; 0 filtered out"
    manifest = read_file(base / "manifest.jsonl", 16 * 1024**2, "manifest")
    # bytes.splitlines also splits on CR. Count the same separators that
    # will drive file allocation, even on a malformed archive.
    require(manifest.endswith(b"\n") and b"\r" not in manifest
            and not manifest.startswith(b"\n") and b"\n\n" not in manifest, "invalid manifest framing")
    require(manifest.count(b"\n") <= 32_768, "too many rows")
    lines = manifest.splitlines(keepends=True)
    require(len(lines) > 10, "incomplete cohorts")
    expected = {"manifest.jsonl"} | {f"{i:05}.log" for i in range(len(lines))}
    try:
        with os.scandir(base) as entries:
            for entry in entries:
                require(entry.name in expected and entry.is_file(follow_symlinks=False),
                        "unexpected campaign entry")
                expected.remove(entry.name)
    except OSError:
        raise SystemExit("unavailable campaign directory") from None
    require(not expected, "missing campaign entry")
    previous = None
    for index, line in enumerate(lines):
        row = decode_row(line, index)
        fields = {"source", "tree", "binary", "index", "previous", "sha256",
                  "start", "end", "utc", "code"}
        require(type(row) is dict, f"invalid row {index}")
        if not index:
            versioned = "version" in row
        if versioned:
            if not index:
                fields.add("runtime")
                host = row.get("runtime")
                require(type(host) is dict and host.keys() ==
                        {"system", "machine", "release", "python", "implementation"}
                        and all(type(value) is str and re.fullmatch("[A-Za-z0-9_.+-]{1,128}", value)
                                for value in host.values()), "invalid runner provenance")
            fields.update(("version", "seed", "threads", "timeout", "listing", "complete"))
            for key, expected_value in (("version", 2), ("seed", index), ("threads", 1), ("timeout", 300)):
                require(type(row.get(key)) is int and row[key] == expected_value,
                        f"invalid {key} in row {index}")
            require(row.get("listing") == listing_sha, f"inventory digest mismatch in row {index}")
            require(row.get("complete") is (index == len(lines) - 1),
                    f"incorrect completion flag in row {index}")
        require(row.keys() == fields, f"invalid fields in row {index}")
        for field in ("index", "start", "end", "utc", "code"):
            require(type(row[field]) is int and 0 <= row[field] < 2**63,
                    f"invalid {field} in row {index}")
        require(row["utc"] > 0, f"missing wall time in row {index}")
        require(line == (json.dumps(row, sort_keys=True) + "\n").encode(), "manifest encoding")
        require(row["previous"] == previous and row["index"] == index, "chain mismatch")
        require(isinstance(row["sha256"], str) and re.fullmatch("[0-9a-f]{64}", row["sha256"]),
                f"invalid log digest in row {index}")
        previous = sha(line)
        require((row["source"], row["tree"], row["binary"]) == (source, tree, binary), "pin mismatch")
        start, end = row["start"], row["end"]
        require(0 < end - start <= 300_000_000_000, f"invalid timing in pass {index}")
        # UTC samples follow log fsync. Use monotonic time for all durations,
        # and flag a wall clock divergence larger than the allowed idle gap.
        offset = row["utc"] - end
        if index:
            require(0 <= start - prior_end <= 5_000_000_000, f"interrupted campaign at {index}")
            require(row["utc"] >= prior_utc and abs(offset - initial_offset) <= 5_000_000_000,
                    f"clock discontinuity in pass {index}")
        else:
            initial_offset = offset
        prior_utc = row["utc"]
        if index == 10:
            soak_start = start
        elif index > 10:
            require(prior_end - soak_start < 3_600_000_000_000, "pass after completed soak")
        prior_end = end
        data = read_file(base / f"{index:05}.log", 1024**2, f"log {index}")
        require(row["code"] == 0 and sha(data) == row["sha256"], "exit or log mismatch")
        text = decode_text(data, f"log {index}")
        report = text.strip("\n").split("\n")
        require(report[0] == f"running {len(names)} tests" and text.count("running ") == 1,
                f"invalid test run in pass {index}")
        timing = re.fullmatch(re.escape(summary) + r"; finished in ([0-9]{1,3})\.([0-9]{2})s",
                              report[-1])
        require(timing and text.count("test result:") == 1, f"invalid test summary in pass {index}")
        # libtest rounds to centiseconds. Process startup and exit are outside its timer.
        reported_ns = (100 * int(timing[1]) + int(timing[2])) * 10_000_000
        require(reported_ns <= end - start + 5_000_000, f"impossible test duration in pass {index}")
        check_results(report[1:-1], names, index)
    require(previous == last, "final pin mismatch")
    require(prior_end - soak_start >= 3_600_000_000_000, "short soak")
    elapsed = (prior_end - soak_start) / 1e9
    print(f"10 clean cohorts, {len(lines) - 10} mixed passes, {elapsed:.3f}s, {len(names)} tests each")


if __name__ == "__main__":
    directory, commit, tree_id, digest, tail, test_list = sys.argv[1:]
    check(Path(directory), commit, tree_id, digest, tail, Path(test_list))
