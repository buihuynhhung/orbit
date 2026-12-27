// Run with node --test tests/mcp-chat.cjs. No desktop or provider.
const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const read = file => require("node:fs").readFileSync(require.resolve("../src/ui/" + file), "utf8");
const noop = () => {};

function page() {
  const nodes = {}, sent = [], docListeners = {};
  const el = () => ({
    value: "", textContent: "", title: "", hidden: false, disabled: false,
    scrollTop: 0, selectionStart: 0, selectionEnd: 0, dataset: {},
    children: [], focused: 0,
    style: { removeProperty: noop, setProperty: noop },
    classList: {
      _set: new Set(),
      toggle(c, on) { if (on === undefined) { if (this._set.has(c)) this._set.delete(c); else this._set.add(c); } else if (on) this._set.add(c); else this._set.delete(c); },
      contains(c) { return this._set.has(c); },
    },
    attrs: {},
    setAttribute(k, v) { this.attrs[k] = v; },
    removeAttribute(k) { delete this.attrs[k]; },
    focus() { this.focused++; },
    setSelectionRange(s, e) { this.selectionStart = s; this.selectionEnd = e; },
    appendChild(c) { this.children.push(c); },
    replaceChildren(...list) { this.children = list; },
    querySelectorAll: () => [],
    remove: noop,
    addEventListener(name, cb) { this[name] = cb; },
  });
  const get = id => nodes[id] ??= el();
  get("picker").hidden = true;
  get("history-drawer").hidden = true;
  get("mcp-drawer").hidden = true;
  get("mcp-review").hidden = true;
  get("mcp-result").hidden = true;
  get("mcp-args").value = '{"text":"hello"}';
  const document = {
    getElementById: get,
    createElement: el,
    addEventListener(name, cb) { (docListeners[name] ??= []).push(cb); },
  };
  const window = { ipc: { postMessage(raw) { sent.push(JSON.parse(raw)); } } };
  const ctx = vm.createContext({ window, document, setTimeout: noop, clearTimeout: noop });
  vm.runInContext(read("bridge.js"), ctx);
  vm.runInContext(read("chat/chat.html").split("<script>")[1].split("</script>")[0], ctx);
  const keydown = ev => (docListeners.keydown || []).forEach(cb => cb({ preventDefault: noop, ...ev }));
  return { get, sent, window, keydown };
}

const stateFixture = {
  servers: [{
    id: "srv-a",
    name: "Notes",
    host: "127.0.0.1:9001",
    local: true,
    enabled: true,
    status: "connected",
    tools: [{
      name: "write_note",
      description: "Writes a synthetic note",
      readOnly: false,
      destructive: false,
      allowed: true,
    }],
  }],
};

test("MCP drawer previews mutating tool calls, denies on Esc, and never sends chat automatically", async () => {
  const f = page();
  const openP = f.get("mcp-btn").onclick();
  const statusReq = f.sent.find(m => m.ch === "mcp-chat-status");
  f.window.__resolve(statusReq.id, stateFixture);
  await openP;
  assert.equal(f.get("mcp-drawer").hidden, false);
  assert.equal(f.get("mcp-select").children.length, 1);

  const runP = f.get("mcp-run").onclick();
  f.get("mcp-run").onclick();
  assert.equal(f.sent.filter(m => m.ch === "mcp-call").length, 1);
  const callReq = f.sent.find(m => m.ch === "mcp-call");
  assert.deepEqual(callReq.a, ["srv-a", "write_note", { text: "hello" }]);
  f.window.__resolve(callReq.id, {
    ok: true,
    needsApproval: true,
    preview: {
      callId: 7,
      token: "mcp:tok",
      serverId: "srv-a",
      serverName: "Notes",
      host: "127.0.0.1:9001",
      local: true,
      toolName: "write_note",
      readOnly: false,
      destructive: false,
      mutating: true,
      arguments: '{"text":"hello"}',
    },
  });
  await runP;
  assert.equal(f.get("mcp-review").hidden, false);
  assert.ok(f.get("mcp-review-dest").textContent.includes("127.0.0.1:9001"));

  // First Esc denies the pending tool call without closing the drawer.
  f.keydown({ key: "Escape" });
  const decideReq = f.sent.find(m => m.ch === "mcp-call-decide");
  assert.deepEqual(decideReq.a, [7, "mcp:tok", false, "srv-a", "write_note", { text: "hello" }]);
  f.window.__resolve(decideReq.id, { ok: true, approved: false });
  await new Promise(setImmediate);
  assert.equal(f.get("mcp-review").hidden, true);
  assert.equal(f.get("mcp-drawer").hidden, false);
  assert.equal(f.sent.filter(m => m.ch === "chat-send").length, 0);

  // Second Esc closes the drawer.
  f.keydown({ key: "Escape" });
  assert.equal(f.get("mcp-drawer").hidden, true);
});

test("MCP timeout reports uncertain outcome and hides Insert button; normal result inserts without auto-send", async () => {
  const f = page();
  const openP = f.get("mcp-btn").onclick();
  f.window.__resolve(f.sent.find(m => m.ch === "mcp-chat-status").id, stateFixture);
  await openP;

  async function start(callId) {
    f.get("mcp-run").onclick();
    const req = f.sent.filter(m => m.ch === "mcp-call").at(-1);
    f.window.__resolve(req.id, { ok: true, needsApproval: false, callId });
    await new Promise(setImmediate);
  }
  await start(8);
  f.window.__emit("mcp-state", { ...stateFixture, activeCalls: [], pendingCalls: [] });
  assert.equal(f.get("mcp-cancel").hidden, true);
  assert.equal(f.get("mcp-run").disabled, false);
  await start(9);
  f.get("mcp-cancel").onclick();
  f.window.__emit("mcp-call-done", { ok: true, callId: 9, text: "late" });
  assert.notEqual(f.get("mcp-result-text").textContent, "late");
  await start(1);
  f.window.__emit("mcp-call-done", {
    ok: false,
    callId: 1,
    timeout: true,
    uncertain: true,
    error: "Request timed out. The server may have already applied this change.",
  });
  assert.equal(f.get("mcp-result").hidden, false);
  assert.equal(f.get("mcp-result-badge").textContent, "Uncertain outcome");
  assert.equal(f.get("mcp-insert").hidden, true);

  await start(2);
  f.window.__emit("mcp-call-done", {
    ok: true,
    callId: 2,
    uncertain: false,
    untrusted: true,
    text: "[External MCP tool output] synthetic",
  });
  assert.equal(f.get("mcp-result-badge").textContent, "Untrusted external data");
  assert.equal(f.get("mcp-insert").hidden, false);
  f.get("mcp-insert").onclick();
  assert.equal(f.get("input").value, "[External MCP tool output] synthetic");
  assert.equal(f.sent.filter(m => m.ch === "chat-send").length, 0);
});
