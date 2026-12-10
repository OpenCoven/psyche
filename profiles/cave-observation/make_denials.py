"""Generate the Cave observation profile's denial and canonicalization cases.

Every input is derived deterministically from the canonical vectors in
crates/psyche-core/tests/fixtures/vectors/. The expected result of each case is
the reviewed pin below; `cargo test --locked -p psyche-test-support --test
cave_observation_profile` checks every case against the Rust decoder, and the
kit runner checks them again from an extracted archive.

    python3 -I profiles/cave-observation/make_denials.py          # write
    python3 -I profiles/cave-observation/make_denials.py --check  # fail on drift

Do not edit denials.json by hand.
"""

import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
VECTORS = ROOT / "crates/psyche-core/tests/fixtures/vectors"
OUTPUT = HERE / "denials.json"
FORMAT = "psyche.experimental.cave-observation.denials.v1"

# The owner's row 17 selection of 7 December 2026 (docs/PROTOCOL-OWNERSHIP.md,
# "Read-only Cave observation"). Every kind is experimental.
SELECTED = ["graph", "graph_node", "execution_binding", "recovery", "approval", "approval_response"]
# Kinds that decode but are outside this profile. A Cave reader shows them as
# unavailable. approval_consumption is excluded by the decision; delegation
# stands for every other registered kind.
OUTSIDE = ["approval_consumption", "delegation"]
# The closed state or decision member of each kind Cave renders a state for.
STATES = {"graph": "state", "graph_node": "state", "approval_response": "decision"}


def compact(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def reversed_keys(value):
    if isinstance(value, dict):
        return {key: reversed_keys(value[key]) for key in reversed(list(value))}
    if isinstance(value, list):
        return [reversed_keys(item) for item in value]
    return value


def vector(kind):
    raw = (VECTORS / f"psyche.{kind}.v1.json").read_bytes()
    return raw.decode("utf-8"), json.loads(raw)


def with_schema(document, schema):
    return compact({**document, "schema_version": schema})


def rejected(code, **fields):
    return {"result": "rejected", "code": code, **fields}


def unsupported(found):
    return rejected("unsupported_major", found=found, supported=1)


def shape(schema, field):
    return rejected("invalid_shape", schema=schema, field=field)


def cases():
    out = []
    for kind in SELECTED:
        raw, document = vector(kind)
        out.append((f"{kind}/unknown_major_v2", with_schema(document, f"psyche.{kind}.v2"), unsupported(2)))
        out.append((f"{kind}/downgrade_major_v0", with_schema(document, f"psyche.{kind}.v0"), unsupported(0)))
        out.append((f"{kind}/unknown_field", compact({**document, "zz_unknown_field": True}),
                    shape(kind, "document")))
        out.append((f"{kind}/reordered_keys", compact(reversed_keys(document)),
                    {"result": "canonicalizes", "vector": kind}))
        out.append((f"{kind}/whitespace", json.dumps(document, ensure_ascii=False, indent=2) + "\n",
                    {"result": "canonicalizes", "vector": kind}))
        if kind in STATES:
            field = STATES[kind]
            out.append((f"{kind}/unknown_state", compact({**document, field: "widened_state"}),
                        rejected("unknown_enum_value", schema=kind, field=field)))
    raw, graph = vector("graph")
    without_schema = {key: value for key, value in graph.items() if key != "schema_version"}
    out += [
        ("global/unknown_schema_kind", with_schema(graph, "psyche.unregistered_kind.v1"), rejected("unknown_schema")),
        ("global/malformed_major", with_schema(graph, "psyche.graph.vx"), unsupported(0)),
        ("global/missing_schema_version", compact(without_schema), shape("error", "schema_version")),
        ("global/duplicate_key", raw[:-1] + ',"schema_version":"psyche.graph.v1"}', shape("error", "json")),
        ("global/trailing_data", raw + "{}", shape("error", "json")),
        ("global/truncated", raw[:-1], shape("error", "json")),
        ("global/not_an_object", compact([graph]), shape("error", "schema_version")),
    ]
    for kind in OUTSIDE:
        out.append((f"global/outside_profile_{kind}", vector(kind)[0], {"result": "outside_profile", "schema": kind}))
    return out


def render():
    payload = {"format": FORMAT,
               "cases": [{"name": name, "input": data, "expect": expect} for name, data, expect in cases()]}
    return (json.dumps(payload, ensure_ascii=False, indent=1, sort_keys=True) + "\n").encode("utf-8")


def main():
    data = render()
    if sys.argv[1:] == ["--check"]:
        # A Windows checkout may convert line endings in the working tree. The kit
        # builder compares the committed blob byte for byte.
        if not OUTPUT.is_file() or OUTPUT.read_bytes().replace(b"\r\n", b"\n") != data:
            raise SystemExit(f"{OUTPUT.relative_to(ROOT)} is stale; run make_denials.py")
        return
    if sys.argv[1:]:
        raise SystemExit("usage: make_denials.py [--check]")
    OUTPUT.write_bytes(data)


if __name__ == "__main__":
    main()
