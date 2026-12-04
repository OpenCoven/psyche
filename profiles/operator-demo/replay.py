"""Export only allowlisted observations from the disposable operator demo."""
import hashlib
import json
from pathlib import Path
import re
import shlex
import tempfile

SCHEMA = "psyche.operator-replay.v1"
MAX_BYTES = 64 * 1024
IDENTIFIER = re.compile(r"[A-Za-z0-9:_-]{1,160}")
DIGEST = re.compile(r"sha256:[0-9a-f]{64}")
DECISIONS = {
    ("unknown", "recovery_required"),
    ("denied", "untrusted_issuer"),
    ("verified", "binding_verified"),
    ("quarantine", "conflicting_evidence"),
    ("unknown", "reconciliation_required"),
}
INPUT_FILES = {
    "request.json", "context.json", "allowed_signers", "verify-build-binding",
    "receipt.bin", "absent.bin", "binding.json", "binding.json.sig",
    "wrong.json.sig", "conflict.json", "conflict.json.sig",
}


def identifier(value):
    if not isinstance(value, str) or not IDENTIFIER.fullmatch(value):
        raise ValueError("Unexpected fixture identifier")
    return value


def evidence(view):
    if (view["result"], view["code"]) not in DECISIONS or view["redispatch"] is not False:
        raise ValueError("Unexpected demo decision")
    row = {key: view[key] for key in ("result", "code", "redispatch")}
    if "native_outcome" in view:
        if view["native_outcome"] not in {"terminal", "ambiguous"}:
            raise ValueError("Unexpected native outcome")
        row["native_outcome"] = view["native_outcome"]
    for key in ("verification_id", "task_id", "action_id"):
        if key in view:
            row[key] = identifier(view[key])
    for key in ("receipt_digest", "original_receipt_digest"):
        if view.get(key) is not None:
            if not DIGEST.fullmatch(view[key]):
                raise ValueError("Unexpected receipt digest")
            row[key] = view[key]
    if view.get("original_result") is not None:
        original = (view["original_result"], view["original_code"])
        if original not in DECISIONS:
            raise ValueError("Unexpected original decision")
        row["original_result"], row["original_code"] = original
    for key in ("observation_count", "quarantine_count", "sequence"):
        if key in view:
            value = view[key]
            if type(value) is not int or not 0 <= value <= 16:
                raise ValueError("Unexpected observation count")
            row[key] = value
    if "missing_evidence" in view:
        if any(item not in {"receipt", "binding", "signature"} for item in view["missing_evidence"]):
            raise ValueError("Unexpected evidence field")
        row["missing_evidence"] = view["missing_evidence"]
    return row


class Replay:
    def __init__(self, destination, root, build, verifier, cli):
        self.destination = destination
        self.root = root
        with cli.open("rb") as binary:
            cli_digest = hashlib.sha256()
            for block in iter(lambda: binary.read(1024 * 1024), b""):
                cli_digest.update(block)
        self.record = {
            "schema": SCHEMA,
            "fixture": "Build synthetic browser handlers",
            "build": identifier(build),
            "verifier": identifier(verifier),
            "cli_sha256": cli_digest.hexdigest(),
            "complete": False,
            "cases": [],
        }
        self.write()

    def command(self, args):
        safe = []
        for arg in args:
            if isinstance(arg, Path):
                parts = arg.relative_to(self.root).parts
                if parts[-1] not in INPUT_FILES or parts[:-1] not in (
                    (), ("acknowledged",), ("lost-ack",),
                ):
                    raise ValueError("Unexpected fixture path")
                safe.append('"$SESSION"/' + shlex.quote("/".join(parts)))
            else:
                safe.append(shlex.quote(identifier(arg)))
        return 'psyche --config "$SESSION/psyche.toml" verification ' + " ".join(safe)

    def observe(self, case_id, label, args, view, witness, exit_code):
        case = next((case for case in self.record["cases"] if case["id"] == case_id), None)
        if case is None:
            case = {"id": case_id, "steps": []}
            self.record["cases"].append(case)
        case["steps"].append({
            "title": label,
            "command": self.command(args),
            "exit": exit_code,
            "handler_calls": witness["native_effects"],
            "evidence": evidence(view),
        })
        self.write()

    def runtime(self, chapter):
        self.record["runtime"] = chapter
        self.write()

    def finish(self):
        self.record["complete"] = True
        self.write()

    def write(self):
        content = json.dumps(self.record, indent=2) + "\n"
        if len(content.encode()) > MAX_BYTES:
            raise ValueError("Demo recording exceeds its byte budget")
        with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", dir=self.destination.parent,
                                         prefix=".operator-replay-", delete=False) as output:
            scratch = Path(output.name)
            try:
                output.write(content)
                output.close()
                scratch.replace(self.destination)
            finally:
                scratch.unlink(missing_ok=True)
