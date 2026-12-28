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
  get("mcp-btn").setAttribute("aria-pressed","false");
  get("picker").hidden = true;
  get("history-drawer").hidden = true;
  get("mcp-drawer").hidden = true;
  get("mcp-review").hidden = true;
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

async function toggle(f, state) {
  const pending = f.get("mcp-btn").onclick();
  const req = f.sent.filter(m => m.ch === "mcp-chat-status").at(-1);
  f.window.__resolve(req.id, state);
  await pending;
}
test("MCP toggles directly without opening setup or executing tools", async () => {
  const f = page();
  f.window.__emit("chat-info",{route:"local",model:"test"});
  await toggle(f, stateFixture);
  assert.equal(f.get("mcp-btn").attrs["aria-pressed"], "true");
  assert.equal(f.get("mcp-drawer").hidden, true);
  assert.equal(f.sent.some(m=>["mcp-call","chat-send"].includes(m.ch)),false);
  f.get("mcp-btn").onclick();
  assert.equal(f.get("mcp-btn").attrs["aria-pressed"], "false");
  assert.equal(f.sent.filter(m=>m.ch==="mcp-chat-status").length,1);
});
test("MCP stays off without an allowed server and ignores late activation after reset", async () => {
  const f = page();
  f.window.__emit("chat-info",{route:"local",model:"test"});
  await toggle(f, {servers:[]});
  assert.equal(f.get("mcp-btn").attrs["aria-pressed"], "false");
  const pending=f.get("mcp-btn").onclick();
  const req=f.sent.filter(m=>m.ch==="mcp-chat-status").at(-1);
  f.get("new").onclick();
  f.window.__resolve(req.id,stateFixture);
  await pending;
  assert.equal(f.get("mcp-btn").attrs["aria-pressed"],"false");
});
