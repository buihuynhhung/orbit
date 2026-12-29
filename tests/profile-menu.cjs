// Run the embedded pages and real IPC bridge with synthetic pointer events.
const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const read = file => require("node:fs").readFileSync(require.resolve("../src/ui/" + file), "utf8");

function element() {
  const events = {};
  return {
    style: { setProperty() {} }, dataset: {}, classList: { add() {}, remove() {}, toggle() {} },
    appendChild() {}, append(child) { child.parentElement = this; }, prepend() {},
    isConnected: true, remove() { this.isConnected = false; },
    replaceChildren() { this.textContent = ""; }, querySelector: element, querySelectorAll() { return []; },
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

function resultPage() {
  const nodes = {}, sent = [];
  let focus;
  const document = Object.assign(element(), {
    querySelector: element, createElement: () => Object.assign(element(), {
      append(...children) { this.children = children; }
    }),
    getElementById: id => nodes[id] ??= Object.assign(element(), { focus() { focus = id; } })
  });
  const window = { addEventListener() {}, ipc: { postMessage: raw => sent.push(JSON.parse(raw)) } };
  const page = vm.createContext({ window, document, requestAnimationFrame() {} });
  vm.runInContext(read("bridge.js"), page);
  vm.runInContext(read("result-popup/result.html").split("<script>")[1].split("</script>")[0], page);
  const show = (kind, invocation, extra = {}) => window.__emit("popup-state", { kind, invocation, action: "fix", ...extra });
  return { nodes, sent, document, window, show, focused: () => focus };
}

test("result streams, cancels and never exposes actions for errors or partials", () => {
  const { nodes, sent, window, show } = resultPage();
  show("loading", 1, { provider: "Local", to: "localhost" });
  assert.equal(nodes.cancel.hidden, false);
  assert.equal(nodes.copy.hidden, true);
  window.__emit("popup-partial", { invocation: 1, text: "unfinished" });
  assert.match(nodes.keys.textContent, /Streaming/);
  nodes.cancel.onclick();
  assert.deepEqual(sent, [{ ch: "popup-cancel", invocation: 1, a: [] }]);
  show("error", 2, { message: "offline", fix: "settings" });
  window.__emit("popup-partial", { invocation: 1, text: "late" });
  assert.equal(nodes.body.textContent, "offline");
  assert.equal(nodes.body.role, "alert");
  assert.equal(nodes.settings.hidden, false);
  assert.equal(nodes.followup.hidden, true);
  assert.equal(nodes.copy.hidden, true);
});

test("verified result previews inert text, refines in place and drops stale edits", () => {
  const { nodes, sent, window, show, focused } = resultPage();
  show("loading", 1);
  let preview;
  nodes.body.prepend = (...items) => { preview = items; };
  show("result", 2, { route: "Local · mock", text: "answer", canReplace: true, before: "<script>" });
  assert.equal(nodes.route.textContent, "Local · mock");
  assert.equal(preview[0].children[1].textContent, "<script>");
  assert.equal(preview[1].textContent, "After");
  assert.match(nodes.keys.textContent, /Ctrl\+Alt\+V/);
  assert.deepEqual(sent, []);
  nodes.followup.onclick();
  window.__emit("popup-edit", { invocation: 2, editing: true });
  assert.equal(focused(), "ask");
  nodes.shorter.onclick();
  assert.deepEqual(sent, [{ch:"popup-ask", invocation:2, a:[]},
    {ch:"popup-followup", invocation:2, a:["Make it shorter.", false]}]);
  show("loading", 3);
  window.__emit("popup-edit", { invocation: 2, editing: true });
  nodes.formal.onclick();
  assert.equal(sent.length, 2);
  show("result", 4, { action: "@ask", text: "latest" });
  window.__emit("popup-partial", { invocation: 3, text: "late" });
  assert.equal(nodes.body.textContent, "latest");
  assert.match(nodes.keys.textContent, /Copy only/);
  assert.equal(nodes.presets.hidden, true);
  window.__emit("popup-edit", { invocation: 4, editing: true });
  nodes.ask.value = "  polish  ";
  nodes.ask.fire("keydown", { key:"Enter", repeat:true });
  nodes.ask.fire("keydown", { key:"Enter", isComposing:true });
  nodes.ask.fire("keydown", { key:"Enter", ctrlKey:true });
  assert.deepEqual(sent.slice(2), [{ch:"popup-followup", invocation:4, a:["polish", true]}]);
});

test("full answer and refinement presets use the active card without a paste command", () => {
  const { nodes, sent, window, show } = resultPage();
  for (const [id, instruction, invocation] of [
    ["formal", "Use a more formal tone.", 10],
    ["simple", "Use simpler language.", 11]
  ]) {
    show("result", invocation, { text: "long answer ".repeat(500), canReplace: false });
    nodes.more.onclick();
    assert.equal(nodes.more.textContent, "Show less");
    window.__emit("popup-edit", { invocation, editing: true });
    nodes[id].onclick();
    assert.deepEqual(sent.splice(0), [
      { ch: "popup-expand", invocation, a: [true] },
      { ch: "popup-followup", invocation, a: [instruction, false] }
    ]);
  }
});

test("popup rejects stale streams and held confirmation keys while preserving copy", () => {
  const { nodes, sent, document, window, show, focused } = resultPage();
  show("loading", 1);
  show("loading", 2);
  window.__emit("popup-partial", { invocation: 2, text: "new" });
  window.__emit("popup-partial", { invocation: 1, text: "stale" });
  assert.equal(nodes.body.textContent, "new");
  show("result", 3, { text: "answer", canReplace: true });
  window.__emit("replace-blocked", { invocation: 2, reason: "old" });
  assert.match(nodes.keys.textContent, /Ctrl\+Alt\+V/);
  window.__emit("replace-blocked", { invocation: 3, reason: "selection changed" });
  assert.equal(nodes.keys.textContent, "selection changed");
  assert.equal(nodes.copy.hidden, false);
  assert.equal(nodes.body.textContent, "answer");
  show("confirm", 4, { confirmationId: 42 });
  window.__emit("popup-edit", { invocation: 3, editing: true });
  assert.equal(focused(), undefined);
  window.__emit("popup-edit", { invocation: 4, editing: true });
  assert.equal(focused(), "cancel");
  for (const key of ["Enter", " "]) {
    let prevented = false;
    document.fire("keydown", { key, repeat: true, preventDefault() { prevented = true; } });
    assert.equal(prevented, true);
  }
  assert.deepEqual(sent, []);
  nodes.send.onclick();
  nodes.send.onclick();
  assert.deepEqual(sent, [{ ch: "popup-send", invocation: 4, a: [42] }]);
  document.fire("keydown", { key: " ", target: nodes.send });
  show("review", 5, { id: 43, host: "test.invalid", input: "sample", files: [], history: [] });
  let prevented = false;
  document.fire("keyup", { key: " ", target: nodes.send, preventDefault() { prevented = true; } });
  assert.equal(prevented, true);
  window.__emit("review-clear", { invocation: 4 });
  assert.equal(typeof nodes.send.onclick, "function");
  document.fire("keydown", { key: "Enter", repeat: true, preventDefault() {} });
  assert.equal(sent.length, 1);
  nodes.send.onclick();
  nodes.send.onclick();
  assert.deepEqual(sent.slice(1), [{ ch: "popup-review", invocation: 5, a: [43, true, []] }]);
  window.__emit("review-clear", { invocation: 5 });
  assert.equal(nodes.send.onclick, null);
});

test("pointer gesture cannot confirm a replacement card or a reordered Ring item", () => {
  const document = element(), sent = [];
  const window = { ipc: { postMessage: raw => sent.push(JSON.parse(raw)) } };
  vm.runInNewContext(read("bridge.js"), { window, document });
  const actions = [{ id: "fix" }, { id: "explain" }];
  const down = () => document.fire("pointerdown", { button: 0 });
  const click = () => {
    let stopped = false;
    document.fire("click", { detail: 1, preventDefault() {}, stopImmediatePropagation() { stopped = true; } });
    return stopped;
  };
  window.__emit("menu-state", { invocation: 2, actions, reveal: true });
  down();
  window.__emit("menu-state", { invocation: 2, actions: actions.slice().reverse() });
  assert.equal(click(), true);
  down();
  assert.equal(click(), false);
  window.__emit("popup-state", { invocation: 3 });
  down();
  window.__emit("popup-state", { invocation: 4 });
  assert.equal(click(), true);
  window.__emit("badge-show", { invocation: 7 });
  window.orbit.badgeRun(true);
  window.orbit.badgeOpen();
  assert.deepEqual(sent, [{ ch: "badge-run", invocation: 7, a: [true] }]);
});

function menuPage(style, ui) {
  const nodes = {}, sent = [];
  const document = Object.assign(element(), {
    documentElement: element(), createElement: element, createElementNS: element,
    getElementById: id => nodes[id] ??= element()
  });
  const window = { __UI: ui, ipc: { postMessage: raw => sent.push(JSON.parse(raw)) } };
  const page = vm.createContext({ window, document, innerWidth: 640, innerHeight: 480 });
  const html = read("radial-menu/" + style + ".html");
  vm.runInContext(read("bridge.js"), page);
  vm.runInContext(html.split("<script>")[1].split("</script>")[0], page);
  const slots = () => vm.runInContext(style === "list" ? "rows" : "items", page);
  return { window, document, page, html, nodes, slots, sent };
}

test("manual submission carries only an explicit boolean option", () => {
  const { window, sent } = menuPage("menu");
  for (const flag of [undefined, false, true, "true"]) window.orbit.submitManual("fixture", flag);
  assert.deepEqual(sent.map(m => m.a), [["fixture"], ["fixture", false], ["fixture", true], ["fixture"]]);
});

test("Arc and Stack reserve the status row when the pointer is near the bottom", () => {
  const actions = ["fix", "explain", "translate", "rewrite", "@more"].map(id =>
    ({ id, label: id, subs: [{ id: "short", label: "Short" }] }));
  const place = (style, invocation, capture) => style.window.__emit("menu-state", {
    invocation, actions, capture, index: 4, reveal: true, origin: [320, 475], down: false
  });
  const arc = menuPage("arc");
  place(arc, 1, "Selection");
  assert.equal(vm.runInContext("geo.cy", arc.page), 480 - 44 - 86);
  place(arc, 2, "");
  assert.equal(vm.runInContext("geo.cy", arc.page), 480 - 86);
  const stack = menuPage("list");
  stack.page.innerHeight = 264;
  place(stack, 1, "Selection");
  assert.ok(parseFloat(stack.nodes.side.style.top) + 46 <= 264 - 44);
});

for (const style of ["menu", "list", "arc", "dock"]) {
  test(style + " Smart Ring scopes status, pointer interaction and page navigation", () => {
    const { window, document, html, nodes, slots, sent } = menuPage(style, {
      lang: "fr", patterns: [], exact: [["Ask","Demander"], ["More","Plus"], ["Back","Retour"],
        ["Write","Écrire"], ["Reading selection…","Lecture…"], ["Selection","Sélection"]]
    });
    const main = ["Ask", "Write", "Explain", "Fix", "More"];
    const show = (invocation, reveal, capture, labels = main, index = 0) => window.__emit("menu-state", {
      invocation, reveal, capture, index,
      actions: labels.map(label => ({ id: (["Explain", "Fix"].includes(label) ? "" : "@") + label.toLowerCase(), label, subs: [] }))
    });
    const click = i => (style === "menu" ? nodes.stage : slots()[i]).fire("click", {
      button: 0, target: { closest: () => null }, stopPropagation() {}, clientX: 124, clientY: 124
    });
    show(1, true, "Reading selection…");
    assert.match(html, /id="capture" role="status" aria-live="polite"/);
    assert.equal(nodes.capture.textContent, "Lecture…");
    assert.equal(nodes.capture.hidden, false);
    assert.equal(slots()[0]["aria-label"], "Demander (key 1)");
    assert.equal(slots()[1]["aria-label"], "Écrire (key 2)");
    assert.equal(slots()[4]["aria-label"], "Plus (key 5)");
    assert.equal(new Set([0,1,4].map(i => slots()[i].innerHTML)).size, 3);
    document.fire("pointermove", { clientX: 124, clientY: 124 });
    assert.deepEqual(sent, []);
    document.fire("pointermove", { clientX: 128, clientY: 124 });
    document.fire("pointerdown", { button: 0 });
    assert.deepEqual(sent.splice(0), [{ ch: "ring-touch", invocation: 1, a: [] }]);
    show(1, false, "Selection", main, 4);
    assert.equal(nodes.capture.textContent, "Sélection");
    assert.equal(slots()[4]["aria-current"], "true");
    const oldAction = slots()[0];
    click(4);
    assert.deepEqual(sent.splice(0), [{ ch: "ring-pick", invocation: 1, a: ["@more", null] }]);
    show(2, true, "Screen text", ["Back", "Fix"]);
    show(1, false, "No selection");
    window.__emit("ring-release", 1);
    oldAction.fire("click", { button: 0, stopPropagation() {} });
    assert.deepEqual(sent, []);
    assert.equal(nodes.capture.textContent, "Screen text");
    assert.equal(slots()[0]["aria-label"], "Retour (key 1)");
    document.fire("pointerdown", { button: 0 });
    click(0);
    assert.deepEqual(sent.splice(0), [{ ch: "ring-touch", invocation: 2, a: [] },
      { ch: "ring-pick", invocation: 2, a: ["@back", null] }]);
    show(3, true, "No selection");
    assert.equal(nodes.capture.textContent, "No selection");
    show(3, false, "Selection unavailable or protected");
    assert.equal(nodes.capture.textContent, "Selection unavailable or protected");
    show(4, true, "synthetic private text");
    assert.equal(nodes.capture.textContent, "");
    assert.equal(nodes.capture.hidden, true);
    show(5, true, "", ["Explain", "Fix"]);
    document.fire("pointerdown", { button: 0 });
    assert.deepEqual(sent, []);
  });

  test(style + " refreshes key hints and ignores a release from the previous profile", () => {
    const { window, document, page, nodes, slots, sent } = menuPage(style);
    let invocation = 1;
    const open = (...ids) => window.__emit("menu-state", {
      invocation: ++invocation,
      actions: ids.map(id => ({ id, label: id, subs: [] })), index: 0, reveal: true
    });
    const point = () => style === "menu"
      ? document.fire("pointermove", { clientX: 124, clientY: 34 })
      : slots()[0].fire("pointerenter");
    // Rendering and navigating a profile must not dispatch a website, app or shortcut.
    const local = ["web", "launch", "combo"].map(id => ({ id, label: id, subs: [] }));
    for (const index of [0, 1, 2]) {
      window.__emit("menu-state", { invocation, actions: local, index, reveal: index === 0 });
    }
    assert.deepEqual(sent, []);
    window.__emit("ring-release", invocation);
    assert.deepEqual(sent.splice(0), [{ ch: "ring-dismiss", invocation, a: [] }]);
    open("fix", "explain");
    point();
    open("explain", "fix");
    assert.equal(slots()[0]["aria-label"], "explain (key 1)");
    window.__emit("ring-release", invocation - 1);
    assert.deepEqual(sent, []);
    window.__emit("ring-release", invocation);
    assert.equal(sent.pop().ch, "ring-dismiss");
    open("explain", "fix");
    point();
    window.__emit("ring-release", invocation);
    assert.deepEqual(sent.pop(), { ch: "ring-pick", invocation, a: ["explain", null] });
    window.__emit("ring-release", invocation);
    assert.deepEqual(sent, []);
    open("explain", "fix");
    point();
    window.__emit("menu-state", { invocation, index: 0, reveal: false,
      actions: ["fix", "explain"].map(id => ({ id, label: id, subs: [] })) });
    window.__emit("ring-release", invocation);
    assert.deepEqual(sent.pop(), { ch: "ring-dismiss", invocation, a: [] });
    open("explain", "fix");
    const target = style === "menu" ? vm.runInContext("stage", page) : slots()[0];
    target.fire("click", {button:0,ctrlKey:true,clientX:124,clientY:34,target:{closest:()=>null},stopPropagation() {}});
    assert.deepEqual(sent.pop(), { ch: "ring-pick", invocation, a: ["explain", null, true] });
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
    window.__emit("menu-state", { invocation: ++invocation, actions, index: 0, reveal: true });
    window.__emit("menu-state", { invocation, actions, index: 1, sub: 0, reveal: false });
    window.orbit.ringPick(3);
    window.orbit.ringPick(1, 1);
    assert.deepEqual(sent, []);
    const child = vm.runInContext(style === "menu" ? "subEls[0]" : "subs.els[0]", page);
    assert.equal(child["aria-label"], "Short");
    if (style === "menu") {
      nodes.stage.fire("click", { button: 0, target: { closest: () => null }, clientX: 124, clientY: 264 });
    } else child.fire("click", { button: 0, stopPropagation() {} });
    assert.deepEqual(sent.pop(), { ch: "ring-pick", invocation, a: ["fix", "short"] });
  });
}
