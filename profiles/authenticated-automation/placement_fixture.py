"""Owner projections for the disposable familiar placement qualification only."""

import json
import sqlite3
from contextlib import closing

from qualify_installed import require, write_private
from qualify_pair import digest_json, report


def provision(home, lane, workers, selected):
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
    write_private(home.home / "psyche-placement-v3.json", json.dumps(policy))
    return expected


def rollback(home):
    path = home.home / "psyche-placement-v3.json"
    policy = json.loads(path.read_bytes())
    policy["enabled"] = False
    policy["identities"][0]["roles"][0]["active"] = False
    write_private(path, json.dumps(policy))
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
