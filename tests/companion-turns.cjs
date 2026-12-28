// Run with node --test tests/companion-turns.cjs. No desktop or provider.
const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const bridge = require("node:fs").readFileSync(require.resolve("../src/ui/bridge.js"), "utf8");

function panel() {
  const sent = [], buttons = [], nodes = {};
  const noop = () => {};
  const element = () => ({
    children: [], dataset: {}, classList: { add: noop, remove: noop, toggle: noop },
    addEventListener(name, handler) { this[name] = handler; },
    appendChild: noop, after: noop, remove: noop, replaceChildren: noop, setAttribute: noop,
    querySelector: element, querySelectorAll: () => [],
  });
  const get = (id) => nodes[id] ??= element();
  let init;
  const document = {
    documentElement: { style: {} }, getElementById: get, createTextNode: element,
    addEventListener(name, cb) { if (name === "DOMContentLoaded") init ??= cb; },
    createElement(tag) {
      const el = element();
      if (tag === "button") buttons.push(el);
      return el;
    },
  };
  const window = { ipc: { postMessage: (s) => sent.push(JSON.parse(s)) } };
  vm.runInNewContext(bridge, { window, document, clearTimeout: noop, setTimeout: noop });
  init();
  const emit = window.__emit;
  const open = (app, session = 0) => emit("companion-set", { panel: true, target: { app }, session });
  open("A");
  function ask() {
    get("p-input").value = "question";
    get("p-form").submit({ preventDefault: noop });
  }
  return { sent, buttons, get, ask, emit, open };
}

test("Enter submits the current user request through the single Companion route", () => {
  const {get, sent, open, ask, emit} = panel();
  open("A", 8);
  ask();
  emit("companion-done", {id:9, text:"open Paint"});
  get("p-input").value = " mở Chrome rồi tìm thời tiết ";
  get("p-form").submit({preventDefault() {}});
  get("p-form").submit({preventDefault() {}});
  const turns = sent.filter(m => m.ch === "companion-ask");
  assert.equal(turns.length, 2);
  assert.equal(turns[1].a[1].at(-1).content, "mở Chrome rồi tìm thời tiết");
  assert.deepEqual(turns[1].a.slice(3), [8, false]);
  assert.ok(!bridge.includes("companion-act"));
});

test("a local app launch leaves no pending draft or chat turn", () => {
  const {get, sent, open, ask, emit} = panel();
  get("p-input").value = "mở notepad";
  get("p-form").submit({preventDefault() {}});
  emit("companion-stopped", {id:1, launched:true});
  emit("companion-set", {panel:false});
  open("A", 2);
  assert.equal(get("p-input").value, "");
  ask();
  assert.deepEqual(sent.filter(m => m.ch === "companion-ask").at(-1).a[1],
    [{role:"user",content:"question"}]);
});

test("a failed launch keeps the first draft and its explanation visible", () => {
  const {get, emit} = panel();
  get("p-input").value = "mở Example";
  get("p-form").submit({preventDefault() {}});
  emit("companion-error", {id:1, message:"Try the installed name."});
  assert.equal(get("p-input").value, "mở Example");
  assert.equal(get("p-log").hidden, false);
});

test("review cancellation returns the Companion draft without appending a turn", () => {
  const {get, sent, emit} = panel();
  get("p-input").value = " question ";
  get("p-preview").onclick();
  const first = sent.find(m => m.ch === "companion-ask");
  assert.equal(first.a[4], true);
  emit("companion-stopped", {id:first.a[0]});
  assert.equal(get("p-input").value, " question ");
  get("p-input").keydown({key:"Enter",ctrlKey:true,preventDefault() {}});
  const turns = sent.filter(m => m.ch === "companion-ask");
  assert.equal(turns.length, 2);
  assert.deepEqual(turns[1].a[1], [{role:"user",content:"question"}]);
  assert.equal(turns[1].a[4], true);
});

test("closing during a reply allows a fresh turn and discards the late answer", () => {
  const { sent, buttons, ask, emit, open } = panel();
  ask();
  emit("companion-set", { panel: false });
  open("B", 2);
  ask();
  emit("companion-done", { id: 1, text: "old", reply: true });
  assert.deepEqual(sent.filter(m => m.ch === "companion-ask").map(m => [m.a[0], m.a[3]]), [[1, 0], [3, 2]]);
  assert.equal(buttons.length, 0);
});

test("insertion requires a click carrying the reply id", () => {
  const { sent, buttons, ask, emit } = panel();
  ask();
  emit("companion-done", { id: 1, text: "reply", reply: true });
  assert.ok(!sent.some(m => m.ch === "companion-insert"));
  buttons[0].click();
  assert.deepEqual(sent.at(-1), { ch: "companion-insert", a: [1] });
});

test("Stop identifies the capturing turn and New invalidates completed actions", () => {
  const { get, sent, ask } = panel();
  ask();
  get("p-stop").click();
  assert.deepEqual(sent.at(-1), { ch: "companion-stop", a: [1] });
  get("p-new").click();
  assert.ok(sent.some(m => m.ch === "companion-new"));
});

test("Stop rejects a completion already queued before the cancellation acknowledgement", () => {
  const { buttons, get, ask, emit } = panel();
  ask();
  get("p-stop").click();
  emit("companion-done", { id: 1, text: "late", reply: true });
  assert.equal(buttons.length, 0);
});

