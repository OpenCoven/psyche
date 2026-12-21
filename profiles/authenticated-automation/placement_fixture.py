"""Owner projections for the disposable familiar placement qualification only."""

import hashlib
import json
import os
import tempfile
import sqlite3
from contextlib import closing

from qualify_installed import require
from qualify_pair import digest_json, report


def publish(directory, name, content, *, replace=False):
    """Install one complete owner file. Never replace a committed generation."""
    with tempfile.NamedTemporaryFile(dir=directory, delete=False) as tmp:
        tmp.write(content)
        tmp.flush()
        os.fsync(tmp.fileno())
    try:
        if replace:
            os.replace(tmp.name, directory / name)
        else:
            os.link(tmp.name, directory / name)
            os.unlink(tmp.name)
        fd = os.open(directory, os.O_RDONLY)
        try:
            os.fsync(fd)
        finally:
            os.close(fd)
    finally:
        if os.path.exists(tmp.name):
            os.unlink(tmp.name)


def authorize(home, policy):
    """Single owner writer in a disposable home. Reserve before publishing any choice."""
    journal = home.home / "psyche-placement-v3.owner"
    raw = json.dumps(policy, sort_keys=True, separators=(",", ":")).encode()
    if not journal.exists():
        journal.mkdir(mode=0o700)
        fd = os.open(home.home, os.O_RDONLY)
        try:
            os.fsync(fd)
        finally:
            os.close(fd)
        publish(journal, "reservation", raw)
    generation = 1 + max((int(p.name) for p in journal.iterdir() if p.name != "reservation"), default=0)
    require(generation <= 65536, "qualification journal full")
    publish(journal, str(generation), hashlib.sha256(raw).hexdigest().encode())
    pin = hashlib.sha256((journal / "reservation").read_bytes()).hexdigest()
    publish(home.home, "psyche-placement-v3.head", f"{pin}:{generation}".encode(), replace=True)
    publish(home.home, "psyche-placement-v3.json", raw, replace=True)


def projection(home, lane, workers, selected):
    identities, choices, expected = [], [], []
    entries = lane.enrollment(workers)
    for worker, order, specialty, local_id in zip(
        entries, ("builder", "examiner"), ("implementer", "critic"), (selected, "a"), strict=True
    ):
        members = [dict(id=key, orderRole=specialty, roleSkillDigest=digest_json([order, key]),
                        active=True, restriction="unrestricted") for key in ("a", "b")]
        snapshot = dict(authorityKeyId=home.public_pin["keyId"],
                        producerInstance=home.public_pin["producerInstance"],
                        familiarId=order, order=order, identityDigest=digest_json(order), roles=members)
        choice = dict(role=worker["role"], enrollment=worker["id"], roleId=local_id,
                      snapshotDigest=digest_json(snapshot))
        classification = dict(order=order, orderRole=specialty, vocabulary="opencoven.familiar_orders.v1")
        identities.append(snapshot)
        choices.append(choice)
        expected.append(dict(snapshot=snapshot, choice=choice, familiarOrder=classification))
    policy = dict(enabled=True, automationId="pair", automationRevision=1,
                  requestDigest=digest_json(lane.request()), identities=identities, choices=choices,
                  enrollment=dict(catalogDigest=lane.request()["catalogDigest"], workers=entries))
    return policy, expected


def provision(home, lane, workers, selected):
    policy, expected = projection(home, lane, workers, selected)
    authorize(home, policy)
    return expected


def rollback(home):
    path = home.home / "psyche-placement-v3.json"
    policy = json.loads(path.read_bytes())
    policy["enabled"] = False
    policy["identities"][0]["roles"][0]["active"] = False
    authorize(home, policy)
    report("new-placement-disabled", changedMembership=True)


def verify(data, result, admitted):
    path = data / "automation-role-host.sqlite3"
    with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
        rows = db.execute("SELECT admitted FROM assignments WHERE execution=?",
                          (result["executionId"],)).fetchall()
    encoded = json.dumps(admitted, sort_keys=True, separators=(",", ":")).encode()
    require(rows == [(encoded,)], "durable admission differs from the independent reconstruction")
    require(digest_json(admitted) == result["admittedDigest"], "wrong placement commitment")
    report("placement-verified", admittedDigest=result["admittedDigest"],
           selection=admitted["familiar_selections"][0]["choice"]["roleId"],
           canonicalBytes=len(encoded))
