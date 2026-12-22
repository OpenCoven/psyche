// One measurement, no API for caller-supplied results, commands or source.
// Invoked only by the private qualification harness on a trusted host.
import { generateKeyPairSync, sign } from "node:crypto";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { base, bytes, canonical, replacements, verifier } from "./binding.mjs";

const [python, root, interpreter, proposal] = process.argv.slice(2);
const program = join(root, "measure.py");
const variant = replacements.get(proposal);
function checkFiles() {
  if (
    !variant ||
    bytes(readFileSync(python)) !== "sha256:" + interpreter ||
    bytes(readFileSync(program)) !== verifier ||
    bytes(readFileSync(join(root, "interval", "base.py"))) !== base ||
    bytes(readFileSync(join(root, "interval", variant + ".py"))) !== proposal
  )
    throw new Error("untrusted_program");
}
checkFiles();
const run = (args) =>
  execFileSync(python, ["-I", "-B", "-S", ...args], {
    env: {},
    cwd: root,
    timeout: 15000,
    maxBuffer: 8192,
    stdio: ["ignore", "pipe", "pipe"],
  });
const environment = bytes(
  run([
    "-c",
    `import json,sys
sys.stdout.write(json.dumps(["sha256:${interpreter}",sys.version,sys.platform,"-I -B -S"],separators=(",",":")))`,
  ]),
);
const { publicKey, privateKey } = generateKeyPairSync("ed25519");
const key = publicKey
  .export({ format: "der", type: "spki" })
  .subarray(-32)
  .toString("hex");
process.send({ key, environment });
process.once("message", ({ subject, reservation, at }) => {
  if (
    ![subject, reservation].every((x) => /^sha256:[0-9a-f]{64}$/.test(x)) ||
    !Number.isSafeInteger(at)
  )
    throw new Error("invalid_reservation");
  checkFiles();
  const result = JSON.parse(run([program, "interval", variant, reservation]));
  checkFiles();
  const { artifact, elapsed_ms, ...report } = result.reports.interval[variant];
  if (
    result.environment !== environment ||
    result.verifier !== verifier ||
    artifact !== proposal ||
    report.comparisons !== 9283
  )
    throw new Error("unbound_measurement");
  const body = { kind: "measure", reservation, artifact, elapsed_ms, report };
  const message = ["psyche.repair.v1", subject, reservation, at, body];
  const signature = sign(
    null,
    Buffer.from(canonical(message)),
    privateKey,
  ).toString("hex");
  process.send({ body, signature }, () => process.disconnect());
});
