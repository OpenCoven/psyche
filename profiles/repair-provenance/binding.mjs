// Qualification only. The caller obtains the view directly from the installed
// historical reader. Shape checks alone do not authenticate a producer.
import { createHash } from "node:crypto";

export const base =
  "sha256:80f956f132c8be1e6b92c5b0216688f54b4cd0b04ddb7a89201cc7250f30158d";
export const verifier =
  "sha256:e51405e0080cedb4aeec52fc7c3b892a65e037fe14f05abbbf5f1ae394424dda";
export const replacements = new Map([
  [
    "sha256:d9f8ddbf80e54e2684103fd3828ba422196e0e90fbd0677d7abdfd2684477cb5",
    "wrong",
  ],
  [
    "sha256:7f22093ff3f75c166accd2fd328accf3ce1e898fcddec37b4cb077571a53d248",
    "fixed",
  ],
]);

export const bytes = (text) =>
  "sha256:" + createHash("sha256").update(text).digest("hex");
export const canonical = (value) =>
  JSON.stringify(value, (_, x) =>
    x && typeof x === "object" && !Array.isArray(x)
      ? Object.fromEntries(
          Object.keys(x)
            .sort()
            .map((k) => [k, x[k]]),
        )
      : x,
  );
export const hash = (x) => bytes(canonical(x));

const required = {
  profile: "psyche.automation.review-inspection.v1",
  resultProfile: "psyche.automation.role-catalog-result.v3",
  status: "verified",
  reviewRule: "nonempty_signed_text",
  reviewOutcome: "succeeded",
};
const digest = /^sha256:[a-f0-9]{64}$/;
const fields = {
  executionId: /^psyche-execution:[0-7][0-9A-HJKMNP-TV-Z]{25}$/,
  attemptId: /^attempt-run-[a-f0-9]{32}-1$/,
  receiptId: /^receipt-[a-f0-9]{32}$/,
  requestDigest: digest,
  admittedDigest: digest,
  implementerAssignment: digest,
  reviewerAssignment: digest,
  proposalDigest: digest,
};

export function bind(view) {
  if (
    Object.keys(view).length !==
      Object.keys(required).length + Object.keys(fields).length ||
    Object.entries(required).some(([k, v]) => view[k] !== v) ||
    Object.entries(fields).some(
      ([k, re]) => typeof view[k] !== "string" || !re.test(view[k]),
    ) ||
    view.implementerAssignment === view.reviewerAssignment ||
    !replacements.has(view.proposalDigest)
  )
    throw new Error("ineligible_source");
  return Object.freeze({
    ...view,
    commitment: hash(["psyche.qualification.review-source.v1", view]),
  });
}

export function eligible(source, failures) {
  if (
    !Number.isSafeInteger(failures) ||
    failures < 0 ||
    failures > 9283 ||
    source.reviewRule !== required.reviewRule
  )
    throw new Error("invalid_measurement");
  return failures ? "verification_failed" : "independent_review_required";
}
