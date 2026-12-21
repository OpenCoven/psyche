"""Regenerate the two public, ASCII-only admission vectors in this directory."""

import hashlib
import json
from pathlib import Path


def canonical(obj):
    return json.dumps(obj, sort_keys=True, separators=(",", ":")).encode()


def digest(obj):
    return "sha256:" + hashlib.sha256(canonical(obj)).hexdigest()


def vector(selected):
    assignments, proof = [], []
    for role, order, specialty, local, pin in [
        ("implementer", "builder", "implementer", selected,
         "a26367d4acffe61019221a89b7fc149a0cba1fd7e812a53b30cc48fd901c1d09"),
        ("reviewer", "examiner", "critic", "a",
         "232266dbd48771a7920d0e872548663faf5c4ffbd032b904295d7478fea931f0"),
    ]:
        grant = (dict(capabilities=["analysis.read"], scope="signed_input_read")
                 if role == "implementer" else dict(capabilities=[], scope="none"))
        assignments.append(dict(role=role, role_version=1, role_digest="sha256:" + pin,
                                enrollment="worker-" + role, effective_grant=grant))
        snapshot = dict(producerInstance="local-authority", authorityKeyId="key:synthetic-paired-v1",
                        familiarId=order, order=order,
                        identityDigest=digest(order),
                        roles=[dict(id=k, roleSkillDigest=digest(k), orderRole=specialty,
                                    active=True, restriction="unrestricted") for k in ("a", "b")])
        choice = dict(role=role, enrollment="worker-" + role, roleId=local,
                      snapshotDigest=digest(snapshot))
        proof.append(dict(choice=choice, snapshot=snapshot, familiarOrder=dict(
            order=order, orderRole=specialty, vocabulary="opencoven.familiar_orders.v1")))
    return canonical(dict(schema_version="psyche.experimental.role_assignment.v2",
                          catalog_digest="sha256:d4a8dc99c987a9fddbc267b1682d3b20c1b0cc0d65b15e877329d89b12acedf1",
                          assignments=assignments, familiar_selections=proof))


if __name__ == "__main__":
    for name in ("a", "b"):
        Path(__file__).with_name(f"{name}.json").write_bytes(vector(name))
