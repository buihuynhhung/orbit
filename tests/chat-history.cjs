// CH-05: End-to-end UI tests for Conversation History & Temporary Chat using synthetic fixtures.
const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const read = file => require("node:fs").readFileSync(require.resolve("../src/ui/" + file), "utf8");
const noop = () => {};

function page({ confirmResult = true } = {}) {
  const nodes = {}, sent = [], docListeners = {};
  const el = () => {
    const node = {
      value: "", textContent: "", title: "", hidden: false, disabled: false, checked: false,
      scrollTop: 0, selectionStart: 0, selectionEnd: 0, dataset: {},
      children: [], focused: 0,
      style: { removeProperty: noop, setProperty: noop },
      classList: {
        _set: new Set(),
        add(c) { this._set.add(c); },
        remove(c) { this._set.delete(c); },
        toggle(c, on) {
          if (on === undefined) { if (this._set.has(c)) this._set.delete(c); else this._set.add(c); }
          else if (on) this._set.add(c);
          else this._set.delete(c);
        },
        contains(c) { return this._set.has(c); },
      },
      attrs: {},
      setAttribute(k, v) { this.attrs[k] = v; },
      removeAttribute(k) { delete this.attrs[k]; },
      focus() { this.focused++; },
      select: noop,
      setSelectionRange(s, e) { this.selectionStart = s; this.selectionEnd = e; },
      appendChild(c) { this.children.push(c); },
      append(...list) { this.children.push(...list); },
      replaceChildren(...list) { this.children = list; },
      querySelectorAll: () => [],
      remove: noop,
      addEventListener(name, cb) { this[name] = cb; },
    };
    return node;
  };
  const get = id => nodes[id] ??= el();
  get("picker").hidden = true;
  get("history-drawer").hidden = true;
  get("temp-banner").hidden = true;
  get("transfer-bar").hidden = true;
  const document = {
    getElementById: get,
    createElement: el,
    addEventListener(name, cb) { (docListeners[name] ??= []).push(cb); },
  };
  const window = { ipc: { postMessage(raw) { sent.push(JSON.parse(raw)); } } };
  const ctx = vm.createContext({
    window, document,
    confirm: () => confirmResult,
    setTimeout: noop,
    clearTimeout: noop,
  });
  vm.runInContext(read("bridge.js"), ctx);
  vm.runInContext(read("chat/chat.html").split("<script>")[1].split("</script>")[0], ctx);
  const send = text => { get("input").value = text; get("form").submit({ preventDefault: noop }); };
  const keydown = ev => (docListeners.keydown || []).forEach(cb => cb({ preventDefault: noop, stopPropagation: noop, ...ev }));
  const findButtons = (root, text) => {
    const out = [];
    const walk = (n) => {
      if (!n) return;
      if (n.textContent === text && typeof n.onclick === "function") out.push(n);
      for (const c of n.children || []) walk(c);
    };
    walk(root);
    return out;
  };
  const findInputs = (root) => {
    const out = [];
    const walk = (n) => {
      if (!n) return;
      if (n.attrs && n.attrs["aria-label"] === "Conversation name") out.push(n);
      for (const c of n.children || []) walk(c);
    };
    walk(root);
    return out;
  };
  return { get, sent, window, send, keydown, findButtons, findInputs, turns: () => sent.filter(m => m.ch === "chat-send") };
}

const localRoute = {
  provider: "Ollama (local)", host: "127.0.0.1:11434", port: 11434, local: true,
  model: "qwen3.5:4b", route: "local-a", isOverride: false, available: true,
  historyEnabled: true, temporary: false, conversationId: null,
};
const remoteRoute = {
  provider: "OpenAI", host: "api.openai.com", port: 443, local: false,
  model: "gpt-6-luna", route: "remote-b", isOverride: false, available: true,
  historyEnabled: true, temporary: false, conversationId: null,
};

