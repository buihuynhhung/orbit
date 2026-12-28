// Run the embedded Chat and IPC bridge with synthetic conversations only.
const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const read = file => require("node:fs").readFileSync(require.resolve("../src/ui/" + file), "utf8");
const noop = () => {};
function page() {
  const nodes = {}, sent = [], docListeners = {};
  const el = () => {
    const node = {
      value: "", textContent: "", title: "", hidden: false, disabled: false,
      scrollTop: 0, selectionStart: 0, selectionEnd: 0, dataset: {},
      children: [], focused: 0,
      style: { removeProperty: noop, setProperty: noop },
      classList: {
        _set: new Set(),
        add(c) { this._set.add(c); },
        remove(c) { this._set.delete(c); },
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
    };
    return node;
  };
  const get = id => nodes[id] ??= el();
  get("mcp-drawer").hidden = true;
  get("mcp-turn").hidden = true;
  get("picker").hidden = true;
  const document = {
    getElementById: get,
    createElement: el,
    addEventListener(name, cb) { (docListeners[name] ??= []).push(cb); },
  };
  const window = { ipc: { postMessage(raw) { sent.push(JSON.parse(raw)); } } };
  const ctx = vm.createContext({ window, document, setTimeout: noop, clearTimeout: noop });
  vm.runInContext(read("bridge.js"), ctx);
  vm.runInContext(read("chat/chat.html").split("<script>")[1].split("</script>")[0], ctx);
  const send = text => { get("input").value = text; get("form").submit({ preventDefault: noop }); };
  const keydown = ev => (docListeners.keydown || []).forEach(cb => cb({ preventDefault: noop, ...ev }));
  return { get, sent, window, send, keydown, turns: () => sent.filter(m => m.ch === "chat-send") };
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
  assert.equal(f.sent.some(m => m.ch === "chat-new"), false);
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

const catalogFixture = {
  defaultProviderId: "p:ollama",
  defaultModel: "qwen3.5:4b",
  providers: [
    {
      id: "p:ollama",
      label: "Ollama (local)",
      host: "127.0.0.1:11434",
      port: 11434,
      local: true,
      available: true,
      status: "local",
      reason: null,
      fix: null,
      supportsRefresh: true,
      manualModel: true,
      defaultModel: "qwen3.5:4b",
      models: ["qwen3.5:4b", "llama3.2:latest"],
      refreshed: true,
    },
    {
      id: "p:openai",
      label: "OpenAI",
      host: "api.openai.com",
      port: 443,
      local: false,
      available: true,
      status: "ready",
      reason: null,
      fix: null,
      supportsRefresh: false,
      manualModel: true,
      defaultModel: "gpt-6-luna",
      models: ["gpt-6-luna"],
      refreshed: false,
    },
    {
      id: "p:anthropic",
      label: "Anthropic",
      host: "api.anthropic.com",
      port: 443,
      local: false,
      available: false,
      status: "missing_key",
      reason: "Add an API key in Settings, AI provider.",
      fix: "settings",
      supportsRefresh: false,
      manualModel: false,
      defaultModel: "claude-haiku-5-5",
      models: ["claude-haiku-5-5"],
      refreshed: false,
    },
  ],
};

async function changeRoute(f, info, index = 1) {
  f.get("model-btn").onclick();
  f.window.__resolve(f.sent.findLast(m => m.ch === "chat-models").id, catalogFixture);
  await new Promise(setImmediate);
  f.get("picker-providers").children[index].onclick();
  f.get("picker-apply").onclick();
  const request = f.sent.findLast(m => m.ch === "chat-select");
  f.window.__emit("chat-info", info);
  f.window.__resolve(request.id, {ok:true, info});
  await new Promise(setImmediate);
}

const held = {kind:"image",name:"held.png",mime:"image/png",data:"iVBORw0KGgo="};
for (const prior of [false, true]) {
  test(`held files stay with their destination after two sends (prior turns: ${prior})`, async () => {
    const f = page();
    f.window.__emit("chat-info", a);
    if (prior) {
      f.send("A");
      f.window.__emit("chat-done", {id:1,text:"from A"});
    }
    f.window.__emit("chat-attach", held);
    await changeRoute(f, b);
    f.send("B");
    assert.deepEqual(f.turns().at(-1).a[1], [{role:"user",content:"B"}]);
    f.window.__emit("chat-done", {id:f.turns().length,text:"from B"});
    f.send("more");
    assert.deepEqual(f.turns().at(-1).a[1].map(m => m.attachments), [undefined,undefined,undefined]);
    f.window.__emit("chat-done", {id:f.turns().length,text:"more B"});
    await changeRoute(f, a, 0);
    assert.equal(f.get("files").children.length, 1);
    f.get("transfer-include").checked = true;
    f.send("return");
    assert.deepEqual(f.turns().at(-1).a[1].at(-1).attachments, [held]);
    assert.equal(f.turns().at(-1).a[3], true);
  });
}

test("a file selected before the first turn can cross only after review", async () => {
  const f = page();
  f.window.__emit("chat-info", a);
  f.window.__emit("chat-attach", held);
  await changeRoute(f, b);
  assert.equal(f.get("transfer-bar").hidden, false);
  f.get("transfer-include").checked = true;
  f.send("transfer");
  assert.deepEqual(f.turns()[0].a.slice(3), [true, "transfer"]);
  assert.deepEqual(f.turns()[0].a[1][0].attachments, [held]);
});

test("a reply stays on the accepted route during a Settings change", () => {
  const f = page();
  f.window.__emit("chat-info", a);
  f.send("first");
  f.window.__emit("chat-info", b);
  f.window.__emit("chat-done", {id:1,text:"reply"});
  f.window.__emit("chat-info", a);
  f.send("again");
  assert.deepEqual(f.turns()[1].a[1].map(m=>m.content), ["first","reply","again"]);
});

test("stopping midway through a transfer restores the original draft and switch", async () => {
  const f = page();
  f.window.__emit("chat-info", a);
  f.send("A");
  f.window.__emit("chat-done", {id:1,text:"reply"});
  await changeRoute(f, b);
  f.send("draft");
  f.window.__emit("chat-delta", {id:2,text:"partial"});
  f.window.__emit("chat-stopped", {id:2});
  assert.equal(f.get("input").value, "draft");
  assert.equal(f.get("transfer-bar").hidden, false);
  f.send("retry");
  assert.deepEqual(f.turns().at(-1).a[1], [{role:"user",content:"retry"}]);
});

test("a reviewed attachment is never replayed from the unfiltered draft", async () => {
  const f = page();
  f.window.__emit("chat-info", a);
  f.send("A");
  f.window.__emit("chat-done", {id:1,text:"reply"});
  f.window.__emit("chat-attach", held);
  await changeRoute(f, b);
  f.get("transfer-include").checked = true;
  f.send("transfer");
  f.window.__emit("chat-done", {id:2,text:"B"});
  f.send("again");
  assert.ok(f.turns()[1].a[1].at(-1).attachments);
  assert.equal(f.turns()[2].a[1].some(m => m.attachments), false);
});

for (const stopped of [false, true]) {
  test(`files omitted at review stay out of follow-ups (stopped: ${stopped})`, () => {
    const f = page();
    f.window.__emit("chat-info", a);
    f.window.__emit("chat-attach", held);
    f.send("first");
    f.window.__emit("chat-review", {active:true});
    f.window.__emit("chat-review", {active:false});
    if (stopped) {
      f.window.__emit("chat-delta", {id:1,text:"partial"});
      f.window.__emit("chat-stopped", {id:1});
    } else {
      f.window.__emit("chat-done", {id:1,text:"done",attachmentsOmitted:true});
    }
    f.send("more");
    assert.equal(f.turns()[1].a[1][0].content, "first");
    assert.equal(f.turns()[1].a[1][0].attachments, undefined);
  });
}

test("a stopped partial reply never follows a destination switch", async () => {
  const f = page();
  f.window.__emit("chat-info", a);
  f.send("A");
  f.window.__emit("chat-delta", {id:1,text:"partial A"});
  f.window.__emit("chat-stopped", {id:1});
  await changeRoute(f, b);
  f.send("B");
  f.window.__emit("chat-done", {id:2,text:"from B"});
  f.send("again");
  assert.deepEqual(f.turns()[2].a[1].map(m=>m.content), ["B","from B","again"]);
});

test("the save notice reflects this session even when global history is enabled", () => {
  const f = page();
  f.window.__emit("chat-info", {...a, historyEnabled:true, saving:false});
  assert.match(f.get("privacy").textContent, /does not save/);
  f.window.__emit("chat-info", {...a, historyEnabled:true, saving:true});
  assert.match(f.get("privacy").textContent, /Saved locally/);
});

test("MS-03: picker selects two models, distinguishes override from default, and agrees with privacy notice", async () => {
  const f = page();
  const baseInfo = {
    provider: "Ollama (local)", host: "127.0.0.1:11434", port: 11434, local: true,
    model: "qwen3.5:4b", route: "ollama-1", isOverride: false, available: true,
  };
  f.window.__emit("chat-info", baseInfo);
  assert.equal(f.get("model-badge").textContent, "Default");
  assert.ok(f.get("who").textContent.includes("Local"));
  assert.ok(f.get("privacy").textContent.includes("127.0.0.1:11434"));

  // Open picker, choose another Ollama model via chip + Apply.
  f.get("model-btn").onclick();
  const catReq = f.sent.find(m => m.ch === "chat-models");
  f.window.__resolve(catReq.id, catalogFixture);
  await new Promise(setImmediate);
  assert.equal(f.get("picker").hidden, false);
  assert.equal(f.turns().length, 0);

  // Keyboard navigation to OpenAI, then Apply.
  f.get("picker-providers").children[0].onkeydown({ key: "ArrowDown", preventDefault: noop });
  assert.equal(f.get("picker-model").value, "gpt-6-luna");
  f.get("picker-apply").onclick();
  const selReq = f.sent.find(m => m.ch === "chat-select");
  assert.deepEqual(selReq.a, ["p:openai", "gpt-6-luna"]);
  const overrideInfo = {
    provider: "OpenAI", host: "api.openai.com", port: 443, local: false,
    model: "gpt-6-luna", route: "openai-1", isOverride: true, available: true,
  };
  f.window.__resolve(selReq.id, { ok: true, info: overrideInfo });
  await new Promise(setImmediate);
  assert.equal(f.get("picker").hidden, true);
  assert.equal(f.get("model-badge").textContent, "Custom choice");
  assert.ok(f.get("who").textContent.includes("api.openai.com:443"));
  assert.ok(f.get("who").textContent.includes("Remote"));
  assert.ok(f.get("privacy").textContent.includes("api.openai.com:443"));

  // Return to global default via Use default button.
  f.get("model-btn").onclick();
  const catReq2 = f.sent.filter(m => m.ch === "chat-models")[1];
  f.window.__resolve(catReq2.id, catalogFixture);
  await new Promise(setImmediate);
  assert.equal(f.get("picker-default").hidden, false);
  f.get("picker-default").onclick();
  const defReq = f.sent.find(m => m.ch === "chat-select-default");
  f.window.__resolve(defReq.id, { ok: true, info: baseInfo });
  await new Promise(setImmediate);
  assert.equal(f.get("model-badge").textContent, "Default");
  assert.equal(f.turns().length, 0);
});

test("MS-03: Esc closes picker before chat window and preserves draft, attachments, scroll, selection and focus", async () => {
  const f = page();
  f.window.__emit("chat-info", {
    provider: "Ollama (local)", host: "127.0.0.1:11434", port: 11434, local: true,
    model: "qwen3.5:4b", route: "ollama-1", isOverride: false, available: true,
  });
  f.window.__emit("chat-attach", { kind: "image", name: "screen.png", mime: "image/png", data: "QUJD" });
  f.get("input").value = "keep my draft";
  f.get("input").selectionStart = 5;
  f.get("input").selectionEnd = 7;
  f.get("log").scrollTop = 140;

  f.get("model-btn").onclick();
  f.window.__resolve(f.sent.find(m => m.ch === "chat-models").id, catalogFixture);
  await new Promise(setImmediate);
  assert.equal(f.get("picker").hidden, false);

  const focusedBefore = f.get("input").focused;
  // First Esc closes picker only, not the Chat window.
  f.keydown({ key: "Escape" });
  assert.equal(f.get("picker").hidden, true);
  assert.equal(f.sent.filter(m => m.ch === "chat-close").length, 0);
  assert.equal(f.turns().length, 0);
  assert.equal(f.get("input").value, "keep my draft");
  assert.equal(f.get("input").selectionStart, 5);
  assert.equal(f.get("input").selectionEnd, 7);
  assert.equal(f.get("log").scrollTop, 140);
  assert.equal(f.get("input").focused, focusedBefore + 1);

  // Second Esc closes the Chat window.
  f.keydown({ key: "Escape" });
  assert.equal(f.sent.filter(m => m.ch === "chat-close").length, 1);
});

for (const event of ["chat-done", "chat-stopped", "chat-error"]) {
  test(event + " releases first-destination review controls even if the close event is late", () => {
    const f = page();
    f.window.__emit("chat-info", a);
    f.send("first");
    f.window.__emit("chat-review", {active:true});
    assert.equal(f.get("model-btn").disabled, true);
    f.window.__emit(event, {id:1, text:"done", message:"failed"});
    for (const id of ["model-btn", "history-btn", "temp-btn"]) assert.equal(f.get(id).disabled, false);
  });
}

test("MS-03: switching is disabled during streaming, dictation and pending review, while Stop stays available", () => {
  const f = page();
  f.window.__emit("chat-info", {
    provider: "Ollama (local)", host: "127.0.0.1:11434", port: 11434, local: true,
    model: "qwen3.5:4b", route: "ollama-1", isOverride: false, available: true,
  });
  assert.equal(f.get("model-btn").disabled, false);

  // Streaming disables model switch; Stop remains visible.
  f.send("hello");
  assert.equal(f.get("model-btn").disabled, true);
  assert.equal(f.get("stop").hidden, false);
  f.window.__emit("chat-stopped", { id: 1 });
  assert.equal(f.get("model-btn").disabled, false);

  // Pending review disables model switch.
  f.window.__emit("chat-review", { active: true });
  assert.equal(f.get("model-btn").disabled, true);
  f.window.__emit("chat-review", { active: false });
  assert.equal(f.get("model-btn").disabled, false);

  // Dictation disables model switch.
  f.get("mic").onclick();
  assert.equal(f.get("model-btn").disabled, true);
  f.window.__emit("chat-dictation", { id: 1, kind: "cancelled" });
  assert.equal(f.get("model-btn").disabled, false);
});

test("MS-03: missing credentials explain why without replacing choice, stale refresh is ignored, and New chat notifies Rust", async () => {
  const f = page();
  const longModel = "organization/very-long-experimental-model-name-2026-12-24-v99-preview";
  f.window.__emit("chat-info", {
    provider: "Ollama (local)", host: "127.0.0.1:11434", port: 11434, local: true,
    model: longModel, route: "ollama-1", isOverride: true, available: true,
  });
  assert.equal(f.get("model-label").textContent, longModel);

  // Open picker and inspect unavailable Anthropic (missing key).
  f.get("model-btn").onclick();
  f.window.__resolve(f.sent.find(m => m.ch === "chat-models").id, catalogFixture);
  await new Promise(setImmediate);
  f.get("picker-providers").children[2].onclick();
  assert.equal(f.get("picker-apply").disabled, true);
  assert.equal(f.get("picker-settings").hidden, false);
  assert.ok(f.get("picker-status").textContent.includes("API key"));
  // Current choice stays untouched.
  assert.equal(f.get("model-label").textContent, longModel);

  // Stale refresh response after closing picker is ignored.
  f.get("picker-providers").children[0].onclick();
  f.get("picker-refresh").onclick();
  const refReq = f.sent.find(m => m.ch === "chat-models-refresh");
  f.get("picker-cancel").onclick();
  f.window.__resolve(refReq.id, { ok: true, models: ["late-model"] });
  await new Promise(setImmediate);
  assert.equal(f.get("picker").hidden, true);

  // New chat notifies Rust via chat-new.
  f.get("new").onclick();
  assert.equal(f.sent.filter(m => m.ch === "chat-new").length, 1);
});

test("MS-05: destination switch warns local-to-remote, defaults to empty context, supports cancel and A->B->A separation", async () => {
  const f = page();
  const infoA = {
    provider: "Ollama (local)", host: "127.0.0.1:11434", port: 11434, local: true,
    model: "qwen3.5:4b", route: "route-a", isOverride: false, available: true,
  };
  const infoB = {
    provider: "OpenAI", host: "api.openai.com", port: 443, local: false,
    model: "gpt-6-luna", route: "route-b", isOverride: true, available: true,
  };
  f.window.__emit("chat-info", infoA);
  f.send("turn on A");
  f.window.__emit("chat-done", { id: 1, text: "reply from A" });
  f.window.__emit("chat-attach", { kind: "image", name: "held.png", mime: "image/png", data: "QUJD" });

  // Switch A (local) -> B (remote) via picker: no chat request sent by switching alone.
  f.get("model-btn").onclick();
  f.window.__resolve(f.sent.find(m => m.ch === "chat-models").id, catalogFixture);
  await new Promise(setImmediate);
  f.get("picker-providers").children[1].onclick();
  f.get("picker-apply").onclick();
  const selB = f.sent.find(m => m.ch === "chat-select");
  f.window.__resolve(selB.id, { ok: true, info: infoB });
  await new Promise(setImmediate);
  assert.equal(f.turns().length, 1);
  assert.equal(f.get("transfer-bar").hidden, false);
  assert.equal(f.get("transfer-warn").hidden, false);

  // Cancel switch restores A without losing draft or attachments.
  f.get("input").value = "editable draft";
  f.get("transfer-cancel").onclick();
  const defBack = f.sent.find(m => m.ch === "chat-select-default");
  f.window.__resolve(defBack.id, { ok: true, info: infoA });
  await new Promise(setImmediate);
  assert.equal(f.get("transfer-bar").hidden, true);
  assert.equal(f.get("input").value, "editable draft");

  // Switch A -> B again and send with default empty context: old turns and held attachment are absent.
  f.get("model-btn").onclick();
  f.window.__resolve(f.sent.filter(m => m.ch === "chat-models")[1].id, catalogFixture);
  await new Promise(setImmediate);
  f.get("picker-providers").children[1].onclick();
  f.get("picker-apply").onclick();
  const selB2 = f.sent.filter(m => m.ch === "chat-select")[1];
  f.window.__resolve(selB2.id, { ok: true, info: infoB });
  await new Promise(setImmediate);
  f.send("fresh on B");
  const turnB = f.turns()[1];
  assert.equal(turnB.a[4], "empty");
  assert.deepEqual(turnB.a[1], [{ role: "user", content: "fresh on B" }]);
  f.window.__emit("chat-done", { id: 2, text: "reply from B" });

  // Switch B -> A and opt in to explicit reviewed transfer -> forces review = true and transferMode = "transfer".
  f.get("model-btn").onclick();
  f.window.__resolve(f.sent.filter(m => m.ch === "chat-models")[2].id, catalogFixture);
  await new Promise(setImmediate);
  f.get("picker-providers").children[0].onclick();
  f.get("picker-apply").onclick();
  const selA = f.sent.filter(m => m.ch === "chat-select")[2];
  f.window.__resolve(selA.id, { ok: true, info: infoA });
  await new Promise(setImmediate);
  f.get("transfer-include").checked = true;
  f.send("back to A with transfer");
  const turnTransfer = f.turns()[2];
  assert.equal(turnTransfer.a[3], true);
  assert.equal(turnTransfer.a[4], "transfer");
  assert.ok(turnTransfer.a[1].length >= 5);
});

for (const transfer of [true, false]) {
  test(`file-only reply survives a follow-up without replaying bytes (transfer: ${transfer})`, async () => {
    const f = page();
    f.window.__emit("chat-info", a);
    f.window.__emit("chat-attach", held);
    if (transfer) {
      await changeRoute(f, b);
      f.get("transfer-include").checked = true;
    } else {
      f.window.__emit("chat-attach", {...held,name:"omitted.png"});
    }
    f.send("");
    f.window.__emit("chat-done", {id:1,text:"answer",attachmentsOmitted:!transfer,
      approvedNote:"[Earlier files not saved: held.png]"});
    f.send("more");
    assert.deepEqual(f.turns()[1].a[1], [
      {role:"user",content:"[Earlier files not saved: held.png]"},
      {role:"assistant",content:"answer"},
      {role:"user",content:"more"},
    ]);
  });
}

test("returning with empty context cannot revive the old saved A on the next send", async () => {
  const f = page();
  f.window.__emit("chat-info", a);
  f.send("old A");
  f.window.__emit("chat-done", {id:1,text:"old reply"});
  await changeRoute(f, b);
  f.send("B");
  f.window.__emit("chat-done", {id:2,text:"B reply"});
  await changeRoute(f, a, 0);
  f.send("new A");
  f.window.__emit("chat-done", {id:3,text:"new reply"});
  f.send("more");
  assert.deepEqual(f.turns()[3].a[1].map(m => m.content), ["new A", "new reply", "more"]);
});

test("Use default offers the same empty-context boundary as selecting a provider", async () => {
  const f = page();
  f.window.__emit("chat-info", {...b,isOverride:true});
  f.send("private");
  f.window.__emit("chat-done", {id:1,text:"reply"});
  f.get("model-btn").onclick();
  f.window.__resolve(f.sent.findLast(m => m.ch === "chat-models").id, catalogFixture);
  await new Promise(setImmediate);
  const done = f.get("picker-default").onclick();
  f.window.__resolve(f.sent.findLast(m => m.ch === "chat-select-default").id, {ok:true,info:a});
  await done;
  assert.equal(f.get("transfer-bar").hidden, false);
  f.send("new");
  assert.equal(f.turns()[1].a[4], "empty");
});

test("leaving Temporary Chat removes the unsent transcript", () => {
  const f = page();
  f.window.__emit("chat-info", {...a,temporary:true});
  f.get("input").value = "private draft";
  f.get("temp-exit").onclick();
  assert.equal(f.get("input").value, "");
});

test("an earlier screenshot cannot attach to a newer capture on another route", async () => {
  const f = page();
  f.window.__emit("chat-info", a);
  f.get("screen").onclick();
  await changeRoute(f, b);
  f.get("screen").onclick();
  assert.deepEqual(f.sent.filter(m => m.ch === "chat-screen").map(m => m.a), [[1], [2]]);
  f.window.__emit("chat-attach", {...held,requestId:1,name:"old.png"});
  f.window.__emit("chat-attach", {...held,requestId:2,name:"current.png"});
  f.send("B");
  assert.deepEqual(f.turns()[0].a[1][0].attachments.map(m => m.name), ["current.png"]);
});

async function armTools(f) {
  f.window.__emit("chat-info", a);
  f.get("mcp-btn").onclick();
  const req = f.sent.filter(m => m.ch === "mcp-chat-status").at(-1);
  f.window.__resolve(req.id, {servers:[{
    id:"work",name:"Work",host:"example.test",enabled:true,status:"connected",sessionEpoch:3,permissionEpoch:5,
    tools:[{name:"search",allowed:true},{name:"secret",allowed:false}]
  }]});
  await new Promise(setImmediate);
  assert.equal(f.get("mcp-btn").attrs["aria-pressed"],"true");
}
test("Chat reviews a server mention and never replays tool exchanges",async()=>{
  const f=page();
  await armTools(f);
  f.send("@work list labels");
  assert.deepEqual(f.turns()[0].a.slice(4),[null,{id:"work",sessionEpoch:3,permissionEpoch:5}]);
  const step={turn:1,tool:"search",preview:{callId:101,token:"synthetic",serverId:"work",host:"example.test",toolName:"search",arguments:'{"query":"private fixture"}'}};
  f.window.__emit("mcp-chat-step",{...step,turn:8});
  assert.equal(f.get("mcp-drawer").hidden,true);
  f.window.__emit("mcp-chat-step",step);
  assert.equal(f.get("mcp-drawer").hidden,false);
  assert.equal(f.get("mcp-review-args").textContent,step.preview.arguments);
  f.get("mcp-approve").onclick();
  f.get("mcp-approve").onclick();
  const decisions=f.sent.filter(m=>m.ch==="mcp-call-decide");
  assert.equal(decisions.length,1);
  assert.deepEqual(decisions[0].a,[101,"synthetic",true,"work","search",{query:"private fixture"}]);
  f.window.__resolve(decisions[0].id,{approved:true,ok:true,callId:101});
  await new Promise(setImmediate);
  f.window.__emit("chat-done",{id:1,text:"Two labels."});
  assert.equal(f.get("mcp-turn").hidden,true);
  f.send("again");
  const next=f.turns()[1].a;
  assert.equal(next[5].servers[0].id,"work");
  assert.deepEqual(next[1].map(m=>m.content),["@work list labels","Two labels.","again"]);
  assert.equal(JSON.stringify(next).includes("private fixture"),false);
});
test("Esc denies an automatic proposal and reset disarms MCP",async()=>{
  const f=page();
  await armTools(f);
  f.send("preview");
  f.window.__emit("mcp-chat-step",{turn:1,tool:"search",preview:{callId:102,token:"test",serverId:"work",toolName:"search",arguments:"{}"}});
  f.keydown({key:"Escape"});
  const decision=f.sent.find(m=>m.ch==="mcp-call-decide");
  assert.equal(decision.a[2],false);
  f.window.__resolve(decision.id,{ok:true,approved:false});
  f.window.__emit("chat-stopped",{id:1});
  assert.equal(f.get("input").value,"preview");
  assert.equal(f.get("mcp-turn").hidden,true);
  f.get("new").onclick();
  assert.equal(f.get("mcp-btn").attrs["aria-pressed"],"false");
  assert.equal(f.get("mcp-turn").hidden,true);
});
test("Changing provider or disconnecting clears unused consent",async()=>{
  for(const event of ["chat-info","mcp-state"]){
    const f=page();
    await armTools(f);
    f.window.__emit(event,event==="chat-info"?b:{servers:[]});
    assert.equal(f.get("mcp-turn").hidden,true);
    f.send("plain");
    assert.equal(f.turns()[0].a.length,4);
  }
});

async function smartTools(names = ["Composio","Work Notes"]) {
  const f = page();
  f.window.__emit("chat-info", a);
  const servers = names.map((name,i) => ({id:"srv-"+i,name,host:"example.test",enabled:true,status:"connected",sessionEpoch:3,permissionEpoch:5,
    tools:["search","secret","COMPOSIO_SEARCH_TOOLS","COMPOSIO_MULTI_EXECUTE_TOOL"].map(name => ({name,allowed:name!=="secret"}))}));
  const pending = f.get("mcp-btn").onclick();
  f.window.__resolve(f.sent.find(m=>m.ch==="mcp-chat-status").id,{servers});
  await pending;
  return {...f, servers};
}
test("Auto keeps its original servers across turns and expires on disconnect", async () => {
  const f = await smartTools();
  f.window.__emit("mcp-state",{servers:[...f.servers,{...f.servers[0],id:"later"}]});
  f.send("find labels");
  assert.deepEqual(f.turns()[0].a[5].servers.map(s=>s.id),["srv-0","srv-1"]);
  f.window.__emit("chat-done",{id:1,text:"ok"});
  f.send("again");
  assert.deepEqual(f.turns()[1].a[5], f.turns()[0].a[5]);
  f.window.__emit("chat-done",{id:2,text:"ok"});
  f.window.__emit("mcp-state",{servers:[f.servers[0]]});
  f.send("ordinary");
  assert.equal(f.turns()[2].a.length,4);
});
test("Off treats @ as plain text and shows no menu", async () => {
  const f = await smartTools();
  await f.get("mcp-btn").onclick();
  f.get("input").value="@";
  f.get("input").input();
  assert.equal(f.get("mcp-mentions").hidden,true);
  f.send("@composio list");
  assert.equal(f.turns()[0].a.length,4);
});
test("unknown handles, tool names and app shortcuts never broaden the server scope",async()=>{
  const f=await smartTools();
  for (const text of ["@secret try","@search try","@gmail try","@unknown try","@composio"]) f.send(text);
  assert.equal(f.turns().length,0);
  f.send("@Work-Notes find this");
  assert.deepEqual(f.turns()[0].a[5],{id:"srv-1",sessionEpoch:3,permissionEpoch:5});
});
test("suggestions show servers once and keyboard selection pins the whole Composio server",async()=>{
  const f=await smartTools();
  const input=f.get("input"), menu=f.get("mcp-mentions");
  input.value="@";
  input.input();
  assert.equal(menu.children.length,2);
  assert.ok(menu.children.every(c=>!c.textContent.includes("search")&&!c.textContent.includes("COMPOSIO_")));
  f.keydown({key:"Escape"});
  assert.ok(menu.hidden);
  input.value="@com";
  input.input();
  input.keydown({key:"Tab",preventDefault:noop});
  assert.equal(input.value,"@composio ");
  f.send(input.value+"list labels");
  assert.deepEqual(f.turns()[0].a[5],{id:"srv-0",sessionEpoch:3,permissionEpoch:5});
});
test("duplicate server names require an unambiguous ID",async()=>{
  const f=await smartTools(["Notes","Notes"]);
  f.send("@notes list");
  assert.equal(f.turns().length,0);
  f.send("@srv-1 list");
  assert.equal(f.turns()[0].a[5].id,"srv-1");
});
test("server mentions exclude denied and disconnected servers and reset on model change",async()=>{
  const f=page();
  f.window.__emit("chat-info",a);
  const pending=f.get("mcp-btn").onclick();
  const [first,second]=(await smartTools()).servers;
  f.window.__resolve(f.sent.find(m=>m.ch==="mcp-chat-status").id,{servers:[
    first,{...second,tools:[{allowed:false}]},{...second,id:"other",status:"disconnected"}]});
  await pending;
  f.get("input").value="@";
  f.get("input").input();
  assert.equal(f.get("mcp-mentions").children.length,1);
  f.window.__emit("chat-info",{...a,model:"other"});
  assert.ok(f.get("mcp-mentions").hidden);
  f.send("plain");
  assert.equal(f.turns()[0].a.length,4);
});
