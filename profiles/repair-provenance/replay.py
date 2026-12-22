"""Reconstruct one qualification transcript without any worker or supervisor."""
from hashlib import sha256
import json
from pathlib import Path
import subprocess
import sys
import tempfile


def encode(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False)


def digest(value):
    return "sha256:" + sha256(encode(value).encode()).hexdigest()


def require(condition):
    if not condition:
        raise ValueError("unverified")


def read(path):
    with path.open("rb") as stream:
        data = stream.read(16385)
    require(len(data) <= 16384)
    value = json.loads(data)
    require(data == (encode(value) + "\n").encode())
    return value


def reconstruct(reader, root, tip, scratch):
    origin = read(root / "origin.json")
    events = [read(root / f"{i}.json") for i in range(100, 104)]
    require(digest(events[-1]) == tip)
    require([row["body"]["kind"] for row in events] == ["open", "propose", "reserve", "measure"])
    source = origin["view"]
    commitment = digest(["psyche.qualification.review-source.v1", source])
    context = digest(["psyche.qualification.origin.v1", commitment, origin["packet"],
                      origin["receipt"], origin["host"], origin["program"]])
    require(events[0]["body"]["terms"]["mission"] == context)
    require(sha256(reader.read_bytes()).hexdigest() == origin["host"]["psyche"])
    # The executable must also be selected from a trusted installation by the caller.
    config = scratch / "offline.toml"
    subject = origin["subject"]
    require(subject == digest(["psyche.repair.v1", events[0]["body"]["terms"]]))

    def invoke(operation, value):
        result = subprocess.run(
            [reader, "--config", config, "repair-" + operation], cwd=scratch, env={"HOME": str(scratch)},
            input=encode(value).encode(), capture_output=True, timeout=10, check=True)
        return json.loads(result.stdout)

    config.write_text(f'''schema_version = "psyche.config.v1"
data_dir = {encode(str(scratch / "data"))}
[coven]
socket = "local.sock"
required_api_version = "coven.daemon.v1"
[extensions."psyche.repair.v1"]
subject = "{subject}"
record = true
''')
    for event in events:
        invoke("record", event)
    config.write_text(config.read_text().replace("record = true", "record = false"))
    view = invoke("inspect", dict(profile="psyche.repair.v1", tip=tip))
    require(view["mission"] == context and view["placement"] == source["admittedDigest"])
    require(view["execution"] == digest(["psyche.qualification.execution.v1",
                                         source["executionId"], source["attemptId"]]))
    require(view["tip"] == tip and view["status"] == "indeterminate" and view["historical"] is True)
    require(view["application_authorized"] is False and view["history"]["receipt"] is None)
    revision, = view["history"]["revisions"]
    require(revision["assignment"] == source["implementerAssignment"])
    require(revision["artifact"] == source["proposalDigest"] and revision["measurement"] == tip)
    require(revision["decision"] is None and revision["review_assignment"] is None)
    require(source["reviewRule"] == "nonempty_signed_text" and source["status"] == "verified")
    require(source["resultProfile"] == "psyche.automation.role-catalog-result.v3")
    require(source["implementerAssignment"] != source["reviewerAssignment"])
    return dict(context=context, subject=subject, tip=tip, reservation=revision["reservation"],
                source=commitment, executionId=source["executionId"], receiptId=source["receiptId"],
                artifact=revision["artifact"], report=revision["report"],
                disposition="verification_failed" if revision["report"]["failures"]
                else "independent_review_required", independentReview=False, applicationAuthorized=False)


if __name__ == "__main__":
    try:
        with tempfile.TemporaryDirectory() as temp:
            print(encode(reconstruct(Path(sys.argv[1]).resolve(), Path(sys.argv[2]),
                                     sys.argv[3], Path(temp).resolve())))
    except (OSError, ValueError, KeyError, IndexError, TypeError, RecursionError, subprocess.SubprocessError):
        print('{"status":"unverified"}')
        sys.exit(5)