test("command, link and highlight clicks refer to their originating answer", () => {
  for (const [field, value, channel] of [
    ["command", "dir", "companion-type-into"],
    ["link", "https://example.org", "companion-open-link"],
    ["point", "button", "companion-show-me"],
  ]) {
    const { sent, buttons, ask, emit } = panel();
    ask();
    emit("companion-done", { id: 1, text: "answer", [field]: value });
    buttons[0].click();
    assert.deepEqual(sent.at(-1), { ch: channel, a: [1] });
  }
});

test("a blocked destination change preserves all twelve panel messages", () => {
  const { sent, ask, emit, get } = panel();
  for (let id=1; id<=6; id++) {
    ask();
    emit("companion-done", { id, text: "answer " + id });
  }
  ask();
  emit("companion-error", { id:7, message:"Start a new chat or switch back to the previous destination." });
  get("p-cont").click();
  const list = sent.find(m => m.ch === "companion-continue").a[0];
  assert.equal(list.length, 12);
  assert.equal(list[1].content, "answer 1");
});

const voicePreview = { session: 0, token: "1", state: "preview", recognition: "Local", chat: "localhost", playback: "System" };

test("voice preview needs all destinations and each session requires an explicit choice", () => {
  const { get, emit, sent } = panel();
  const actions = () => sent.filter(m => m.ch === "companion-voice").map(m => m.a);
  assert.deepEqual(actions(), []);
  get("p-voice").click();
  assert.deepEqual(actions(), [["preview", 0, ""]]);
  emit("companion-voice", { ...voicePreview, playback: "" });
  get("v-continuous").click();
  assert.equal(actions().length, 1);
  get("v-end").click();
  for (const [token, mode] of [["2", "continuous"], ["3", "single"]]) {
    get("p-voice").click();
    emit("companion-voice", { ...voicePreview, token });
    assert.equal(get("v-chat").textContent, "localhost");
    assert.equal(get("v-start").hidden, false);
    get("v-" + mode).click();
    get("v-" + mode).click();
    assert.deepEqual(actions().slice(-2), [["preview", 0, ""], [mode, 0, token]]);
    emit("companion-voice", { session: 0, token, state: "idle" });
    assert.equal(get("v-start").hidden, true);
    get("v-end").click();
  }
});

test("voice controls follow the active token, suppress typed actions and discard speech on close", () => {
  const { get, ask, emit, sent, open, buttons } = panel();
  const update = (state, extra) => emit("companion-voice", { session: 0, token: "1", state, ...extra });
  get("p-voice").click();
  emit("companion-voice", voicePreview);
  get("v-continuous").click();
  update("listening");
  assert.equal(get("v-status").textContent, "Listening");
  assert.equal(get("v-interrupt").hidden, true);
  get("v-mute").click();
  assert.deepEqual(sent.at(-1).a, ["mute", 0, "1"]);
  update("muted");
  get("v-mute").click();
  assert.deepEqual(sent.at(-1).a, ["unmute", 0, "1"]);
  update("processing", { question: "synthetic speech" });
  update("speaking", { answer: "<b>text</b>", token: "old" });
  assert.equal(get("v-status").textContent, "Thinking");
  update("speaking", { answer: "<b>text</b>" });
  assert.equal(get("v-answer").textContent, "<b>text</b>");
  assert.equal(buttons.length, 0);
  ask();
  assert.ok(!sent.some(m => m.ch === "companion-ask"));
  get("v-interrupt").click();
  assert.deepEqual(sent.at(-1).a, ["interrupt", 0, "1"]);
  get("v-end").click();
  assert.deepEqual(sent.filter(m => m.ch === "companion-voice").at(-1).a, ["end", 0, "1"]);
  emit("companion-set", { panel: false });
  open("B", 2);
  update("speaking", { answer: "late" });
  assert.equal(get("v-answer").textContent, "");
  assert.equal(get("v-question").textContent, "");
  assert.equal(get("v-controls").hidden, true);
  ask();
  assert.deepEqual(sent.at(-1).a[1], [{ role: "user", content: "question" }]);
});

test("voice cancellation waits for the host and reopening requires a fresh preview", () => {
  const { get, emit, open, sent } = panel();
  const update = (state, extra) => emit("companion-voice", { ...voicePreview, state, ...extra });
  get("p-voice").click();
  update("preview");
  get("v-end").click();
  get("v-single").click();
  assert.deepEqual(sent.at(-1).a, ["end", 0, "1"]);
  update("idle");
  assert.equal(get("p-voice").hidden, false);
  get("p-voice").click();
  update("preview", { token: "2" });
  get("v-single").click();
  update("listening", { token: "2" });
  get("v-end").click();
  assert.equal(get("v-status").textContent, "Listening");
  update("idle", { token: "2" });
  assert.equal(get("v-controls").hidden, true);
  get("p-voice").click();
  update("preview", { token: "3" });
  get("v-continuous").click();
  update("processing", { token: "3", question: "example" });
  emit("companion-set", { panel: false });
  open("B", 5);
  update("speaking", { token: "3", answer: "late" });
  assert.equal(get("v-question").textContent, "");
  assert.equal(get("v-answer").textContent, "");
  assert.equal(get("p-voice").hidden, false);
  assert.equal(get("v-controls").hidden, true);
  assert.equal(sent.filter(m => m.ch === "companion-voice").length, 7);
});
