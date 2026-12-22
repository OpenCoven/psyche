import { test } from "node:test";
import assert from "node:assert/strict";
import { bind, bytes, eligible } from "./binding.mjs";
import { mkdtempSync, writeFileSync, rmSync, readFileSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const digest = (n) => "sha256:" + String(n).repeat(64);
const source = {
  profile: "psyche.automation.review-inspection.v1",
  resultProfile: "psyche.automation.role-catalog-result.v3",
  status: "verified",
  reviewRule: "nonempty_signed_text",
  reviewOutcome: "succeeded",
  executionId: "psyche-execution:01MAEPVC8GR8H1XYC7AD5G013M",
  attemptId: "attempt-run-bed14570a6c242f2b449b57065a16340-1",
  receiptId: "receipt-6b7dca3b8e914f0ea4e80c1fb9413688",
  admittedDigest: digest(1),
  requestDigest: digest(2),
  implementerAssignment: digest(3),
  reviewerAssignment: digest(4),
  proposalDigest:
    "sha256:7f22093ff3f75c166accd2fd328accf3ce1e898fcddec37b4cb077571a53d248",
};

test("verified placement cannot certify independent judgment", () => {
  assert.equal(eligible(bind(source), 0), "independent_review_required");
  assert.equal(eligible(bind(source), 882), "verification_failed");
});

test("no partial views or overlapping assignments", () => {
  for (const key of Object.keys(source)) {
    const partial = { ...source };
    delete partial[key];
    assert.throws(() => bind(partial));
  }
  for (const change of [
    { status: "result_available" },
    { reviewRule: "approved" },
    { resultProfile: "psyche.automation.role-catalog-result.v2" },
    { reviewerAssignment: digest(3) },
    { proposalDigest: digest(7) },
    { unknown: true },
  ]) {
    assert.throws(() => bind({ ...source, ...change }));
  }
});

test("every original reference participates in the commitment", () => {
  const first = bind(source);
  assert.equal(
    bind(Object.fromEntries(Object.entries(source).reverse())).commitment,
    first.commitment,
  );
  for (const field of [
    "executionId",
    "attemptId",
    "receiptId",
    "requestDigest",
    "admittedDigest",
    "implementerAssignment",
    "reviewerAssignment",
  ]) {
    const changed = source[field].slice(0, -3) + "9" + source[field].slice(-2);
    assert.notEqual(
      bind({ ...source, [field]: changed }).commitment,
      first.commitment,
    );
  }
  for (const n of [NaN, null, 9284, -1, 0.1])
    assert.throws(() => eligible(first, n));
});

test("substitution stops before the supervisor announces a key", () => {
  const dir = mkdtempSync(join(tmpdir(), "repair-pin-"));
  try {
    writeFileSync(join(dir, "measure.py"), "# changed procedure\n");
    const pin = bytes(readFileSync(process.execPath)).slice(7);
    const program = fileURLToPath(new URL("./supervisor.mjs", import.meta.url));
    for (const [interpreter, artifact] of [
      [pin, source.proposalDigest],
      ["0".repeat(64), source.proposalDigest],
      [pin, digest(9)],
    ]) {
      const out = spawnSync(
        process.execPath,
        [program, process.execPath, dir, interpreter, artifact],
        { encoding: "utf8", timeout: 5000 },
      );
      assert.equal(out.status, 1);
      assert.equal(out.stdout, "");
      assert.match(out.stderr, /Error: untrusted_program/);
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
