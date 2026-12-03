"""Manual Unix controls for issue 18. Requires an installed Coven CLI and curl."""

from contextlib import closing, contextmanager
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import socket
import sqlite3
import stat
import subprocess
import tempfile
import time

HERE = Path(__file__).resolve().parent


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def rows(home):
    tables = (
        "automation_command_adoptions", "automation_attempts", "request_adoptions",
        "sessions", "executor_dispatches", "automation_receipts",
    )
    with closing(sqlite3.connect((home / "coven.sqlite3").as_uri() + "?mode=ro", uri=True)) as conn:
        return {table: conn.execute(f"SELECT count(*) FROM {table}").fetchone()[0]
                for table in tables}


def committed_command(home, key):
    with closing(sqlite3.connect((home / "coven.sqlite3").as_uri() + "?mode=ro", uri=True)) as conn:
        row = conn.execute(
            "SELECT request_digest, response_json, adopted_at FROM automation_command_adoptions WHERE adoption_key = ?",
            (key,),
        ).fetchone()
    require(row is not None, "committed command is missing")
    return row


def request(home, route, payload=None):
    command = ["curl", "--disable", "--noproxy", "*", "--silent", "--show-error",
               "--max-time", "10", "--unix-socket", str(home / "coven.sock"),
               "--write-out", "\\n%{http_code}", "http://localhost/api/v1/" + route]
    if payload is not None:
        command.extend(["--header", "Content-Type: application/json", "--data-binary", "@-"])
    result = subprocess.check_output(command, input=json.dumps(payload).encode() if payload is not None else None)
    data, status = result.rsplit(b"\n", 1)
    return int(status), json.loads(data)


def verify_unread_success(sock):
    # Peek through the status line only. The response stays in the socket, and
    # acknowledgement headers and body never enter the caller.
    deadline = time.monotonic() + 10
    size = 1
    while size <= 1024:
        remaining = deadline - time.monotonic()
        require(remaining > 0, "daemon did not finish its HTTP status line")
        sock.settimeout(remaining)
        line = sock.recv(size, socket.MSG_PEEK)
        require(line, "daemon closed before its HTTP status line")
        if line.endswith(b"\r\n"):
            fields = line[:-2].split(b" ", 2)
            require(len(fields) == 3 and fields[0] in (b"HTTP/1.0", b"HTTP/1.1")
                    and fields[1] == b"200", "recovery did not return HTTP 200")
            return
        if len(line) == size:
            size += 1
        else:
            time.sleep(0.01)
    raise RuntimeError("daemon HTTP status line exceeds the probe limit")


def drop_reply(home, payload, committed=None):
    # First delivery waits for a separately observed commit. During recovery,
    # wait for the daemon to start its HTTP response before dropping the socket.
    # Neither path consumes the acknowledgement.
    body = json.dumps(payload).encode()
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as sock:
        sock.settimeout(10)
        sock.connect(str(home / "coven.sock"))
        sock.sendall(b"POST /api/v1/actions HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\n"
                     + f"Content-Length: {len(body)}\r\nConnection: close\r\n\r\n".encode() + body)
        if committed is None:
            verify_unread_success(sock)
            return
        deadline = time.monotonic() + 10
        while not committed():
            require(time.monotonic() < deadline, "daemon did not commit before the deadline")
            time.sleep(0.05)


def paused_definition():
    return {"action": "coven.automations.definition.create.v1", "adoptionKey": "psyche-18:control",
            "definition": {"schemaVersion": 1, "id": "psyche-18-control", "name": "Restart control",
                           "status": "PAUSED", "rrule": "FREQ=DAILY;BYHOUR=9", "timezone": "utc",
                           "misfire": "latest", "overlap": "forbid", "timeoutMinutes": 1,
                           "runtime": "coven-code", "prompt": "No execution requested."}}


def install_counter(root):
    # The native daemon only sees this local executable and system utilities.
    # Version probes do not count. An invocation must receive our test prompt.
    bindir = root / "bin"
    bindir.mkdir(mode=0o700)
    executable = bindir / "codex"
    executable.write_text("""#!/bin/sh
case "$1" in
    --version|-V|version) echo 'codex-cli 0.0.0'; exit 0 ;;
    --help|-h|help) exit 0 ;;
esac
if [ "$1" = exec ]; then
    case "$(cat)" in
        *psyche-18-direct-witness*)
            echo dispatch >> "$0.dispatches" || exit 1
            count=0
            while [ -f "$0.hold" ] && [ "$count" -lt 30 ]; do
                sleep 1
                count=$((count + 1))
            done
            [ ! -f "$0.hold" ] || exit 70
            echo 'Local control completed.'
            exit 0 ;;
    esac
fi
exit 64
""", encoding="utf-8")
    executable.chmod(0o700)
    return executable.with_suffix(".dispatches")


