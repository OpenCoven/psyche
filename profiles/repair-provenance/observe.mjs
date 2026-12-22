// This process owns disposable qualification roles only. No live admission.
import { fork, spawnSync } from "node:child_process";
import { generateKeyPairSync, randomBytes, sign } from "node:crypto";
import { readFileSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";
import {
  base,
  bind,
  bytes,
  canonical,
  eligible,
  hash,
  verifier,
} from "./binding.mjs";

const [python, psyche, tools, root] = process.argv.slice(2);
const input = JSON.parse(readFileSync(0, "utf8"));
const source = bind(input.view);
const profile = "psyche.repair.v1";
const supervisor = fileURLToPath(new URL("./supervisor.mjs", import.meta.url));
const program = bytes(readFileSync(supervisor));
const context = hash([
  "psyche.qualification.origin.v1",
  source.commitment,
  input.packet,
  input.receipt,
  input.host,
  program,
]);
mkdirSync(root, { mode: 0o700 });
const save = (name, value) =>
  writeFileSync(join(root, name), canonical(value) + "\n", {
    mode: 0o600,
    flag: "wx",
  });
const keys = {};
function party(role, key) {
  if (!key) {
    const pair = generateKeyPairSync("ed25519");
    keys[role] = pair.privateKey;
    key = pair.publicKey
      .export({ format: "der", type: "spki" })
      .subarray(-32)
      .toString("hex");
  }
  return {
    key,
    identity: hash([context, "test-role", role]),
    enrollment: hash([context, "test-key", key]),
  };
}
const signature = (role, message) =>
  sign(null, Buffer.from(canonical(message)), keys[role]).toString("hex");
// Fresh qualification record IDs. Never coerce the producer attempt into a Psyche ID.
const id = (kind) =>
  kind + "_00" + randomBytes(12).toString("hex").toUpperCase();
const child = fork(
  supervisor,
  [python, tools, input.host.python, source.proposalDigest],
  { env: {}, execArgv: [], timeout: 35000 },
);
const exit = new Promise((resolve) =>
  child.once("exit", (code) => resolve(code)),
);
function receive() {
  return new Promise((resolve, reject) => {
    const failed = () => reject(new Error("supervisor_unavailable"));
    child.once("exit", failed);
    child.once("message", (m) => {
      child.off("exit", failed);
      resolve(m);
    });
  });
}
try {
  const { key, environment } = await receive();
  const terms = {
    mission: context,
    task: id("int"),
    graph: id("grf"),
    delegation: id("dlg"),
    lanes: [id("nod"), id("nod")],
    attempt: id("att"),
    execution: hash([
      "psyche.qualification.execution.v1",
      source.executionId,
      source.attemptId,
    ]),
    placement: source.admittedDigest,
    objective: "interval",
    base,
    verifier,
    environment,
    timeout_ms: 15000,
    valid_from: 100,
    expires: 200,
    issuer: party("issuer"),
    owner: party("owner"),
    reviewer: party("reviewer"),
    implementer: party("implementer"),
    supervisor: party("supervisor", key),
  };
  const subject = hash([profile, terms]);
  const config = join(root, "local.toml");
  const configure = (record) =>
    writeFileSync(
      config,
      `schema_version = "psyche.config.v1"
data_dir = ${JSON.stringify(join(root, "data"))}
[coven]
socket = "local.sock"
required_api_version = "coven.daemon.v1"
[extensions."psyche.repair.v1"]
subject = "${subject}"
record = ${record}
`,
      { mode: 0o600 },
    );
  configure(true);
  const call = (op, object, expected = 0) => {
    const result = spawnSync(psyche, ["--config", config, "repair-" + op], {
      input: canonical(object),
      encoding: "utf8",
      timeout: 10000,
      maxBuffer: 65536,
    });
    const response = JSON.parse(result.stdout);
    assert.equal(result.status, expected, response.status);
    return response;
  };
  let tip = subject,
    at = 100;
  function append(body, signed) {
    const message = [profile, subject, tip, at, body];
    const sig =
      signed ??
      signature(body.kind === "propose" ? "implementer" : "issuer", message);
    const event = {
      profile,
      subject,
      previous: tip,
      at,
      body,
      signature: sig,
      endorsement: signature("issuer", [
        "psyche.repair.endorse.v1",
        hash(message),
        sig,
      ]),
    };
    save(at + ".json", event);
    const original = call("record", event);
    tip = hash(event);
    assert.equal(original.tip, tip);
    assert.deepEqual(call("inspect", { profile, tip }), original);
    assert.deepEqual(call("record", event), original);
    at++;
    return original;
  }
  save("origin.json", { ...input, program, subject });
  append({ kind: "open", terms });
  append({
    kind: "propose",
    artifact: source.proposalDigest,
    assignment: source.implementerAssignment,
  });
  append({
    kind: "reserve",
    proposal: tip,
    assignment: hash([context, tip, key]),
  });
  const reservation = tip;
  const reply = receive();
  child.send({ subject, reservation, at });
  const { body, signature: signed } = await reply;
  assert.equal(await exit, 0);
  assert.equal(body.kind, "measure");
  const measured = append(body, signed);
  configure(false);
  const historical = call("inspect", { profile, tip });
  assert.deepEqual(historical, measured);
  assert.equal(historical.status, "indeterminate");
  assert.equal(historical.application_authorized, false);
  assert.equal(historical.history.receipt, null);
  const [revision] = historical.history.revisions;
  assert.equal(revision.review_assignment, null);
  assert.equal(revision.decision, null);
  const summary = {
    context,
    subject,
    tip,
    reservation,
    source: source.commitment,
    executionId: source.executionId,
    receiptId: source.receiptId,
    artifact: revision.artifact,
    report: revision.report,
    disposition: eligible(source, revision.report.failures),
    independentReview: false,
    applicationAuthorized: false,
  };
  save("inspection.json", historical);
  save("summary.json", summary);
  console.log(canonical(summary));
} finally {
  if (child.connected) child.disconnect();
}