test("CH-05: Temporary Chat shows banner, notifies Rust via chat-temp, and exits cleanly", () => {
  const f = page();
  f.window.__emit("chat-info", localRoute);
  assert.equal(f.get("temp-banner").hidden, true);
  assert.ok(f.get("privacy").textContent.includes("Saved locally on this PC"));

  f.get("temp-btn").onclick();
  assert.ok(f.sent.some(m => m.ch === "chat-temp"));

  f.window.__emit("chat-info", { ...localRoute, temporary: true });
  assert.equal(f.get("temp-banner").hidden, false);
  assert.equal(f.get("temp-btn").classList.contains("on"), true);
  assert.ok(f.get("privacy").textContent.includes("never saved"));

  f.get("temp-exit").onclick();
  assert.ok(f.sent.some(m => m.ch === "chat-new"));
  f.window.__emit("chat-info", localRoute);
  assert.equal(f.get("temp-banner").hidden, true);
});

test("CH-05: History drawer lists, searches, renames inline, pins, deletes, clears and closes on Esc-first", async () => {
  const f = page({ confirmResult: true });
  f.window.__emit("chat-info", localRoute);

  const items = [
    { id: "c1", title: "First chat", pinned: false, provider: "ollama", model: "qwen3.5:4b", host: "127.0.0.1:11434", preview: "hello" },
    { id: "c2", title: "Second chat", pinned: false, provider: "ollama", model: "qwen3.5:4b", host: "127.0.0.1:11434", preview: "world" },
  ];

  // Open drawer
  const openP = f.get("history-btn").onclick();
  const listReq = f.sent.findLast(m => m.ch === "chat-history-list");
  assert.ok(listReq);
  f.window.__resolve(listReq.id, { ok: true, enabled: true, items });
  await openP;
  assert.equal(f.get("history-drawer").hidden, false);
  assert.equal(f.get("hist-list").children.length, 2);

  // Search triggers chat-history-list with query
  f.get("hist-search").value = "First";
  f.get("hist-search").input();
  const searchReq = f.sent.findLast(m => m.ch === "chat-history-list");
  assert.equal(searchReq.a[0], "First");
  f.window.__resolve(searchReq.id, { ok: true, enabled: true, items: [items[0]] });
  await new Promise(setImmediate);
  assert.equal(f.get("hist-list").children.length, 1);

  // Inline rename
  const renameBtns = f.findButtons(f.get("hist-list"), "Rename");
  renameBtns[0].onclick();
  const nameInput = f.findInputs(f.get("hist-list"))[0];
  assert.ok(nameInput);
  nameInput.value = "Renamed chat";
  const saveBtns = f.findButtons(f.get("hist-list"), "Save");
  saveBtns[0].onclick();
  const renameReq = f.sent.findLast(m => m.ch === "chat-history-rename");
  assert.deepEqual(renameReq.a, ["c1", "Renamed chat"]);
  const renamedItems = [{ ...items[0], title: "Renamed chat" }, items[1]];
  f.window.__resolve(renameReq.id, { ok: true, items: renamedItems });
  await new Promise(setImmediate);

  // Pin
  const pinBtns = f.findButtons(f.get("hist-list"), "Pin");
  pinBtns[0].onclick();
  const pinReq = f.sent.findLast(m => m.ch === "chat-history-pin");
  assert.deepEqual(pinReq.a, ["c1", true]);
  f.window.__resolve(pinReq.id, { ok: true, items: [{ ...renamedItems[0], pinned: true }, items[1]] });
  await new Promise(setImmediate);

  // Delete one
  const delBtns = f.findButtons(f.get("hist-list"), "Delete");
  delBtns[0].onclick();
  const delReq = f.sent.findLast(m => m.ch === "chat-history-delete");
  assert.deepEqual(delReq.a, ["c1"]);
  f.window.__resolve(delReq.id, { ok: true, items: [items[1]] });
  await new Promise(setImmediate);
  assert.equal(f.get("hist-list").children.length, 1);

  // Clear all
  f.get("hist-clear").onclick();
  const clearReq = f.sent.findLast(m => m.ch === "chat-history-clear");
  assert.ok(clearReq);
  f.window.__resolve(clearReq.id, { ok: true, items: [] });
  await new Promise(setImmediate);
  assert.equal(f.get("hist-list").children.length, 0);

  // Esc closes drawer BEFORE closing Chat window
  f.keydown({ key: "Escape" });
  assert.equal(f.get("history-drawer").hidden, true);
  assert.equal(f.sent.filter(m => m.ch === "chat-close").length, 0);
  f.keydown({ key: "Escape" });
  assert.equal(f.sent.filter(m => m.ch === "chat-close").length, 1);
});