def attempt_identity(home):
    with closing(sqlite3.connect((home / "coven.sqlite3").as_uri() + "?mode=ro", uri=True)) as conn:
        identities = conn.execute(
            "SELECT occurrence_id, run_id, id, session_id FROM automation_attempts"
        ).fetchall()
    require(len(identities) == 1 and all(identities[0]), "expected one correlated attempt and session")
    return dict(zip(("occurrenceId", "runId", "attemptId", "sessionId"), identities[0]))


def run_record(home, run_id):
    with closing(sqlite3.connect((home / "coven.sqlite3").as_uri() + "?mode=ro", uri=True)) as conn:
        status, receipt_id = conn.execute(
            "SELECT status, receipt_id FROM automation_runs WHERE id = ?", (run_id,)
        ).fetchone()
    return {"status": status, "receiptId": receipt_id}


def direct_run(home, daemon, pid, counter, interrupt_recovery):
    def effects():
        return counter.read_text().splitlines() if counter.exists() else []

    project = home.parent / "project"
    project.mkdir(mode=0o700)
    tomorrow = (datetime.now(timezone.utc).weekday() + 1) % 7
    weekday = ("MO", "TU", "WE", "TH", "FR", "SA", "SU")[tomorrow]
    create = paused_definition()
    create["definition"].update(runtime="codex", cwd=str(project), status="ACTIVE",
                                rrule=f"FREQ=WEEKLY;BYDAY={weekday};BYHOUR=4",
                                prompt="psyche-18-direct-witness")
    status, _ = request(home, "actions", create)
    require(status == 200 and not effects(), "definition creation failed or dispatched unexpectedly")
    command = {"action": "coven.automations.occurrence.runNow.v1",
               "automationId": create["definition"]["id"], "adoptionKey": "psyche-18:direct-run"}
    hold = counter.with_suffix(".hold")
    if interrupt_recovery:
        hold.touch()
    drop_reply(home, command, lambda: rows(home)["automation_attempts"] == 1 and bool(effects()))
    original = attempt_identity(home)
    require(effects() == ["dispatch"], "expected one local worker invocation")
    before_restart = rows(home)
    before = run_record(home, original["runId"])
    if interrupt_recovery:
        require(before["receiptId"] is None and before["status"] == "running", "expected an in-flight run")
        # Disconnect the recovery caller before it can read any acknowledgement.
        drop_reply(home, command)
    require(daemon("restart") != pid, "daemon pid did not change")
    status, response = request(home, "actions", command)
    require(status == 200, "direct command replay failed")
    recovered = response["result"]
    after = run_record(home, original["runId"])
    if interrupt_recovery:
        require(recovered["status"] == "running", "replay did not report the held run as in flight")
        require(after == {"status": "running", "receiptId": None}, "stored run settled or acquired a receipt while held")
        require(rows(home)["automation_receipts"] == 0, "daemon recorded a receipt while the result was held")
        hold.unlink()
    for field in ("occurrenceId", "runId", "sessionId"):
        require(recovered[field] == original[field], f"replay changed {field}")
    status, refusal = request(home, "actions", dict(command, automationId="psyche-18-changed"))
    require((status, refusal["error"]["code"]) == (409, "ADOPTION_REPLAY_MISMATCH"), "expected conflict")
    require(attempt_identity(home) == original and effects() == ["dispatch"], "duplicate effect or changed attempt")
    final = rows(home)
    require(final["automation_attempts"] == final["sessions"] == 1, "unexpected attempt/session count")
    return {"identity": original, "beforeRestartRun": before, "recoveredRun": after,
            "replayStatus": recovered["status"], "conflict": [status, refusal["error"]["code"]],
            "workerDispatchCounts": [0, 1, len(effects())], "beforeRestartRows": before_restart, "finalRows": final}


@contextmanager
def running_daemon(daemon):
    try:
        yield daemon("start")
    except BaseException as failure:
        try:
            daemon("stop")
        except Exception as stop_error:
            raise failure from stop_error
        raise
    else:
        daemon("stop")


