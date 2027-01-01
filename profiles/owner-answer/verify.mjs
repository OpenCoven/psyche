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
const vectors = JSON.parse(data);
assert.deepEqual(Object.keys(vectors).sort(), ["invalid","keys","packets","records"]);
const { keys, packets, invalid, records } = vectors;
assert.equal(data, json(JSON.parse(data)));
const roles = ["identity", "threads", "coven", "measurement_passed", "independent_passed"];
const required = {request:[0,1,2,3,4],answer:[1],consume:[1,2],acknowledge:[1],revoke:[2]};
// Pin the ordered fixture keys separately from the replaceable file checksum.
assert.equal(sha(json(keys)), "c3e99b1526a59616d53b96fad7c4cdc722480eb84412f87cb353da836d683a45");
const fields = {
  request:["kind","proposal"],
  answer:["decision","kind","owner","request"],
  consume:["action","answer","attempt","kind"],
  acknowledge:["answer","kind"],
  revoke:["kind","request"],
};
const pub = keys.map(key => createPublicKey({format:"der",type:"spki",
  key:Buffer.concat([Buffer.from("302a300506032b6570032100","hex"),Buffer.from(key)])}));
const profile = "psyche.experimental.owner-answer.v1";
function authenticate(packet) {
  const {profile:version, approval, at, fact, signatures} = packet;
  assert.deepEqual(Object.keys(packet).sort(), ["approval","at","fact","profile","signatures"]);
  assert.equal(version, profile);
  assert(Number.isSafeInteger(at));
  assert(Array.isArray(signatures));
  assert(Buffer.byteLength(json(packet)) <= 8192);
  assert(Object.hasOwn(required, fact.kind));
  assert.deepEqual(Object.keys(fact).sort(), fields[fact.kind]);
  const ids = required[fact.kind];
  assert.equal(signatures.length, ids.length);
  ids.forEach((role,i) => {
    const sig = signatures[i];
    assert(Array.isArray(sig) && sig.length === 64);
    assert(sig.every(b => Number.isInteger(b) && b >= 0 && b <= 255));
    const msg = Buffer.from(json([profile,roles[role],approval,at,fact]));
    assert(verify(null,msg,pub[role],Buffer.from(signatures[i])));
  });
}
assert.equal(packets.length,6);
assert.equal(invalid.length,3);
packets.forEach(authenticate);
invalid.forEach(p => assert.throws(() => authenticate(p)));
const [r,a,no,use,ack,revoke] = packets;
const [request,response] = records;
const q = r.fact.proposal;
assert.deepEqual(packets.map(p => p.fact.kind), ["request","answer","answer","consume","acknowledge","revoke"]);
const digests = ["action","authority_revision","execution","independent_review","measurement",
  "native_approval","objective","project","revision","scope"];
const prefixes = {attempt:"att",graph:"grf",intent:"int",lane:"nod"};
assert.deepEqual(Object.keys(q).sort(), [...digests,...Object.keys(prefixes),"expires","owner","producer","initiator"].sort());
for (const field of digests) assert.match(q[field], /^sha256:[0-9a-f]{64}$/);
for (const [field,prefix] of Object.entries(prefixes)) {
  assert.match(q[field], new RegExp("^" + prefix + "_[0-7][0-9A-HJKMNP-TV-Z]{25}$"));
}
assert.match(q.initiator, /^[A-Za-z0-9:._-]{1,96}$/);
assert.equal(q.owner, "owner:1");
assert.equal(q.producer, "coven:1");
assert.notEqual(q.measurement, q.independent_review);
assert(Number.isSafeInteger(q.expires));
assert(r.at < q.expires);
for (const p of packets) assert.equal(p.approval, r.approval);
for (const p of [a,no,revoke]) assert.equal(p.fact.request,ref(r));
for (const p of [a,no]) {
  assert.equal(p.fact.owner,q.owner);
  assert(p.at >= r.at && p.at < q.expires);
}
assert.equal(a.fact.decision,"approved");
assert.equal(no.fact.decision,"denied");
for (const p of [use,ack]) {
  assert.equal(p.fact.answer,ref(a));
  assert(p.at >= a.at);
}
assert(use.at < q.expires);
assert.equal(use.fact.attempt,q.attempt);
assert.equal(use.fact.action,q.action);

