// Qualification only. The trusted Phase 4 reader must have produced these
// observations. Do not deserialize arbitrary project state or infer permission.
import assert from "node:assert/strict";
import {readFileSync,statSync} from "node:fs";
import {join} from "node:path";
function read(file) {
  assert(statSync(file).size<=65536);
  return JSON.parse(readFileSync(file,"utf8"));
}
function inspect(x) {
  const m=x.mission,r=x.historicalRepair;
  assert.equal(m.profile,"psyche.mission.observation.v1");
  assert.equal(r.profile,"psyche.repair.v1");
  assert.equal(m.attempt,r.attempt);
  assert.equal(m.task,r.graph);
  assert.equal(m.objective,r.objective);
  assert.equal(m.base,r.base);
  assert.equal(m.adoption,"adoption_unknown");
  assert.equal(m.independentReview,"unestablished");
  assert.equal(m.ownerAcceptance,"unestablished");
  assert.equal(m.authority,"none");
  assert.equal(m.applicationAuthorized,false);
  assert.equal(x.redispatch,false);
  assert.equal(m.producerEvidence.status,"verified");
  assert.equal(m.producerEvidence.principal,m.principal);
  assert.equal(m.producerEvidence.reviewRule,"nonempty_signed_text");
  const revision=r.history.revisions.at(-1);
  assert.equal(revision.artifact,m.producerEvidence.proposal);
  assert.equal(revision.approval,null);
  assert.equal(revision.admission,null);
  assert.equal(revision.report.comparisons,9283);
  assert.equal(x.qualification,revision.report.failures?"verification_failed":"independent_review_required");
  return {checkpoint:m.checkpoint,request:m.requestDigest,binding:m.bindingDigest,attempt:m.attempt,
    revision:revision.proposal,measurement:revision.measurement,failures:revision.report.failures,
    workerEntries:m.producerEvidence.workers.map(w=>w.entry),producerReceipt:m.producerEvidence.receiptDigest,
    qualification:x.qualification,ownerAnswer:"unsupported",effect:"unknown",authorizedActions:[]};
}
const missions=["missionA","missionB","probe3"].map(n=>read(join(process.argv[2],n+".recovered")));
const rows=missions.map(inspect);
assert.deepEqual(rows.map(r=>r.failures),[0,0,882]);
for (const key of ["attempt","task","base"]) {
  const copy=structuredClone(missions[0]);
  copy.mission[key]=key==="base"?"invalid":missions[1].mission[key];
  assert.throws(()=>inspect(copy));
}
console.log(JSON.stringify(rows));