def probe(root, control):
    home = root / "daemon"
    user = root / "user"
    home.mkdir(mode=0o700)
    user.mkdir(mode=0o700)
    env = {"HOME": str(user), "COVEN_HOME": str(home), "PATH": os.environ["PATH"]}

    cli = "coven"
    if control in ("direct-run", "direct-missing-receipt"):
        cli = subprocess.check_output(["coven", "--print-native-binary-path"], env=env, cwd=root, text=True).strip()
        require(Path(cli).is_absolute() and Path(cli).is_file(), "expected an installed native Coven executable")
        counter = install_counter(root)
        env["PATH"] = str(root / "bin") + ":/usr/bin:/bin"

    def daemon(action):
        subprocess.run([cli, "daemon", action], cwd=root, env=env, check=True,
                       stdout=subprocess.PIPE, timeout=60)
        if action != "stop":
            info = (home / "coven.sock").stat()
            require(stat.S_ISSOCK(info.st_mode) and info.st_uid == os.getuid()
                    and stat.S_IMODE(info.st_mode) == 0o600, "expected a private owner-local socket")
            record = json.loads((home / "daemon.json").read_bytes())
            require(Path(record["socket"]).resolve() == (home / "coven.sock").resolve(), "wrong daemon socket")
            return record["pid"]

    with running_daemon(daemon) as pid:
        baseline = rows(home)
        require(not any(baseline.values()), "expected an unused daemon store")
        status, catalog = request(home, "capabilities")
        require(status == 200, "capability discovery failed")
        automations = next(entry for entry in catalog["capabilities"] if entry["id"] == "coven.automations")
        variants = [entry["variant"] for entry in automations["variantNegotiation"]["supported"]["actions"]]
        report = {"control": control, "supportedActions": variants, "initialRows": baseline}
        if control in ("direct-run", "direct-missing-receipt"):
            report.update(direct_run(home, daemon, pid, counter, control == "direct-missing-receipt"))
            return report
        if control == "fixture-routing":
            payload = json.loads((HERE / "request.json").read_bytes())
            require(payload["profile"] == "draft.psyche.automation-invocation.fixture.1"
                    and "projectRoot" not in payload, "expected the offline fixture")
            status, response = request(home, "adopted-sessions", payload)
            require((status, response["error"]["code"]) == (400, "invalid_request"), "recheck session route")
            report["sessionResponse"] = [status, response["error"]["message"]]
        else:
            payload = paused_definition()
            drop_reply(home, payload, lambda: rows(home)["automation_command_adoptions"] == 1)
            original = committed_command(home, payload["adoptionKey"])
            require(daemon("restart") != pid, "daemon pid did not change")
            if control == "lost-reply":
                status, reply = request(home, "actions", payload)
                result = reply["result"]
                require(status == 200 and result["outcome"] == "replayed"
                        and result["result"]["routine"]["id"] == payload["definition"]["id"]
                        and result["revision"] == 1
                        and result["replay"]["firstCommittedAt"] == original[2], "original definition was not recovered")
                report["replay"] = [result["outcome"], result["revision"], result["eventRef"]]
                payload["definition"]["id"] = "psyche-18-other-definition"
                status, reply = request(home, "actions", payload)
                require((status, reply["error"]["code"]) == (409, "ADOPTION_REPLAY_MISMATCH"), "expected conflict")
                report["conflict"] = [status, reply["error"]["code"]]
            else:
                status, reply = request(home, "actions", {"action": "coven.automations.receipt.get.v1",
                                                          "id": "receipt-psyche-18"})
                require((status, reply["error"]["code"]) == (404, "NOT_FOUND"), "expected missing receipt")
                report["receiptLookup"] = [status, reply["error"]["code"]]
            require(committed_command(home, payload["adoptionKey"]) == original, "original command changed")
        final = rows(home)
        expected = dict(baseline)
        expected["automation_command_adoptions"] = int(control != "fixture-routing")
        require(final == expected, "unexpected durable row counts")
        report["finalRows"] = final
        return report


if __name__ == "__main__":
    for case in ("fixture-routing", "lost-reply", "missing-receipt", "direct-run", "direct-missing-receipt"):
        with tempfile.TemporaryDirectory(prefix="psy18-", dir="/tmp") as directory:
            print(json.dumps(probe(Path(directory).resolve(), case), sort_keys=True), flush=True)
