// Qualification only. The trusted Phase 4 reader must have produced these
// observations. Do not deserialize arbitrary project state or infer permission.
import assert from "node:assert/strict";
import {closeSync,constants,fstatSync,openSync,readSync} from "node:fs";
import {join} from "node:path";
const limit = 65536;
function read(file) {
  const fd = openSync(file, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
  try {
    const stat = fstatSync(fd);
    assert(stat.isFile() && stat.size <= limit);
    const data = Buffer.alloc(stat.size + 1);
    let offset = 0;
    while (offset < data.length) {
      const n = readSync(fd, data, offset, data.length - offset);
      if (!n) break;
      offset += n;
    }
    assert.equal(offset, stat.size);
    return decode(data.subarray(0,offset));
  } finally {
    closeSync(fd);
  }
}
function decode(data) {
  assert(data.length <= limit);
  // The pinned reader emits a single compact JSON object. Round-trip its
  // spelling to reject duplicate keys and lossy numeric conversions.
  const text = new TextDecoder("utf-8",{fatal:true,ignoreBOM:true}).decode(data);
  const record = JSON.parse(text);
  const compact = JSON.stringify(record);
  assert(text === compact || text === compact + "\n", "ambiguous mission observation");
  return record;
}
function digest(value, field) {
  assert(typeof value === "string" && /^sha256:[0-9a-f]{64}$/.test(value), field);
}
function inspect(x) {
  const m=x.mission,r=x.historicalRepair;
  assert.equal(m.profile,"psyche.mission.observation.v1");
  assert.equal(r.profile,"psyche.repair.v1");
  const ids = {attempt:"att", task:"grf", intent:"int", delegation:"dlg",
    implementer:"nod", reviewer:"nod", request:"req"};
  for (const [field, prefix] of Object.entries(ids)) {
    assert(typeof m[field] === "string" &&
      new RegExp("^"+prefix+"_[0-7][0-9A-HJKMNP-TV-Z]{25}$").test(m[field]), field);
  }
  for (const field of ["base","verifier","requestDigest","bindingDigest","checkpoint"]) {
    digest(m[field], field);
  }
  assert.equal(m.objective, "interval");
  assert.equal(m.intent, r.task);
  assert.equal(m.delegation, r.delegation);
  assert.equal(m.verifier, r.verifier);
  assert.notEqual(m.implementer, m.reviewer);
  assert.deepEqual([m.implementer,m.reviewer], r.lanes);
  assert.equal(m.attempt,r.attempt);
  assert.equal(m.task,r.graph);
  assert.equal(m.objective,r.objective);
  assert.equal(m.base,r.base);
  // These observations precede independent judgment and owner submission.
  // A producer receipt concerns the worker, never repair settlement.
  assert.equal(x.authority, "none");
  assert.equal(x.applicationAuthorized, false);
  assert.equal(m.redispatch, false);
  assert.equal(m.disposition, "indeterminate");
  assert.equal(r.historical, true);
  assert.equal(r.status, "indeterminate");
  assert.equal(r.stage, "measured");
  assert.equal(r.application_authorized, false);
  assert.equal(r.history.acknowledged, false);
  for (const field of ["receipt", "outcome", "stopped"]) assert.equal(r.history[field], null);
  assert.equal(m.adoption,"adoption_unknown");
  assert.equal(m.independentReview,"unestablished");
  assert.equal(m.ownerAcceptance,"unestablished");
  assert.equal(m.authority,"none");
  assert.equal(m.applicationAuthorized,false);
  assert.equal(x.redispatch,false);
  assert.equal(m.producerEvidence.status,"verified");
  assert(typeof m.principal === "string" && /^principal:[A-Za-z0-9:._-]{1,96}$/.test(m.principal));
  assert.equal(m.producerEvidence.principal,m.principal);
  const {workers,receiptDigest} = m.producerEvidence;
  digest(receiptDigest, "producer receipt");
  assert(Array.isArray(workers) && workers.length === 2);
  assert.deepEqual(workers.map(w => w.role), ["implementer","reviewer"]);
  for (const worker of workers) {
    digest(worker.assignment, "worker assignment");
    digest(worker.entry, "worker entry");
    assert.equal(worker.outcome, "succeeded");
  }
  assert.notEqual(workers[0].entry, workers[1].entry);
  assert.equal(m.producerEvidence.reviewRule,"nonempty_signed_text");
  assert(Array.isArray(r.history.revisions) && r.history.revisions.length > 0);
  const revision=r.history.revisions.at(-1);
  for (const field of ["artifact","proposal","measurement"]) digest(revision[field], field);
  assert.equal(revision.measurement, r.tip);
  digest(revision.report.trace, "comparison trace");
  const {failures,comparisons} = revision.report;
  assert(Number.isSafeInteger(failures) && failures >= 0 && failures <= comparisons);
  assert.equal(revision.artifact,m.producerEvidence.proposal);
  assert.equal(revision.approval,null);
  assert.equal(revision.admission,null);
  for (const field of ["decision","verdict","review_assignment","rationale"]) {
    assert.equal(revision[field], null, field);
  }
  assert.equal(revision.report.comparisons,9283);
  assert.equal(x.qualification,revision.report.failures?"verification_failed":"independent_review_required");
  return {checkpoint:m.checkpoint,request:m.requestDigest,binding:m.bindingDigest,attempt:m.attempt,
    revision:revision.proposal,measurement:revision.measurement,failures:revision.report.failures,
    workerEntries:m.producerEvidence.workers.map(w=>w.entry),producerReceipt:m.producerEvidence.receiptDigest,
    qualification:x.qualification,ownerAnswer:"unsupported",effect:"unknown",authorizedActions:[]};
}
for (const ambiguous of [
  Buffer.from('{"authority":"owner","authority":"none"}\n'),
  Buffer.from('{"failures":0.0}\n'),
  Buffer.from('{"measurement":1e999}\n'),
  Buffer.from([34,255,34,10]),
  Buffer.alloc(65537,32),
]) assert.throws(() => decode(ambiguous));
const missions = ["missionA","missionB","probe3"].map(name => {
  try {
    const record = read(join(process.argv[2],name+".recovered"));
    inspect(record);
    return record;
  } catch {
    throw new Error("Incompatible Phase 4 observation for " + name);
  }
});
function cohort(inputs) {
  const rows = inputs.map(inspect);
  for (const key of ["attempt","binding","checkpoint"]) {
    assert.equal(new Set(rows.map(row => row[key])).size, inputs.length, key);
  }
  return rows;
}
const rows=cohort(missions);
assert.throws(() => cohort([missions[0],missions[0],missions[2]]), assert.AssertionError);
assert.deepEqual(rows.map(r=>r.failures),[0,0,882]);
for (const key of ["attempt","task","base"]) {
  const copy=structuredClone(missions[0]);
  copy.mission[key]=key==="base"?"invalid":missions[1].mission[key];
  assert.throws(()=>inspect(copy));
}
for (const mutate of [
  ({historicalRepair:r}) => { r.tip = r.base; },
  ({historicalRepair:r}) => { delete r.history.revisions.at(-1).proposal; },
  ({historicalRepair:r}) => { delete r.history.revisions.at(-1).report.trace; },
  ({historicalRepair:r}) => { r.history.revisions.at(-1).report.failures = false; },
  ({mission:m}) => { delete m.principal; delete m.producerEvidence.principal; },
  ({mission:m}) => { m.producerEvidence.workers.pop(); },
  ({mission:m}) => { m.producerEvidence.workers[1].outcome = "failed"; },
  ({mission:m}) => { m.producerEvidence.workers[1].entry = m.producerEvidence.workers[0].entry; },
  ({mission:m}) => { delete m.producerEvidence.receiptDigest; },
  x => { x.authority = "owner"; },
  x => { x.applicationAuthorized = true; },
  ({mission:m}) => { m.redispatch = true; },
  ({historicalRepair:r}) => { r.application_authorized = true; },
  ({historicalRepair:r}) => { r.history.acknowledged = true; },
  ({historicalRepair:r}) => { r.history.receipt = "settled"; },
  ({historicalRepair:r}) => { r.history.outcome = "success"; },
  ({historicalRepair:r}) => { r.history.revisions.at(-1).decision = "approved"; },
  ({historicalRepair:r}) => { r.history.revisions.at(-1).verdict = "passed"; },
  ({mission:m,historicalRepair:r}) => { delete m.attempt; delete r.attempt; },
  ({mission:m,historicalRepair:r}) => { m.base = r.base = "invalid"; },
  ({historicalRepair:r}) => { r.lanes.reverse(); },
  ({historicalRepair:r}) => { r.task = missions[1].historicalRepair.task; },
  ({historicalRepair:r}) => { r.delegation = "other"; },
  ({mission:m}) => { m.verifier = m.base; },
  ({mission:m}) => { delete m.bindingDigest; },
]) {
  const copy = structuredClone(missions[0]);
  mutate(copy);
  assert.throws(() => inspect(copy), assert.AssertionError);
}
console.log(JSON.stringify(rows));
