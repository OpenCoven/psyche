"""Synthetic checker controls only. Never exercise or attest an actual candidate."""
from contextlib import redirect_stdout
import io
import hashlib
import json
from pathlib import Path
import tempfile
import unittest

from check_campaign import check


def digest(data):
    return hashlib.sha256(data).hexdigest()


SOURCE = "1" * 40
TREE = "2" * 40
BINARY = "a" * 64


class CampaignControls(unittest.TestCase):
    def test_bounded_regular_files(self):
        from check_campaign import read_file, decode_row

        with tempfile.TemporaryDirectory() as home:
            path = Path(home) / "secret"
            path.write_bytes(b"abcd")
            self.assertEqual(read_file(path, 4, "log"), b"abcd")
            with self.assertRaisesRegex(SystemExit, "oversized log"):
                read_file(path, 3, "log")
            alias = path.with_name("alias")
            alias.symlink_to(path)
            for invalid in (alias, path.parent, path.with_name("absent")):
                with self.assertRaisesRegex(SystemExit, "unavailable log"):
                    read_file(invalid, 4, "log")
            with self.assertRaisesRegex(SystemExit, "oversized row"):
                decode_row(b" " * 4096 + b"{}\n", 0)

    def test_malformed_rows_are_redacted(self):
        from check_campaign import decode_row

        for data, reason in [(b'{"private":1,"private":2}\n', "duplicate key"),
                             (b'{"private":NaN}\n', "invalid number"),
                             (b'{"private":\n', "invalid JSON"),
                             (b'\xff\n', "invalid JSON"), (b'{}', "truncated")]:
            with self.subTest(reason=reason), self.assertRaises(SystemExit) as error:
                decode_row(data, 0)
            self.assertIn(reason, str(error.exception))
            self.assertIn("row 0", str(error.exception))
            self.assertNotIn("private", str(error.exception))

    def test_invalid_external_pins_precede_file_access(self):
        for i, bad in enumerate(("f" * 39, "G" * 40, "a" * 65, None)):
            with self.subTest(position=i), self.assertRaisesRegex(SystemExit, "invalid pin"):
                pins = [SOURCE, TREE, BINARY, "b" * 64]
                pins[i] = bad
                check(None, *pins, None)

    def test_reject_incomplete_or_mixed_evidence(self):
        controls = {
            "cold_process_cohort": "canonical requests=4 answers=4 uses=2 revoked=1 acknowledged=0",
            "interrupted_host_and_settlement":
                "interruptions=6 reservations=5 entries=4 markers=3 receipts=2 settlements=1",
            "final_slot_and_all_retained_decisions_survive_competing_writers":
                "full requests=32 answers=32 uses=32 revoked=32 acknowledged=32 events=161 bytes=62849 micros=10",
            "model::all_answer_use_acknowledgement_and_revocation_orders_follow_the_same_model":
                "verified 24 orderings with historical replay",
            "bounded_discovery_reports_size_and_preserves_capacity": "\n".join(
                f"discovery requests={size} bytes=1234 micros=20" for size in (1, 16, 32)),
        }
        names = [*controls, "crash_matrix", "fresh_reader_explains_each_disposition_without_client_state", "vectors"]
        summary = f"test result: ok. {len(names)} passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 239.99s"
        reports = [f"running {len(names)} tests"]
        for name in names:
            output = controls[name] + "\n" if name in controls else ""
            reports.append(f"test {name} ... {output}ok")
        template = "\n".join([*reports, "", summary])
        for case in ("valid", "carriage_rows", "unterminated", "overflow_rows", "blank_row",
                     "v2_host_leak", "v2_missing_runtime", "v2_changed_runtime",
                     "v2_valid", "v2_unfinished", "v2_seed", "v2_early", "v2_mixed", "v2_version", "v2_listing", "v2_timeout", "v2_threads",
                     "impossible_elapsed", "invented_precision",
                     "extra_pass", "overrun", "wall_jump", "clock_reset", "overlap",
                     "ignored_test", "stray_ok", "swap_controls", "missing_sample", "unreported",
                     "extra_digit", "extra_control", "oversize_projection", "negative_latency",
                     "contradictory", "trailing", "duplicate_run", "false_total", "filtered",
                     "duplicate_name", "listing_noise", "wrong_total", "benchmark",
                     "sidecar", "renamed", "symlink", "missing",
                     "unknown", "boolean_exit", "lost_utc", "negative_utc", "fractional_index", "short", "gap", "binary", "tree", "source", "chain", "exit",
                     "failure", "counts", "inventory", "digest", "tail", "extra"):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as tmp:
                base = Path(tmp) / "run"
                base.mkdir()
                listing = Path(tmp) / "tests"
                listing_text = "".join(f"{name}: test\n" for name in names)
                if case == "duplicate_name":
                    listing_text += "vectors: test\n"
                elif case == "listing_noise":
                    listing_text += "unparsed test name\n"
                listing_text += f"\n{len(names)} tests, 0 benchmarks\n"
                if case == "wrong_total":
                    listing_text = listing_text.replace("8 tests,", "9 tests,")
                elif case == "benchmark":
                    listing_text = listing_text.replace("0 benchmarks", "1 benchmark")
                listing.write_text(listing_text)
                tail, rows = None, []
                for i in range({"short": 24, "extra_pass": 26}.get(case, 25)):
                    data = template.encode()
                    start = i * 240_000_000_000
                    row = dict(binary=BINARY, source=SOURCE, tree=TREE, previous=tail,
                               index=i, code=0, utc=1_800_000_000_000_000_000 + start, start=start, end=start + 240_000_000_000)
                    if case == "overrun" and i == 24:
                        row["end"] = start + 300_000_000_001
                        row["utc"] += 60_000_000_001
                    if i == 11:
                        if case == "wall_jump":
                            row["utc"] += 6_000_000_000
                        elif case == "clock_reset":
                            row["utc"] = 1
                        elif case == "overlap":
                            row["start"] -= 1
                        if case == "impossible_elapsed":
                            data = data.replace(b"239.99s", b"241.00s")
                        elif case == "invented_precision":
                            data = data.replace(b"239.99s", b"239.99001s")
                        elif case == "ignored_test":
                            data = data.replace(b"vectors ... ok", b"vectors ... ignored")
                        elif case == "unreported":
                            data = data.replace(b"vectors ... ok", b"vectors ... ")
                        elif case == "stray_ok":
                            data = data.replace(b"vectors ... ok", b"vectors ... ok\nok")
                        elif case == "swap_controls":
                            data = data.replace(b"cold_process_cohort", b"swap").replace(
                                b"vectors", b"cold_process_cohort").replace(b"swap", b"vectors")
                        elif case == "missing_sample":
                            data = data.replace(b"discovery requests=16 bytes=1234 micros=20\n", b"")
                        elif case == "extra_digit":
                            data = data.replace(b"settlements=1", b"settlements=10")
                        elif case == "extra_control":
                            data = data.replace(b"acknowledged=0", b"acknowledged=0 acknowledged=1")
                        elif case == "oversize_projection":
                            data = data.replace(b"bytes=62849", b"bytes=999999")
                        elif case == "negative_latency":
                            data = data.replace(b"micros=10", b"micros=-1")
                        elif case == "contradictory":
                            data = b"test result: failed\n" + data
                        elif case == "trailing":
                            data += b"\nunresolved test result"
                        elif case == "duplicate_run":
                            data = b"running 8 tests\n" + data
                        elif case == "false_total":
                            data = data.replace(b"running 8 tests", b"running 9 tests")
                        elif case == "filtered":
                            data = data.replace(b"0 filtered out", b"0 filtered out of 8")
                        elif case == "unknown":
                            row["override"] = True
                        elif case == "boolean_exit":
                            row["code"] = False
                        elif case == "lost_utc":
                            del row["utc"]
                        elif case == "negative_utc":
                            row["utc"] = -1
                        elif case == "fractional_index":
                            row["index"] = float(i)
                        elif case in ("binary", "source", "tree"):
                            row[case] = "other"
                        elif case == "gap":
                            row["start"] += 6_000_000_000
                        elif case == "chain":
                            row["previous"] = None
                        elif case == "exit":
                            row["code"] = 1
                        elif case == "failure":
                            data += b"\npanicked"
                        elif case == "counts":
                            data = data.replace(b"uses=2", b"uses=3")
                        elif case == "inventory":
                            data = data.replace(b"vectors", b"other")
                    if case.startswith("v2_") and not (case == "v2_mixed" and i == 12):
                        row.update(version=2, complete=i == 24 and case != "v2_unfinished",
                                   listing=digest(listing.read_bytes()), seed=i, threads=1, timeout=300)
                        if (i == 0 and case != "v2_missing_runtime") or (i == 1 and case == "v2_changed_runtime"):
                            row["runtime"] = dict(system="Darwin", machine="arm64", release="25.0.0",
                                                  python="3.11.5", implementation="CPython")
                            if case == "v2_host_leak":
                                row["runtime"]["hostname"] = "private"
                        if i == 11:
                            row.update({"v2_seed": {"seed": 10}, "v2_early": {"complete": True},
                                        "v2_version": {"version": 3}, "v2_listing": {"listing": BINARY},
                                        "v2_timeout": {"timeout": 301}, "v2_threads": {"threads": True}}
                                       .get(case, {}))
                    row["sha256"] = digest(data)
                    if case == "digest" and i == 11:
                        data += b" "
                    (base / f"{i:05}.log").write_bytes(data)
                    line = (json.dumps(row, sort_keys=True) + "\n").encode()
                    rows.append(line)
                    tail = digest(line)
                broken = {
                    "carriage_rows": b"\r" * 32_769 + b"\n",
                    "unterminated": b"".join(rows).rstrip(b"\n"),
                    "overflow_rows": b"{}\n" * 32_769,
                    "blank_row": b"".join(rows) + b"\n",
                }
                (base / "manifest.jsonl").write_bytes(broken.get(case, b"".join(rows)))
                first = base / "00000.log"
                if case == "sidecar":
                    (base / "interrupted.json").touch()
                elif case == "renamed":
                    first.rename(base / "0.log")
                elif case == "symlink":
                    outside = first.rename(base.parent / "original")
                    first.symlink_to(outside)
                elif case == "missing":
                    first.unlink()
                elif case == "extra":
                    (base / "unaccounted.log").touch()
                if case == "tail":
                    tail = "other"
                args = (base, SOURCE, TREE, BINARY, tail, listing)
                if case in broken:
                    with self.assertRaisesRegex(SystemExit, "manifest framing|too many rows"):
                        check(*args)
                elif case in ("valid", "v2_valid"):
                    with redirect_stdout(io.StringIO()) as printed:
                        check(*args)
                    self.assertIn("15 mixed passes", printed.getvalue())
                else:
                    with self.assertRaises(SystemExit):
                        check(*args)


if __name__ == "__main__":
    unittest.main()
