// Exercise the embedded copy handlers and bridge without accessing the system clipboard.
const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const read = file => require("node:fs").readFileSync(require.resolve("../src/ui/" + file), "utf8");

for (const chat of [true, false]) {
  const channel = chat ? "chat-copy" : "popup-copy";
  test(channel + " waits for the native result before showing success", async () => {
    const nodes = {}, sent = [];
    const $ = id => nodes[id] ??= {};
    const window = { ipc: { postMessage: raw => sent.push(JSON.parse(raw)) } };
    const copy = $("copy"), label = chat ? copy : $("copylabel");
    const page = vm.createContext({ window, document: { addEventListener() {} }, $, copy,
      text: "sample", setTimeout() {}, clearTimeout() {}, copyRequest: 0 });
    vm.runInContext(read("bridge.js"), page);
    if (!chat) window.__emit("popup-state", { invocation: 7 });
    const html = read(chat ? "chat/chat.html" : "result-popup/result.html");
    const start = html.indexOf(chat ? "copy.onclick =" : '$("copy").onclick =');
    assert.ok(start >= 0);
    vm.runInContext(html.slice(start, html.indexOf(chat ? "\n    };" : "\n  };", start)) + "\n};", page);
    for (const ok of [false, true]) {
      const pending = copy.onclick();
      assert.notEqual(label.textContent, "Copied");
      const msg = sent.shift();
      assert.equal(msg.ch, channel);
      if (!chat) assert.equal(msg.invocation, 7);
      assert.deepEqual(msg.a, chat ? ["sample"] : []);
      assert.ok(msg.id);
      window.__resolve(msg.id, ok);
      await pending;
      assert.equal(label.textContent, ok ? "Copied" : "Could not copy");
      if (!chat) assert.equal($("doneicon").hidden, !ok);
    }

    // A late success from an earlier click must not hide a newer failure.
    const first = copy.onclick();
    const second = copy.onclick();
    assert.equal(label.textContent, "Copy");
    window.__resolve(sent[1].id, false);
    await second;
    window.__resolve(sent[0].id, true);
    await first;
    assert.equal(label.textContent, "Could not copy");
    if (!chat) assert.equal($("doneicon").hidden, true);
  });
}
