const { readFileSync, writeFileSync } = require("node:fs");
const {
  createHash,
  createPrivateKey,
  createPublicKey,
  sign,
} = require("node:crypto");
const fixtures = JSON.parse(readFileSync(process.argv[2])).fixtures;
const b = fixtures.binding,
  e = fixtures.receiptEvidence;
const sorted = (v) =>
  Array.isArray(v)
    ? v.map(sorted)
    : v && typeof v === "object"
      ? Object.fromEntries(
          Object.keys(v)
            .sort()
            .map((k) => [k, sorted(v[k])]),
        )
      : v;
const jcs = (v) => JSON.stringify(sorted(v));
const hash = (data) => createHash("sha256").update(data).digest("hex");
const digest = (value) => ({
  algorithm: "sha256",
  canonicalization: "jcs-rfc8785",
  value,
});
const seed = hash("public synthetic OpenCoven paired automation v1 fixture");
const key = createPrivateKey({
  key: Buffer.from("302e020100300506032b657004220420" + seed, "hex"),
  format: "der",
  type: "pkcs8",
});
const pin = {
  role: "dispatch-authority",
  producerInstance: "local-authority",
  keyId: "key:synthetic-paired-v1",
  proofRef: "proof:synthetic-paired-v1",
  publicKeyDerHex: createPublicKey(key)
    .export({ type: "spki", format: "der" })
    .toString("hex"),
  validFrom: "2026-09-01T00:00:00.000Z",
  validUntil: null,
  revokedAt: null,
};
const seal = (record, domain) => {
  delete record.integrity;
  delete record.authentication;
  const value = hash(
    Buffer.concat([
      Buffer.from(domain),
      Buffer.from([0]),
      Buffer.from(jcs(record)),
    ]),
  );
  record.integrity = digest(value);
  record.authentication = {
    method: "ed25519",
    keyId: pin.keyId,
    proofRef: pin.proofRef,
    signedDigest: value,
    signature: sign(null, Buffer.from(value, "hex"), key).toString("hex"),
  };
};
const profile = "coven.psyche.invocation.v1",
  caps = ["analysis.read"],
  request = { operation: "sha256", text: "Hello, Psyche! 🐈\n" };
b.producer.instanceId = pin.producerInstance;
b.authorization.operation = "automation.dispatch.scheduled";
b.authorization.outcome = "permit";
b.capabilities = { requested: caps, granted: caps, denied: [], degraded: [] };
b.risk = { riskClass: "R0", sideEffectClass: "local_read" };
b.approval = {
  requirement: "not_required",
  evidence: null,
  scopeDigest: null,
  expiresAt: null,
  use: null,
  consumption: { state: "not_required" },
};
b.runtime = {
  runtimeId: "psyche",
  descriptorVersion: "sha256-text.1",
  descriptorDigest: digest(
    hash(
      jcs({
        profile,
        runtime: "psyche",
        operation: "sha256",
        maxTextBytes: 4096,
        capabilities: caps,
      }),
    ),
  ),
  capabilities: caps,
  selectionRationale: "exact_requirement_match",
};
seal(b, "opencoven:coven-automations-authority-binding:v1");
const corr = { ...b.base };
delete corr.occurrenceKey;
delete corr.adoptionKey;
const i = {
  profile,
  audience: "psyche.automation.v1",
  producerInstance: pin.producerInstance,
  invocationKey: b.base.adoptionKey,
  ...corr,
  bindingDigest: "sha256:" + b.integrity.value,
  requestDigest: "sha256:" + hash(jcs(request)),
};
seal(i, "opencoven:coven-psyche-invocation:v1");
const packet = { invocation: i, executionBinding: b, request };
const result = {
  profile: "psyche.automation.result.v1",
  producerInstance: i.producerInstance,
  invocationKey: i.invocationKey,
  attemptId: i.attemptId,
  executionId: "psyche-execution:01K4X7VWMG0000000000000000",
  requestDigest: i.requestDigest,
  outputDigest: "sha256:" + hash(request.text),
};
const baseReceipt = {
  schemaVersion: "coven.automations.v1",
  receiptId: e.receiptId,
  ...corr,
  identity: { familiarId: "fixture" },
  authority: { principal: { principalId: b.principal.principalId } },
  runtime: { runtimeId: "psyche", capabilities: caps },
  resultDigest: digest(hash(jcs(result))),
  exercisedCapabilities: caps,
  sideEffectClass: "local_read",
  outcome: { disposition: "succeeded" },
  producedAt: "2026-09-03T12:00:01.000Z",
  producer: b.producer,
  privacy: {
    classification: "operational",
    retention: { classification: "standard" },
  },
};
baseReceipt.integrity = {
  ...digest(hash(jcs(baseReceipt))),
  authentication: "none",
};
Object.assign(e, {
  ...corr,
  baseReceiptDigest: digest(baseReceipt.integrity.value),
  bindingDigest: b.integrity,
  approval: b.approval,
  risk: b.risk,
  producer: b.producer,
  capabilities: { ...b.capabilities, exercised: caps },
  runtime: { ...b.runtime },
});
delete e.runtime.selectionRationale;
for (const k of Object.keys(e.authorization))
  e.authorization[k] = b.authorization[k];
seal(e, "opencoven:coven-automations-authority-receipt-evidence:v1");
writeFileSync(
  process.argv[3],
  JSON.stringify(
    { pin, receipt: { packet, result, baseReceipt, receiptEvidence: e } },
    null,
    2,
  ) + "\n",
);
