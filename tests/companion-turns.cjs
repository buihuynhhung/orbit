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
