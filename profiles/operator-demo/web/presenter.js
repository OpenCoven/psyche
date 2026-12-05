const byId = (name) => document.getElementById(name);
const casesNav = byId("cases");
const timeline = byId("timeline");
const descriptions = {
  "Submit request": "The Build handler ran once. Psyche registered the request and is waiting for receipt evidence.",
  "Missing receipt": "The receipt is still missing. The request stays open for recovery.",
  "Wrong signer": "Psyche refused evidence signed by an issuer outside this request’s trust policy.",
  "Reopen both": "Fresh Build and Psyche processes reopened the same IDs and the same decision. The independent handler witness stayed at one.",
  "Signed conflict": "Psyche quarantined the conflicting submission and retained the original verified receipt.",
  "Reopen quarantine": "A fresh Psyche process reopened the quarantine and the original verified receipt together.",
};
const names = {
  acknowledged: "Acknowledged action",
  "lost-ack": "Lost acknowledgment",
  subscriber: "Installed Coven subscriber",
};
let selection = "acknowledged";
let stepIndex = 0;
let cases = [];
let lastRecord = null;
let following = false;

function navButton(container, title, activeAttribute, value, action) {
  const button = document.createElement("button");
  button.type = "button";
  button.textContent = title;
  if (value !== null) button.setAttribute(activeAttribute, value);
  button.addEventListener("click", action);
  container.append(button);
  return button;
}

function navigate(index) {
  stepIndex = index;
  byId("proof").open = false;
  render();
  byId("step-title").focus({ preventScroll: true });
}

function render() {
  const active = cases.find(({ id }) => id === selection);
  if (!active) return;
  stepIndex = Math.min(stepIndex, active.steps.length - 1);
  const step = active.steps[stepIndex];
  casesNav.replaceChildren();
  for (const { id } of cases) {
    navButton(casesNav, names[id], "aria-pressed", String(id === selection), () => {
      selection = id;
      navigate(0);
    });
  }
  timeline.replaceChildren();
  active.steps.forEach(({ title }, index) => {
    const item = document.createElement("li");
    navButton(item, title, "aria-current", index === stepIndex ? "step" : null, () => navigate(index));
    timeline.append(item);
  });
  const source = selection === "subscriber" ? "Installed Coven" : "Build fixture";
  byId("source-mode").textContent = (following ? "Following" : "Recorded") + " · " + source;
  byId("case-context").textContent = names[selection];
  byId("step-title").textContent = step.title;
  byId("handler-count").textContent = step.handler_calls;
  const result = step.evidence;
  const fields = Object.keys(result).length;
  byId("proof-summary").textContent = fields + (fields === 1 ? " field" : " fields");
  byId("decision").textContent = result.code ? result.result + " / " + result.code : "Sequences " + result.sequences.join(" → ");
  const signed = selection === "lost-ack"
    ? "The signed evidence binds the original receipt to this action. The outcome remains ambiguous and requires reconciliation."
    : "Psyche verified the trusted binding over the original receipt.";
  byId("explanation").textContent = step.title === "Signed receipt" ? signed : step.explanation || descriptions[step.title] || "";
  const receipt = result.original_receipt_digest || result.receipt;
  byId("receipt-row").hidden = !receipt;
  byId("receipt").textContent = receipt || "";
  const exit = Number.isInteger(step.exit) ? "   # exit " + step.exit : "";
  byId("command").textContent = step.command + exit;
  byId("evidence").textContent = JSON.stringify(result, null, 2);
  byId("position").textContent = (stepIndex + 1) + " of " + active.steps.length;
  byId("previous").disabled = stepIndex === 0;
  byId("next").disabled = stepIndex + 1 === active.steps.length;
}

function subscriber(chapter) {
  const { evidence } = chapter;
  return {
    id: "subscriber",
    steps: [{
      title: "Resume the authenticated stream",
      command: chapter.command,
      handler_calls: evidence.hostCounts.at(-1),
      explanation: "After restart, the subscriber resumed one event at a time. A foreign or expired cursor was refused. Reset replayed the same prefix and the host still counted one entry.",
      evidence: { source: chapter.source, ...evidence },
    }],
  };
}

async function load() {
  let follow = false;
  try {
    const response = await fetch("/recording.json", { cache: "no-store" });
    if (!response.ok) throw new Error("Replay unavailable");
    const envelope = await response.json();
    follow = envelope.follow;
    const record = envelope.record;
    if (!record || !record.cases.length) {
      byId("notice").textContent = "Waiting for the first observed decision…";
      return;
    }
    const nextRecord = JSON.stringify(record);
    if (lastRecord !== nextRecord) {
      lastRecord = nextRecord;
      cases = [...record.cases];
      if (record.runtime) cases.push(subscriber(record.runtime));
      if (!cases.some(({ id }) => id === selection)) selection = cases[0].id;
      following = follow && !record.complete;
      byId("notice").textContent = record.complete ? "" : "This run is partial. Only recorded observations are shown.";
      byId("workspace").hidden = false;
      render();
    }
  } catch {
    byId("notice").textContent = "Could not read this operator replay.";
  } finally {
    if (follow) setTimeout(load, 1000);
  }
}

byId("previous").addEventListener("click", () => navigate(stepIndex - 1));
byId("next").addEventListener("click", () => navigate(stepIndex + 1));
load();
