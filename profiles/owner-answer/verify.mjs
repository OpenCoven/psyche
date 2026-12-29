// Offline vector and consumer compatibility check. Never accepts caller-supplied trust.
import { readFileSync } from "node:fs";
import { createHash, createPublicKey, verify } from "node:crypto";
import assert from "node:assert/strict";
import { pathToFileURL } from "node:url";
import { resolve } from "node:path";

const read = name => readFileSync(new URL(name, import.meta.url), "utf8");
const sha = data => createHash("sha256").update(data).digest("hex");
const json = value => JSON.stringify(value, (_, v) => v && typeof v === "object" && !Array.isArray(v)
  ? Object.fromEntries(Object.keys(v).sort().map(k => [k, v[k]])) : v);
const ref = value => "sha256:" + sha(json(value));
const data = read("vectors.json");
assert.equal(read("SHA256SUMS"), sha(data) + "  vectors.json\n");
const { keys, packets, invalid, records } = JSON.parse(data);
assert.equal(data, json(JSON.parse(data)));
const roles = ["identity", "threads", "coven", "measurement_passed", "independent_passed"];
const required = {request:[0,1,2,3,4],answer:[1],consume:[1,2],acknowledge:[1],revoke:[2]};
const pub = keys.map(key => createPublicKey({format:"der",type:"spki",
  key:Buffer.concat([Buffer.from("302a300506032b6570032100","hex"),Buffer.from(key)])}));
const profile = "psyche.experimental.owner-answer.v1";
function authenticate(packet) {
  const {profile:version, approval, at, fact, signatures} = packet;
  assert.equal(version, profile);
  assert(Buffer.byteLength(json(packet)) <= 8192);
  assert(Object.hasOwn(required, fact.kind));
  const ids = required[fact.kind];
  assert.equal(signatures.length, ids.length);
  ids.forEach((role,i) => {
    const msg = Buffer.from(json([profile,roles[role],approval,at,fact]));
    assert(verify(null,msg,pub[role],Buffer.from(signatures[i])));
  });
}
assert.equal(packets.length,6);
assert.equal(invalid.length,3);
packets.forEach(authenticate);
invalid.forEach(p => assert.throws(() => authenticate(p)));
const [r,a,no,use,ack,revoke] = packets;
const [request,response,consumption] = records;
const q = r.fact.proposal;
for (const p of packets) assert.equal(p.approval,request.approval_id);
for (const p of [a,no,revoke]) assert.equal(p.fact.request,ref(r));
for (const p of [a,no]) assert.equal(p.fact.owner,q.owner);
for (const p of [use,ack]) assert.equal(p.fact.answer,ref(a));
assert.equal(request.decision,null);
assert.equal(response.responder_principal_id,q.owner);
assert.equal(response.authority_evidence_digest,ref(a));
assert.equal(response.approved_action_digest,q.action);
assert.equal(response.scope_digest,q.scope);
assert.equal(consumption.attempt_id,q.attempt);
assert.equal(consumption.consumed_action_digest,q.action);
assert.equal(consumption.approval_response_id,response.approval_response_id);

// Model how an offline client handles a dropped result. A transport failure
// does not synthesize a denial and never schedules another submission.
function display(original,answer) {
  if (!original) return {status:"unresolved",retry:false};
  authenticate(original);
  authenticate(answer);
  assert.equal(original.fact.kind,"answer");
  assert.equal(original.fact.request,ref(r));
  assert.equal(answer.fact.request,ref(r));
  return {status:ref(original)===ref(answer)?original.fact.decision:"conflict",retry:false};
}
assert.deepEqual(display(null,a),{status:"unresolved",retry:false});
assert.equal(display(a,a).status,"approved");
assert.equal(display(no,no).status,"denied");
assert.equal(display(a,no).status,"conflict");

if (process.argv[2]) {
  const reader = resolve(process.argv[2],"src/lib/server/psyche-observation-reader.ts");
  const {observePsycheRecord} = await import(pathToFileURL(reader));
  // This deliberately permissive decoder tests the typed reader's own boundary.
  for (const item of [...records,...packets,...invalid]) {
    const read = async () => ({bytes:Buffer.from(json(item))});
    const decode = async bytes => ({result:"observed",record:JSON.parse(Buffer.from(bytes))});
    const result = await observePsycheRecord(read,decode,new AbortController().signal);
    if (item===request || item===response) {
      assert.equal(result.status,"observed");
      assert.equal(result.observation.authority,"none");
      assert.equal(result.observation.redispatch,false);
    } else assert.equal(result.status,"unavailable");
  }
  console.log("Cave typed reader: 2 observations, 10 excluded inputs");
}
console.log("Verified six signed packets, three negative controls and three canonical projections");
