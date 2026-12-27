// Run with node --test tests/agent-hud.cjs. No desktop or provider.
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");

const bridge = fs.readFileSync(require.resolve("../src/ui/bridge.js"), "utf8");
const html = fs.readFileSync(require.resolve("../src/ui/agent/agent.html"), "utf8");
const inlineScript = html.match(/<script>([\s\S]*?)<\/script>/)[1];

function createHud(exact = []) {
  const sent = [];
  const nodes = {};
  const noop = () => {};
  const element = (tag = "div") => ({
    tagName: tag.toUpperCase(),
    hidden: false,
    className: "",
    textContent: "",
    style: {},
    attrs: {},
    children: [],
    offsetWidth: 0,
    classList: { add: noop, remove: noop, toggle: noop },
    addEventListener(name, handler) { this[name] = handler; },
    setAttribute(k, v) { this.attrs[k] = v; },
    appendChild(child) { this.children.push(child); },
    querySelector: element,
    querySelectorAll: () => [],
  });
  const get = (id) => (nodes[id] ??= element());
  let init;
  const document = {
    documentElement: { style: {} },
    head: element("head"),
    getElementById: get,
    createElement: (tag) => element(tag),
    createTextNode: (t) => ({ nodeValue: t, textContent: t }),
    addEventListener(name, cb) { if (name === "DOMContentLoaded") init ??= cb; },
  };
  const window = { ipc: { postMessage: (s) => sent.push(JSON.parse(s)) } };
  const ctx = vm.createContext({ window, document, clearTimeout: noop, setTimeout: noop });
  vm.runInContext(bridge, ctx);
  if (init) init();
  window.__UI = { exact };
  vm.runInContext(inlineScript, ctx);
  return { set: ctx.set, get, sent };
}

test("running progress shows accessibility badge, step counter, pause and cancel", () => {
  const { set, get, sent } = createHud();
  set({
    phase: "running",
    phaseLabel: "Running",
    observation: "Accessibility",
    step: 2,
    maxSteps: 25,
    text: "Click Save",
    lastConfirmed: { step: 1, kind: "open app", summary: "Opening Notepad" },
    stepItems: [{ index: 1, label: "Opening Notepad", state: "confirmed" }],
  });
  assert.equal(get("phase").textContent, "Running");
  assert.equal(get("obs").textContent, "Accessibility");
  assert.equal(get("obs").hidden, false);
  assert.equal(get("counter").textContent, "2 / 25");
  assert.equal(get("confirmed").hidden, false);
  assert.equal(get("btn-pause").hidden, false);
  assert.equal(get("btn-resume").hidden, true);
  assert.equal(get("btn-approve").hidden, true);
  assert.equal(get("btn-cancel").hidden, false);
  assert.equal(get("steps").children[0].attrs["data-notr"], "");
  assert.equal(get("steps").children[0].className, "confirmed");
  get("btn-pause").click();
  get("btn-cancel").click();
  assert.deepEqual(sent.map((m) => m.ch), ["agent-pause", "agent-cancel"]);
});

test("only interface messages and shortcut hints use HUD translations", () => {
  const { set, get } = createHud([["Computer control paused.", "En pause."], ["Resume", "Reprendre"]]);
  set({phase: "paused", text: "Computer control paused."});
  assert.equal(get("msg").textContent, "En pause.");
  assert.match(get("keys").children[1].textContent, /Reprendre/);
  set({phase: "running", text: "Resume"});
  assert.equal(get("msg").textContent, "Resume");
});

test("paused state shows resume and cancel buttons", () => {
  const { set, get, sent } = createHud();
  set({
    phase: "paused",
    phaseLabel: "Paused",
    paused: true,
    text: "Computer control paused.",
    step: 1,
    maxSteps: 25,
  });
  assert.equal(get("card").className, "paused");
  assert.equal(get("btn-pause").hidden, true);
  assert.equal(get("btn-resume").hidden, false);
  assert.equal(get("btn-approve").hidden, true);
  assert.equal(get("btn-cancel").hidden, false);
  get("btn-resume").click();
  assert.deepEqual(sent.map((m) => m.ch), ["agent-resume"]);
});

test("focus revalidation and risky confirm show continue and cancel with safe textContent", () => {
  const { set, get, sent } = createHud();
  set({
    phase: "revalidate",
    phaseLabel: "Focus changed",
    detail: "notepad → calc",
    text: "Focus changed. Review the updated plan before continuing.",
    steps: ["<img src=x onerror=alert(1)>"],
    ask: true,
    risky: true,
  });
  assert.match(get("card").className, /\bask\b/);
  assert.match(get("card").className, /\brevalidate\b/);
  assert.match(get("card").className, /\brisky\b/);
  assert.equal(get("detail").textContent, "notepad → calc");
  assert.equal(get("btn-approve").hidden, false);
  assert.equal(get("btn-pause").hidden, true);
  assert.equal(get("steps").children[0].textContent, "<img src=x onerror=alert(1)>");
  assert.equal(get("steps").children[0].attrs["data-notr"], "");
  get("btn-approve").click();
  assert.deepEqual(sent.map((m) => m.ch), ["agent-approve"]);
});

test("destination renders safely with local and remote scope labels and hides when absent", () => {
  const { set, get } = createHud([
    ["On this computer", "Sur cet ordinateur"],
    ["Leaves this computer", "Quitte cet ordinateur"],
  ]);
  set({ phase: "running", text: "Go" });
  assert.equal(get("dest").hidden, true);
  assert.equal(get("dest-text").textContent, "");

  set({
    phase: "review",
    text: "Task",
    destination: "<img src=x onerror=alert(1)>",
    destinationLocal: false,
    ask: true,
  });
  assert.equal(get("dest").hidden, false);
  assert.equal(get("dest-text").textContent, "<img src=x onerror=alert(1)>");
  assert.equal(get("dest-text").title, get("dest-text").textContent);
  assert.equal(get("dest-scope").textContent, "Quitte cet ordinateur");

  set({
    phase: "review",
    text: "Task",
    destination: "Ollama (local) · qwen3-vl:4b · 127.0.0.1:11434",
    destinationLocal: true,
    ask: true,
  });
  assert.equal(get("dest").hidden, false);
  assert.equal(get("dest-scope").textContent, "Sur cet ordinateur");
  set({ phase: "running", text: "Go" });
  assert.equal(get("dest-text").title, "");
  assert.equal(get("dest").hidden, true);
});
