// Run the embedded Chat and IPC bridge with synthetic conversations only.
const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const read = file => require("node:fs").readFileSync(require.resolve("../src/ui/" + file), "utf8");
const noop = () => {};
function page() {
  const nodes = {}, sent = [];
  const el = () => ({
    value: "", style: { removeProperty: noop, setProperty: noop },
    classList: { add: noop, remove: noop, toggle: noop }, setAttribute: noop, removeAttribute: noop,
    focus: noop, appendChild: noop, replaceChildren: noop, querySelectorAll: () => [], remove: noop,
    addEventListener(name, cb) { this[name] = cb; },
  });
  const get = id => nodes[id] ??= el();
  const document = { getElementById: get, createElement: el, addEventListener: noop };
  const window = { ipc: { postMessage(raw) { sent.push(JSON.parse(raw)); } } };
  const ctx = vm.createContext({ window, document, setTimeout: noop, clearTimeout: noop });
  vm.runInContext(read("bridge.js"), ctx);
  vm.runInContext(read("chat/chat.html").split("<script>")[1].split("</script>")[0], ctx);
  const send = text => { get("input").value = text; get("form").submit({ preventDefault: noop }); };
  return { get, sent, window, send, turns: () => sent.filter(m => m.ch === "chat-send") };
}
const a = {provider:"Custom", host:"127.0.0.1:9011", model:"sample", route:"a"};
const b = {...a, host:"127.0.0.1:9012", route:"b"};
test("cancelling a preview restores the exact draft and image without retrying", () => {
  const f = page();
  f.window.__emit("chat-info", a);
  const image = {kind:"image",name:"screen.png",mime:"image/png",data:"QUJD"};
  f.window.__emit("chat-attach", image);
  f.get("input").value = "  draft  ";
  f.get("preview").onclick();
  assert.equal(f.turns()[0].a[3], true);
  f.window.__emit("chat-stopped", {id:1});
  assert.equal(f.turns().length, 1);
  assert.equal(f.get("input").value, "  draft  ");
  f.get("input").keydown({key:"Enter",ctrlKey:true,preventDefault:noop});
  assert.deepEqual(f.turns()[1].a[1], [{role:"user",content:"draft",attachments:[image]}]);
  assert.equal(f.turns()[1].a[3], true);
});
test("an open chat refreshes the destination and ignores an older startup reply", async () => {
  const f = page();
  f.window.__emit("chat-info", b);
  f.window.__resolve(f.sent.find(m => m.ch === "chat-info").id, a);
  await new Promise(setImmediate);
  assert.ok(f.get("who").textContent.includes(b.host));
  f.send("hello");
  assert.deepEqual(f.turns()[0].a[2], b);
});
test("a provider change keeps the conversation and draft until New chat or switching back", async () => {
  const f = page();
  f.window.__resolve(f.sent.find(m => m.ch === "chat-info").id, a);
  await new Promise(setImmediate);
  f.send("first");
  f.window.__emit("chat-done", {id:1, text:"answer"});
  f.window.__emit("chat-info", b);
  f.send("draft");
  assert.equal(f.turns().length, 1);
  assert.equal(f.get("input").value, "draft");
  f.window.__emit("chat-info", a);
  f.send("again");
  assert.deepEqual(f.turns()[1].a[1].map(m => m.content), ["first","answer","again"]);
  f.window.__emit("chat-done", {id:2,text:"ok"});
  f.window.__emit("chat-info", b);
  f.get("new").onclick();
  f.send("fresh");
  assert.deepEqual(f.turns()[2].a[1].map(m => m.content), ["fresh"]);
});

test("Continue in chat preserves the panel destination even after a switch", () => {
  const f = page();
  f.window.__emit("chat-info", b);
  const messages = [{role:"user",content:"old"},{role:"assistant",content:"answer"}];
  f.window.__emit("chat-load", {route:a.route,messages});
  f.send("follow up");
  assert.equal(f.turns().length, 0);
  f.window.__emit("chat-info", a);
  f.send("follow up");
  assert.deepEqual(f.turns()[0].a[1].slice(0,2), messages);
});

test("a stale Send restores the draft and never retries automatically", () => {
  const f = page();
  f.window.__emit("chat-info", a);
  f.send("unsent");
  f.window.__emit("chat-info", b);
  f.window.__emit("chat-error", {id:1, message:"The destination changed. Check the chat header and send again."});
  assert.equal(f.turns().length, 1);
  assert.equal(f.get("input").value, "unsent");
  f.send("unsent");
  assert.deepEqual(f.turns()[1].a[2], b);
  f.window.__emit("chat-done", {id:2,text:"ok"});
  const changed = {...b, model:"another"};
  f.window.__emit("chat-info", changed);
  f.send("next");
  assert.deepEqual(f.turns()[2].a[2], changed);
  assert.equal(f.turns()[2].a[1].length, 3);
});