test("CH-05: Opening a saved chat sends zero requests and enforces transfer review on destination change", async () => {
  const f = page();
  f.window.__emit("chat-info", remoteRoute);

  const openP = f.get("history-btn").onclick();
  const listReq = f.sent.findLast(m => m.ch === "chat-history-list");
  f.window.__resolve(listReq.id, {
    ok: true, enabled: true,
    items: [{ id: "c1", title: "Local chat", pinned: false, provider: "ollama", model: "qwen3.5:4b", host: "127.0.0.1:11434", preview: "hi" }],
  });
  await openP;

  // Resume saved local chat while currently configured for remote OpenAI
  const resumeBtn = f.findButtons(f.get("hist-list"), "Resume")[0];
  resumeBtn.onclick();
  const openReq = f.sent.findLast(m => m.ch === "chat-history-open");
  assert.deepEqual(openReq.a, ["c1"]);
  f.window.__resolve(openReq.id, {
    ok: true,
    conversation: {
      id: "c1", title: "Local chat", pinned: false,
      origin: { provider: "ollama", host: "127.0.0.1:11434", port: 11434, local: true, model: "qwen3.5:4b", fingerprint: "ep:" + "a".repeat(64) },
      messages: [
        { role: "user", content: "local question" },
        { role: "assistant", content: "local answer" },
      ],
    },
    info: { ...remoteRoute, conversationId: "c1" },
    destinationChanged: true,
    localToRemote: true,
  });
  await new Promise(setImmediate);

  // Opening a saved chat must send zero chat requests
  assert.equal(f.turns().length, 0);
  // Transfer bar and local-to-remote warning must be active
  assert.equal(f.get("transfer-bar").hidden, false);
  assert.equal(f.get("transfer-warn").hidden, false);

  // Default send uses empty context (no prior turns sent)
  f.send("fresh prompt");
  assert.equal(f.turns().length, 1);
  assert.deepEqual(f.turns()[0].a[1], [{ role: "user", content: "fresh prompt" }]);
  assert.equal(f.turns()[0].a[4], "empty");

  // Cancel turn, now explicitly check include prior conversation -> forces review=true and transferMode="transfer"
  f.window.__emit("chat-stopped", { id: 1 });
  f.get("transfer-include").checked = true;
  f.send("with context");
  assert.equal(f.turns().length, 2);
  assert.equal(f.turns()[1].a[1].length, 3);
  assert.equal(f.turns()[1].a[3], true);
  assert.equal(f.turns()[1].a[4], "transfer");
});

