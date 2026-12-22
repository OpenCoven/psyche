// Offline interoperability probe. Disposable keys never leave this process.
import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { createHash, generateKeyPairSync, sign } from "node:crypto";
import { cpSync, mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const binary = resolve(process.argv[2]);
const exportDir = process.argv[3];
if (exportDir) mkdirSync(exportDir, { mode: 0o700 });
const denialsSeen = {};
const profile = "psyche.repair.v1";
const root = mkdtempSync(join(tmpdir(), "psyche-repair-"));
const measure = fileURLToPath(new URL("./measure.py", import.meta.url));
const measurements = JSON.parse(
  execFileSync("python3", ["-I", "-B", "-S", measure], { timeout: 15000 }),
);
const canonical = (x) =>
  JSON.stringify(x, (_, v) =>
    v && typeof v === "object" && !Array.isArray(v)
      ? Object.fromEntries(
          Object.keys(v)
            .sort()
            .map((k) => [k, v[k]]),
        )
      : v,
  );
const hash = (x) =>
  "sha256:" + createHash("sha256").update(canonical(x)).digest("hex");
const roles = ["issuer", "implementer", "supervisor", "reviewer", "owner"];
const keys = Object.fromEntries(
  roles.map((role) => [role, generateKeyPairSync("ed25519")]),
);
const parties = Object.fromEntries(
  roles.map((role) => [
    role,
    {
      identity: hash(["identity", role]),
      enrollment: hash(["worker", role]),
      key: keys[role].publicKey
        .export({ format: "der", type: "spki" })
        .subarray(-32)
        .toString("hex"),
    },
  ]),
);
const id = (kind, n) => kind + "_" + String(n).padStart(26, "0");
const signature = (role, message) =>
  sign(null, Buffer.from(canonical(message)), keys[role].privateKey).toString(
    "hex",
  );
let serial = 0,
  checks = 0;

function invoke(config, op, value, denial) {
  const out = spawnSync(binary, ["--config", config, op], {
    input: typeof value === "string" ? value : canonical(value),
    encoding: "utf8",
    timeout: 30000,
  });
  assert.equal(
    out.status,
    denial ? 5 : 0,
    op +
      " " +
      (denial || "ok") +
      " " +
      out.stderr +
      " " +
      out.stdout.slice(0, 100),
  );
  assert.equal(out.stderr, "");
  const view = JSON.parse(out.stdout);
  if (denial) {
    assert.deepEqual(view, { status: denial });
    denialsSeen[denial] = (denialsSeen[denial] ?? 0) + 1;
  } else {
    assert.equal(view.application_authorized, false);
    assert.equal(view.historical, true);
    assert(!out.stdout.includes("signature"));
  }
  checks++;
  return view;
}

class Trial {
  constructor(objective = "interval", change = () => {}) {
    const n = ++serial;
    this.dir = join(root, String(n));
    mkdirSync(this.dir, { mode: 0o700 });
    this.reports = measurements.reports[objective];
    this.terms = structuredClone({
      ...parties,
      mission: hash(["mission", n]),
      task: id("int", n),
      graph: id("grf", n),
      delegation: id("dlg", n),
      lanes: [id("nod", 2 * n), id("nod", 2 * n + 1)],
      attempt: id("att", n),
      execution: hash(["execution", n]),
      placement: hash(["placement", n]),
      objective,
      base: this.reports.base.artifact,
      verifier: measurements.verifier,
      environment: measurements.environment,
      timeout_ms: 15000,
      valid_from: 100,
      expires: 200,
    });
    change(this.terms);
    this.pin = hash([profile, this.terms]);
    this.tip = this.pin;
    this.config = this.configure("data", true);
    this.packets = [];
    this.at = 100;
  }
  configure(name, record) {
    const path = join(this.dir, name + record + ".toml");
    writeFileSync(
      path,
      `schema_version = 'psyche.config.v1'
data_dir = ${JSON.stringify(join(this.dir, name))}
[coven]
socket = 'local.sock'
required_api_version = 'coven.daemon.v1'
[extensions."${profile}"]
subject = "${this.pin}"
record = ${record}
`,
      { mode: 0o600 },
    );
    return path;
  }
  packet(kind, fields = {}, role, at = this.at, previous = this.tip) {
    const actor =
      role ||
      {
        propose: "implementer",
        measure: "supervisor",
        interrupted: "supervisor",
        review: "reviewer",
        accept: "owner",
        acknowledge: "owner",
      }[kind] ||
      "issuer";
    const body = { kind, ...fields };
    const message = [profile, this.pin, previous, at, body];
    const sig = signature(actor, message);
    return {
      profile,
      subject: this.pin,
      previous,
      at,
      body,
      signature: sig,
      endorsement: signature("issuer", [
        "psyche.repair.endorse.v1",
        hash(message),
        sig,
      ]),
    };
  }
  inspect(config = this.config, tip = this.tip, denial) {
    return invoke(config, "repair-inspect", { profile, tip }, denial);
  }
  refuse(packet, reason) {
    invoke(this.config, "repair-record", packet, reason);
    if (this.view) assert.deepEqual(this.inspect(), this.view);
  }
  send(kind, fields = {}) {
    const packet = this.packet(kind, fields);
    // Close the process without consuming its acknowledgement.
    const lost = spawnSync(binary, ["--config", this.config, "repair-record"], {
      input: canonical(packet),
      stdio: ["pipe", "ignore", "pipe"],
      timeout: 30000,
    });
    assert.equal(lost.status, 0);
    this.view = this.inspect(this.config, hash(packet));
    this.packets.push(packet);
    this.tip = hash(packet);
    this.at++;
    assert.equal(this.view.tip, this.tip);
    // Each call starts a new CLI process. Replay as if the reply had been lost and retry the exact message.
    assert.deepEqual(invoke(this.config, "repair-record", packet), this.view);
    assert.deepEqual(this.inspect(), this.view);
    return this.tip;
  }
  open() {
    this.send("open", { terms: this.terms });
  }
  assign(role) {
    return hash([role, this.tip]);
  }
  propose(variant) {
    this.variant = variant;
    this.artifact = this.reports[variant].artifact;
    this.proposal = this.send("propose", {
      artifact: this.artifact,
      assignment: this.assign("implementer"),
    });
  }
  reserve() {
    this.reservation = this.send("reserve", {
      proposal: this.proposal,
      assignment: this.assign("verifier"),
    });
  }
  measurement(variant = this.variant) {
    const objective = this.terms.objective;
    this.measured ??= new Map();
    const key = this.reservation + variant;
    if (!this.measured.has(key)) {
      const measured = JSON.parse(
        execFileSync(
          "python3",
          ["-I", "-B", "-S", measure, objective, variant, this.reservation],
          { timeout: this.terms.timeout_ms },
        ),
      );
      assert.equal(measured.environment, this.terms.environment);
      assert.equal(measured.verifier, this.terms.verifier);
      const result = measured.reports[objective][variant];
      for (const field of ["artifact", "failures", "comparisons"])
        assert.equal(result[field], this.reports[variant][field]);
      this.measured.set(key, result);
    }
    const { artifact, elapsed_ms, ...report } = this.measured.get(key);
    return { reservation: this.reservation, artifact, elapsed_ms, report };
  }
  measure() {
    this.measurementId = this.send("measure", this.measurement());
  }
  admit() {
    this.admission = this.send("admit_review", {
      measurement: this.measurementId,
      assignment: this.assign("reviewer"),
    });
  }
  decision(decision) {
    return {
      admission: this.admission,
      artifact: this.artifact,
      decision,
      rationale: hash([decision, this.tip]),
    };
  }
  review(decision) {
    this.verdict = this.send("review", this.decision(decision));
  }
  accept() {
    this.send("accept", { verdict: this.verdict, approval: id("apr", serial) });
  }
  terminal(outcome = "succeeded") {
    return {
      verdict: this.verdict,
      receipt: hash(["receipt", this.tip]),
      outcome,
    };
  }
  finish(outcome = "succeeded") {
    const receipt = this.terminal(outcome);
    this.send("receipt", receipt);
    assert.equal(this.view.history.outcome, outcome);
    assert.equal(this.view.status, "settled");
    this.refuse(this.packet("receipt", this.terminal()), "closed");
    this.send("acknowledge", { receipt: receipt.receipt });
    assert.equal(this.view.history.acknowledged, true);
    assert.deepEqual(
      invoke(this.config, "repair-record", this.packets[1]),
      this.view,
    );
  }
}

function revision(objective) {
  const t = new Trial(objective);
  t.open();
  t.propose("wrong");
  t.reserve();
  t.measure();
  t.admit();
  t.review("revise");
  assert.equal(t.view.stage, "revision_requested");
  const earlier = t.verdict;
  t.refuse(
    t.packet("propose", {
      artifact: t.artifact,
      assignment: t.assign("duplicate"),
    }),
    "correlation",
  );
  assert(t.view.history.revisions[0].report.failures > 0);
  const earlierReport = t.measurement().report;
  const oldTip = t.tip;
  cpSync(join(t.dir, "data"), join(t.dir, "prefix"), { recursive: true });
  t.propose("fixed");
  t.reserve();
  t.refuse(
    t.packet("measure", { ...t.measurement(), report: earlierReport }),
    "verification_mismatch",
  );
  t.measure();
  t.admit();
  t.review("approve");
  t.refuse(
    t.packet("accept", { verdict: earlier, approval: id("apr", 1) }),
    "correlation",
  );
  t.refuse(t.packet("receipt", t.terminal()), "owner_required");
  t.accept();
  t.finish();
  assert.equal(t.view.history.revisions.length, 2);
  assert.equal(t.view.history.revisions[1].report.failures, 0);
  const backup = t.configure("restored", false);
  cpSync(join(t.dir, "data"), join(t.dir, "restored"), { recursive: true });
  assert.deepEqual(t.inspect(backup), t.view);
  const prefix = t.configure("prefix", false);
  t.inspect(prefix, t.tip, "correlation");
  assert.equal(t.inspect(prefix, oldTip).status, "indeterminate");
  invoke(backup, "repair-record", t.packets[0], "profile_disabled");
  if (exportDir) {
    writeFileSync(
      join(exportDir, objective + ".jsonl"),
      t.packets.map(canonical).join("\n") + "\n",
      { flag: "wx", mode: 0o600 },
    );
    writeFileSync(
      join(exportDir, objective + ".view.json"),
      canonical(t.view) + "\n",
      { flag: "wx", mode: 0o600 },
    );
  }
  console.log(
    JSON.stringify({ objective, tip: t.tip, history: t.view.history }),
  );
}

function denials() {
  for (const field of ["identity", "enrollment", "key"]) {
    const overlap = new Trial("floor", (terms) => {
      terms.reviewer[field] = terms.implementer[field];
    });
    overlap.refuse(
      overlap.packet("open", { terms: overlap.terms }),
      "separation",
    );
  }
  for (const field of ["base", "verifier"]) {
    const other = new Trial("lower", (terms) => {
      terms[field] = hash("substitution");
    });
    other.refuse(other.packet("open", { terms: other.terms }), "scope");
  }
  const t = new Trial();
  t.inspect(t.config, t.pin, "unavailable");
  const open = t.packet("open", { terms: t.terms });
  t.refuse({ ...open, profile: "psyche.repair.v2" }, "unsupported");
  t.refuse({ ...open, extra: "unexpected" }, "malformed");
  t.refuse('{"at":1,"at":2}', "malformed");
  t.refuse({ ...open, endorsement: open.signature }, "signature");
  t.refuse({ ...open, subject: hash("different") }, "correlation");
  t.open();
  const proposal = {
    artifact: t.reports.wrong.artifact,
    assignment: t.assign("implementer"),
  };
  t.refuse(t.packet("propose", proposal, "owner"), "signature");
  t.refuse(t.packet("propose", proposal, "implementer", 200), "expired");
  t.refuse(t.packet("propose", proposal, "implementer", 99), "expired");
  t.refuse(
    t.packet("propose", { ...proposal, artifact: hash("unknown") }),
    "artifact",
  );
  t.propose("wrong");
  t.refuse(
    t.packet("admit_review", {
      measurement: t.tip,
      assignment: t.assign("reviewer"),
    }),
    "missing_verification",
  );
  t.refuse(
    t.packet("reserve", { proposal: t.tip, assignment: proposal.assignment }),
    "correlation",
  );
  t.reserve();
  const actual = t.measurement();
  t.refuse(t.packet("measure", t.measurement("fixed")), "correlation");
  t.refuse(
    t.packet("measure", { ...actual, report: t.measurement("fixed").report }),
    "verification_mismatch",
  );
  t.refuse(
    t.packet("measure", { ...actual, elapsed_ms: 15001 }),
    "verification_mismatch",
  );
  t.refuse(
    t.packet("measure", { ...actual, reservation: hash("other") }),
    "correlation",
  );
  t.refuse(t.packet("measure", actual, "reviewer"), "signature");
  t.measure();
  t.admit();
  t.refuse(
    t.packet("review", {
      ...t.decision("approve"),
      artifact: t.reports.fixed.artifact,
    }),
    "correlation",
  );
  t.refuse(
    t.packet("review", t.decision("approve"), "implementer"),
    "signature",
  );
  t.review("approve");
  assert.equal(t.view.stage, "verification_failed");
  t.refuse(t.packet("receipt", t.terminal()), "verification_failed");
  t.refuse(
    t.packet("accept", { verdict: t.verdict, approval: id("apr", 1) }),
    "verification_failed",
  );
  t.finish("failed");

  const otherRun = new Trial();
  otherRun.open();
  otherRun.propose("wrong");
  otherRun.reserve();
  otherRun.refuse(
    otherRun.packet("measure", {
      ...otherRun.measurement(),
      report: actual.report,
    }),
    "verification_mismatch",
  );
  otherRun.measure();
  otherRun.admit();
  otherRun.refuse(
    t.packets.find((p) => p.body.kind === "review"),
    "correlation",
  );
  otherRun.review("reject");
  otherRun.finish("failed");

  const rejected = new Trial("lower");
  rejected.open();
  rejected.propose("fixed");
  rejected.reserve();
  rejected.measure();
  rejected.admit();
  rejected.review("reject");
  rejected.refuse(
    rejected.packet("receipt", rejected.terminal()),
    "review_required",
  );
  rejected.finish("failed");

  for (const reason of ["cancel", "revoke", "interrupted"]) {
    const s = new Trial("floor");
    s.open();
    s.propose("fixed");
    s.reserve();
    const delayed = s.packet("measure", s.measurement());
    s.send(reason);
    s.refuse(delayed, "correlation");
    s.refuse(s.packet("measure", s.measurement()), "closed");
    assert.equal(s.view.status, "indeterminate");
    assert.equal(s.view.history.receipt, null);
    assert.equal(
      s.view.history.stopped,
      {
        cancel: "cancel_pending",
        revoke: "revoked",
        interrupted: "verification_incomplete",
      }[reason],
    );
  }
}

function concurrent(t, packet) {
  return new Promise((resolve, reject) => {
    const child = spawn(binary, ["--config", t.config, "repair-record"], {
      timeout: 30000,
    });
    let text = "";
    child.on("error", reject);
    child.stdout.on("data", (chunk) => {
      text += chunk;
    });
    child.on("close", (code) => resolve([code, JSON.parse(text)]));
    child.stdin.end(canonical(packet));
  });
}

async function races(cancel = false) {
  const t = new Trial("floor");
  t.open();
  t.propose("fixed");
  t.reserve();
  t.measure();
  t.admit();
  t.review("approve");
  t.accept();
  const receipt = t.packet("receipt", t.terminal());
  const other = cancel
    ? t.packet("cancel")
    : t.packet("receipt", { ...t.terminal(), receipt: hash("contradictory") });
  const contenders = [receipt, other, receipt, other];
  const replies = await Promise.all(contenders.map((p) => concurrent(t, p)));
  assert.equal(replies.filter(([code]) => code === 0).length, 2);
  const winner = replies.find(([code]) => code === 0)[1];
  for (const [index, [code, response]] of replies.entries()) {
    if (code === 0) {
      assert.equal(hash(contenders[index]), winner.tip);
      assert.deepEqual(response, winner);
    } else {
      assert.equal(code, 5);
      assert(["conflict", "correlation"].includes(response.status));
    }
  }
  assert.deepEqual(t.inspect(t.config, winner.tip), winner);
  assert(["cancel_pending", "receipt_observed"].includes(winner.stage));
  console.log(
    JSON.stringify({
      race: cancel ? "cancel vs receipt" : "conflicting receipts",
      winner: winner.tip,
      stage: winner.stage,
    }),
  );
}

try {
  denials();
  await races();
  await races(true);
  for (const target of ["interval", "floor", "lower"]) revision(target);
  console.log(JSON.stringify({ checks, denialsSeen }));
} finally {
  rmSync(root, { recursive: true, force: true });
}
