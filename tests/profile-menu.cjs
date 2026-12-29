// Run the embedded pages and real IPC bridge with synthetic pointer events.
const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const read = file => require("node:fs").readFileSync(require.resolve("../src/ui/" + file), "utf8");

function element() {
  const events = {};
  return {
    style: { setProperty() {} }, dataset: {}, classList: { add() {}, remove() {}, toggle() {} },
    appendChild() {}, remove() {}, querySelector: element,
    setAttribute(key, value) { this[key] = value; },
    removeAttribute(key) { delete this[key]; },
    getBoundingClientRect: () => ({ left: 0, top: 0 }),
    addEventListener(key, fn) { (events[key] ??= []).push(fn); },
    fire(key, event) { for (const fn of events[key] || []) fn(event); }
  };
}

test("tray opt-in updates open Settings without saving stale fields", () => {
  const nodes = {}, $ = id => nodes[id] ??= element();
  const window = { ipc: { postMessage() { assert.fail("unexpected IPC"); } } };
  let saves = 0;
  const page = vm.createContext({ window, document: element(), $, hasCompanionPic: false, save() { saves++; } });
  vm.runInContext(read("bridge.js"), page);
  const html = read("settings/settings.html");
  vm.runInContext(html.slice(html.indexOf("  // Fork: the companion."), html.indexOf("  async function saveSharing")), page);
  $("companion").checked = false;
  window.__emit("companion-enabled", "true");
  assert.equal($("companion").checked, false);
  window.__emit("companion-enabled", true);
  assert.equal($("companion").checked, true);
  assert.equal($("companion")["aria-checked"], "true");
  assert.equal($("companionrow").style.display, "");
  assert.equal(saves, 0);
  $("companion").checked = false;
  $("companion").onchange();
  assert.equal($("companion")["aria-checked"], "false");
  assert.equal($("companionrow").style.display, "none");
  assert.equal(saves, 1);
});

for (const style of ["menu", "list", "arc", "dock"]) {
  test(style + " refreshes key hints and ignores a release from the previous profile", () => {
    const nodes = {}, sent = [];
    const document = Object.assign(element(), {
      documentElement: element(), createElement: element, createElementNS: element,
      getElementById: id => nodes[id] ??= element()
    });
    const window = { ipc: { postMessage: raw => sent.push(JSON.parse(raw)) } };
    const page = vm.createContext({ window, document, innerWidth: 640, innerHeight: 480 });
    vm.runInContext(read("bridge.js"), page);
    vm.runInContext(read("radial-menu/" + style + ".html").split("<script>")[1].split("</script>")[0], page);
    const open = (...ids) => window.__emit("menu-state", {
      actions: ids.map(id => ({ id, label: id, subs: [] })), index: 0, reveal: true
    });
    const slots = () => vm.runInContext(style === "list" ? "rows" : "items", page);
    const point = () => style === "menu"
      ? document.fire("pointermove", { clientX: 124, clientY: 34 })
      : slots()[0].fire("pointerenter");
    // Rendering and navigating a profile must not dispatch a website, app or shortcut.
    const local = ["web", "launch", "combo"].map(id => ({ id, label: id, subs: [] }));
    for (const index of [0, 1, 2]) {
      window.__emit("menu-state", { actions: local, index, reveal: index === 0 });
    }
    assert.deepEqual(sent, []);
    window.__emit("ring-release");
    assert.deepEqual(sent.splice(0), [{ ch: "ring-dismiss", a: [] }]);
    open("fix", "explain");
    point();
    open("explain", "fix");
    assert.equal(slots()[0]["aria-label"], "explain (key 1)");
    window.__emit("ring-release");
    assert.equal(sent.pop().ch, "ring-dismiss");
    point();
    window.__emit("ring-release");
    assert.deepEqual(sent.pop(), { ch: "ring-pick", a: [0, null] });
    const target = style === "menu" ? vm.runInContext("stage", page) : slots()[0];
    target.fire("click", {button:0,ctrlKey:true,clientX:124,clientY:34,target:{closest:()=>null},stopPropagation() {}});
    assert.deepEqual(sent.pop(), { ch: "ring-pick", a: [0, null, true] });
    const ids = Array.from({ length: 12 }, (_, i) => "custom" + i);
    open(...ids, "screenshot", "ocr");
    open(...ids.reverse(), "screenshot", "ocr");
    assert.equal(slots().length, 14);
    assert.equal(slots()[9]["aria-label"], ids[9]);
    assert.equal(slots()[13]["aria-label"], "ocr");
    const actions = [
      { id: "explain", label: "Explain", subs: [] },
      { id: "fix", label: "Fix", subs: [{ id: "short", label: "Short" }] }
    ];
    window.__emit("menu-state", { actions, index: 0, reveal: true });
    window.__emit("menu-state", { actions, index: 1, sub: 0, reveal: false });
    const child = vm.runInContext(style === "menu" ? "subEls[0]" : "subs.els[0]", page);
    assert.equal(child["aria-label"], "Short");
    if (style === "menu") {
      nodes.stage.fire("click", { button: 0, target: { closest: () => null }, clientX: 124, clientY: 264 });
    } else child.fire("click", { button: 0, stopPropagation() {} });
    assert.deepEqual(sent.pop(), { ch: "ring-pick", a: [1, 0] });
  });
}