// Ensure the three controls actually exercise distinct expected failures.
const changed = structuredClone(a);
changed.signatures[0][0] ^= 1;
const unsupported = {...a,profile: profile + "2"};
const missing = structuredClone(r);
missing.signatures.pop();
assert.deepEqual(invalid,[changed,unsupported,missing]);

// Encode the first 128 bits of the domain-separated digest as a ULID.
// No canonical record from the fixture participates in the derivation.
function named(prefix) {
  const digest = sha(json([profile,prefix,q.producer,q.native_approval]));
  let n = BigInt("0x" + digest.slice(0,32));
  let id = "";
  for (let i = 0; i < 26; i++) {
    id = "0123456789ABCDEFGHJKMNPQRSTVWXYZ"[Number(n & 31n)] + id;
    n >>= 5n;
  }
  return prefix + id;
}
const instant = seconds => new Date(seconds * 1000).toISOString().replace(".000Z","Z");
const approval_id = named("apr_");
const approval_response_id = named("aps_");
assert.equal(r.approval, approval_id);
function checkRecords(actual) {
  assert.deepEqual(actual, [
    {
      schema_version:"psyche.approval.v1", approval_id, node_id:q.lane,
      requester_principal_id:q.initiator, decision:null, expires_at:instant(q.expires),
    },
    {
      schema_version:"psyche.approval_response.v1", approval_id, approval_response_id,
      node_id:q.lane, responder_principal_id:a.fact.owner, decision:a.fact.decision,
      approved_action_digest:q.action, scope_digest:q.scope,
      authority_evidence_digest:ref(a), responded_at:instant(a.at),
    },
    {
      schema_version:"psyche.approval_consumption.v1", approval_id, approval_response_id,
      approval_consumption_id:named("apc_"), attempt_id:use.fact.attempt,
      consumed_action_digest:use.fact.action, consumed_at:instant(use.at),
    },
  ]);
}
checkRecords(records);
for (const [i, record] of records.entries()) {
  for (const field of Object.keys(record)) {
    const copy = structuredClone(records);
    copy[i][field] = field === "decision" ? "denied" : "unrelated";
    assert.throws(() => checkRecords(copy), assert.AssertionError);
    delete copy[i][field];
    assert.throws(() => checkRecords(copy), assert.AssertionError);
  }
  const extra = structuredClone(records);
  extra[i].authority = "execute";
  assert.throws(() => checkRecords(extra), assert.AssertionError);
}

// Model how an offline client handles a dropped result. A transport failure
// does not synthesize a denial and never schedules another submission.
function display(original,answer) {
  for (const p of original === null ? [answer] : [answer,original]) {
    assert(p && typeof p === "object");
    authenticate(p);
    assert.equal(p.fact.kind,"answer");
    assert(["approved","denied","withdrawn","expired"].includes(p.fact.decision));
    assert(p.at >= r.at);
    assert.equal(p.at >= q.expires, p.fact.decision === "expired");
    assert.equal(p.approval,r.approval);
    assert.equal(p.fact.owner,q.owner);
    assert.equal(p.fact.request,ref(r));
  }
  if (original === null) return {status:"unresolved",retry:false};
  return {status:ref(original)===ref(answer)?original.fact.decision:"conflict",retry:false};
}
for (const other of [r,ack,use,revoke,...invalid]) {
  assert.throws(() => display(null,other), assert.AssertionError);
  assert.throws(() => display(a,other), assert.AssertionError);
  assert.throws(() => display(other,a), assert.AssertionError);
}
for (const original of [false,0,""]) {
  assert.throws(() => display(original,a), assert.AssertionError);
}
assert.deepEqual(display(no,a),{status:"conflict",retry:false});
assert.deepEqual(display(null,no),{status:"unresolved",retry:false});
assert.deepEqual(display(null,a),{status:"unresolved",retry:false});
assert.equal(display(a,a).status,"approved");
assert.equal(display(no,no).status,"denied");
assert.equal(display(a,no).status,"conflict");

const wrapped = structuredClone(a);
wrapped.signatures[0][0] += 256;
assert.throws(() => authenticate(wrapped), assert.AssertionError);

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
