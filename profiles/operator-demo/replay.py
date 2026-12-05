"""Export only allowlisted observations from the disposable operator demo."""
import hashlib
import json
from pathlib import Path
import re
import shlex
import tempfile

from runtime_demo import subscriber_chapter

BUILD = "dfd4b3cf2f06c7d415e647f778f007c6042fdbba"
PRODUCER = "557c579ed19f97e4177d4a6760e183eab1df11b2"
UUID = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}")
VERIFICATION = re.compile(r"vfy_[0-9a-f]{64}")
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
            pattern = VERIFICATION if key == "verification_id" else UUID
            if not pattern.fullmatch(view[key]):
                raise ValueError("Unexpected public identifier")
            row[key] = view[key]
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
        if not isinstance(view["missing_evidence"], list) or any(
            item not in {"receipt", "binding", "signature"} for item in view["missing_evidence"]
        ):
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
        validate_record(self.record)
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


def expected_command(case, title, identity):
    prefix = 'psyche --config "$SESSION/psyche.toml" verification '
    base = f'"$SESSION"/{case}/'
    if title == "Submit request":
        return prefix + 'submit --request "$SESSION"/request.json --context ' + base + 'context.json --allowed-signers "$SESSION"/allowed_signers'
    if title in {"Reopen both", "Reopen quarantine"}:
        return prefix + "show " + identity
    files = {
        "Missing receipt": ("absent.bin", "binding.json", "binding.json.sig"),
        "Signed receipt": ("receipt.bin", "binding.json", "binding.json.sig"),
        "Wrong signer": ("receipt.bin", "binding.json", "wrong.json.sig"),
        "Signed conflict": ("receipt.bin", "conflict.json", "conflict.json.sig"),
    }
    receipt, binding, signature = files[title]
    return (prefix + f'supply {identity} --verifier "$SESSION"/verify-build-binding'
            + f" --receipt {base}{receipt} --binding {base}{binding} --signature {base}{signature}")


def validate_record(record):
    """Reject unknown fields and free text before writing or serving a replay."""
    try:
        required = {"schema", "fixture", "build", "verifier", "cli_sha256", "complete", "cases"}
        valid = (set(record) in (required, required | {"runtime"})
                 and record["schema"] == SCHEMA and record["fixture"] == "Build synthetic browser handlers"
                 and record["build"] == BUILD and record["verifier"] == PRODUCER
                 and re.fullmatch(r"[0-9a-f]{64}", record["cli_sha256"])
                 and type(record["complete"]) is bool and isinstance(record["cases"], list))
        for case in record["cases"]:
            valid = valid and set(case) == {"id", "steps"} and case["id"] in {"acknowledged", "lost-ack"}
            valid = valid and isinstance(case["steps"], list) and 1 <= len(case["steps"]) <= 7
            for step in case["steps"]:
                row = step["evidence"]
                valid = (valid and set(step) == {"title", "command", "exit", "handler_calls", "evidence"}
                         and type(step["handler_calls"]) is int and step["handler_calls"] == 1
                         and type(step["exit"]) is int and step["exit"] in (0, 5)
                         and evidence(row) == row
                         and step["command"] == expected_command(case["id"], step["title"], row["verification_id"]))
        if "runtime" in record:
            chapter = subscriber_chapter(record["runtime"]["evidence"], record["cli_sha256"])
            valid = valid and record["runtime"] == chapter
        if valid:
            return record
    except (ValueError, TypeError, KeyError, AttributeError, RecursionError):
        pass
    raise ValueError("Recording failed the public evidence allowlist")