test("CH-05: Resuming a saved chat on matching destination continues without transfer bar", async () => {
  const f = page();
  f.window.__emit("chat-info", localRoute);

  const openP = f.get("history-btn").onclick();
  const listReq = f.sent.findLast(m => m.ch === "chat-history-list");
  f.window.__resolve(listReq.id, {
    ok: true, enabled: true,
    items: [{ id: "c2", title: "Same host", pinned: false, provider: "ollama", model: "qwen3.5:4b", host: "127.0.0.1:11434", preview: "ok" }],
  });
  await openP;

  const resumeBtn = f.findButtons(f.get("hist-list"), "Resume")[0];
  resumeBtn.onclick();
  const openReq = f.sent.findLast(m => m.ch === "chat-history-open");
  f.window.__resolve(openReq.id, {
    ok: true,
    conversation: {
      id: "c2", title: "Same host", pinned: false,
      origin: { provider: "ollama", host: "127.0.0.1:11434", port: 11434, local: true, model: "qwen3.5:4b", fingerprint: "ep:" + "b".repeat(64) },
      messages: [
        { role: "user", content: "q1" },
        { role: "assistant", content: "a1" },
      ],
    },
    info: { ...localRoute, conversationId: "c2" },
    destinationChanged: false,
    localToRemote: false,
  });
  await new Promise(setImmediate);

  assert.equal(f.turns().length, 0);
  assert.equal(f.get("transfer-bar").hidden, true);
  f.send("q2");
  assert.equal(f.turns().length, 1);
  assert.equal(f.turns()[0].a[1].length, 3);
  assert.equal(f.turns()[0].a[4], undefined);
});

test("CH-05: Write failure notification preserves chat and busy state disables history controls", () => {
  const f = page();
  f.window.__emit("chat-info", localRoute);
  f.send("hello");
  assert.equal(f.get("history-btn").disabled, true);
  assert.equal(f.get("temp-btn").disabled, true);

  f.window.__emit("chat-done", { id: 1, text: "reply" });
  assert.equal(f.get("history-btn").disabled, false);
  assert.equal(f.get("temp-btn").disabled, false);

  f.window.__emit("chat-history-error", { message: "Could not save this conversation. Previously saved conversations were kept." });
  assert.equal(f.get("note").textContent, "Could not save this conversation. Previously saved conversations were kept.");
});

test("a late Resume cannot replace a new Temporary Chat", async () => {
  const f = page();
  f.window.__emit("chat-info", localRoute);
  const listed = f.get("history-btn").onclick();
  f.window.__resolve(f.sent.findLast(m => m.ch === "chat-history-list").id,
    {ok:true,enabled:true,items:[{id:"old",title:"Saved"}]});
  await listed;
  f.findButtons(f.get("hist-list"), "Resume")[0].onclick();
  const open = f.sent.findLast(m => m.ch === "chat-history-open");
  f.get("temp-btn").onclick();
  f.window.__emit("chat-info", {...localRoute,temporary:true});
  f.window.__resolve(open.id, {ok:true,info:localRoute,conversation:{messages:[
    {role:"user",content:"old"},{role:"assistant",content:"reply"}]}});
  await new Promise(setImmediate);
  assert.equal(f.get("temp-banner").hidden, false);
  f.send("fresh");
  assert.deepEqual(f.turns()[0].a[1], [{role:"user",content:"fresh"}]);
});

test("a worker route refresh must not hide the Temporary Chat notice", () => {
  const f = page();
  f.window.__emit("chat-info", {...localRoute,temporary:true});
  const {temporary, historyEnabled, conversationId, ...route} = remoteRoute;
  f.window.__emit("chat-info", route);
  assert.equal(f.get("temp-banner").hidden, false);
});

test("only one Resume can change the native conversation at a time", async () => {
  const f = page();
  f.window.__emit("chat-info", localRoute);
  const listed = f.get("history-btn").onclick();
  f.window.__resolve(f.sent.findLast(m => m.ch === "chat-history-list").id,
    {ok:true,enabled:true,items:[{id:"one",title:"One"},{id:"two",title:"Two"}]});
  await listed;
  const buttons = f.findButtons(f.get("hist-list"), "Resume");
  buttons[0].onclick();
  buttons[1].onclick();
  f.send("while opening");
  assert.equal(f.turns().length, 0);
  assert.equal(f.sent.filter(m => m.ch === "chat-history-open").length, 1);
  f.window.__resolve(f.sent.findLast(m => m.ch === "chat-history-open").id, {ok:false});
  await new Promise(setImmediate);
  buttons[1].onclick();
  assert.deepEqual(f.sent.findLast(m => m.ch === "chat-history-open").a, ["two"]);
});
