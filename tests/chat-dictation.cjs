// node --test tests/chat-dictation.cjs
// Run both embedded pages against a synthetic microphone. No device, key or network.
const { test } = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const read = (file) => require("node:fs").readFileSync(require.resolve("../src/ui/" + file), "utf8");
const script = (file) => [...read(file).matchAll(/<script>([\s\S]*?)<\/script>/g)].map(m => m[1]).join("\n");
const noop = () => {};
const flush = () => new Promise(resolve => setImmediate(resolve));

function fixture(delayFirstResume = false) {
  const nodes = {}, events = {}, messages = [], transcripts = [];
  const get = id => nodes[id] ??= {
    value: "", style: { removeProperty: noop, setProperty: noop },
    classList: { toggle: noop }, setAttribute: noop, focus: noop,
    replaceChildren: noop, querySelectorAll: () => [], addEventListener: noop, dispatchEvent: noop,
  };
  const document = {
    getElementById: get, addEventListener(name, fn) { events[name] = fn; },
  };
  let start, stop, timer, resolveMic, rejectResume, tracks = 0, attempt = 0;
  const window = { ipc: { postMessage(raw) {
    const { ch, a } = JSON.parse(raw);
    messages.push(ch);
    if (ch === "chat-dictate") {
      assert.equal(a[0], ++attempt);
      start(attempt);
    }
    if (ch.startsWith("chat-dictate-")) assert.equal(a[0], attempt);
    if (ch === "chat-dictate-cancel") stop(false);
    if (ch === "chat-dictate-stop") stop(true);
  } } };
  const page = vm.createContext({ document, window, Event: class {}, setTimeout: noop, clearTimeout: noop });
  vm.runInContext(read("bridge.js"), page);
  vm.runInContext(script("chat/chat.html"), page);
  const emit = p => window.__emit("chat-dictation", { id: attempt, ...p });
  const rec = {
    onStart(fn) { start = fn; }, onStop(fn) { stop = fn; },
    ready(id) { emit({ id, kind: "ready" }); }, level: noop,
    fail(id) { if (id === attempt) assert.fail("synthetic microphone failed"); },
    audio(id, wav) { transcripts.push({ id, bytes: wav.length }); },
  };
  class AudioContext {
    sampleRate = 16000;
    createMediaStreamSource() { return { connect: noop, disconnect: noop }; }
    createScriptProcessor() {
      return { connect() { this.onaudioprocess({ inputBuffer: { getChannelData: () => new Float32Array(16000) } }); }, disconnect: noop };
    }
    async resume() {
      if (delayFirstResume && attempt === 1) return new Promise((_, reject) => { rejectResume = reject; });
    }
    async close() {}
  }
  vm.runInNewContext(script("voice/recorder.html"), {
    window: { rec }, AudioContext,
    navigator: { mediaDevices: { getUserMedia: () => new Promise(resolve => { resolveMic = resolve; }) } },
    setTimeout(fn) { timer = fn; return 1; }, clearTimeout() { timer = null; },
  });
  async function openMic() {
    tracks++;
    let active = true;
    resolveMic({ getTracks: () => [{ stop() { if (active) tracks--; active = false; } }] });
    await flush();
  }
  return {
    nativeHide() { stop(false); emit({ kind: "cancelled" }); },
    rejectResume() { rejectResume(new Error("cancelled")); },
    get, messages, transcripts, emit, openMic, tracks: () => tracks, deadline: () => timer?.(),
    visibility(hidden) { document.hidden = hidden; events.visibilitychange(); },
    escape() { events.keydown({ key: "Escape", preventDefault: noop }); },
  };
}

const actions = {
  "Alt+Q (visibility fallback)": f => f.visibility(true),
  "window close (native cancellation without visibility event)": f => f.nativeHide(),
  Escape: f => f.escape(),
  "New chat": f => f.get("new").onclick(),
  "Do it": f => { f.get("input").value = "test"; f.get("act").onclick(); },
  "Show my screen": f => f.get("screen").onclick(),
};
for (const phase of ["starting", "recording"]) {
  for (const [name, action] of Object.entries(actions)) {
    test(name + " during " + phase + " discards audio and reopens idle", async () => {
      const f = fixture();
      f.get("mic").onclick();
      if (phase === "recording") await f.openMic();
      action(f);
      if (phase === "starting") await f.openMic();
      assert.equal(f.tracks(), 0);
      f.deadline();
      assert.equal(f.transcripts.length, 0);
      f.visibility(false);
      f.get("mic").onclick();
      assert.equal(f.messages.at(-1), "chat-dictate");
      assert.equal(f.messages.filter(ch => ch === "chat-dictate").length, 2);
      f.escape();
      await f.openMic();
    });
  }
}

test("explicit Stop delivers one WAV and releases the mic", async () => {
  const f = fixture();
  f.get("mic").onclick();
  await f.openMic();
  f.get("mic").onclick();
  f.get("mic").onclick();
  f.deadline();
  assert.equal(f.tracks(), 0);
  assert.deepEqual(f.transcripts, [{ id: 1, bytes: 32044 }]);
  f.emit({ kind: "text", text: "synthetic transcript" });
  assert.equal(f.get("input").value, "synthetic transcript");
});

test("native cancellation resets the page without an error or visibility event", async () => {
  const f = fixture();
  f.get("mic").onclick();
  await f.openMic();
  f.emit({ kind: "cancelled" });
  assert.equal(f.get("note").textContent, "");
  assert.equal(f.get("mic").title, "Speak");
});

test("a late transcript cannot fill a reopened chat during the next recording", async () => {
  const f = fixture();
  f.get("mic").onclick();
  await f.openMic();
  f.escape();
  f.get("mic").onclick();
  await f.openMic();
  f.emit({ id: 1, kind: "text", text: "old" });
  assert.equal(f.get("input").value, "");
  assert.equal(f.get("mic").title, "Stop recording");
  f.escape();
});

test("a cancelled audio context finishing startup cannot stop the next recording", async () => {
  const f = fixture(true);
  f.get("mic").onclick();
  await f.openMic();
  f.nativeHide();
  f.get("mic").onclick();
  await f.openMic();
  f.rejectResume();
  await flush();
  assert.equal(f.tracks(), 1);
  f.get("mic").onclick();
  assert.deepEqual(f.transcripts, [{ id: 2, bytes: 32044 }]);
});

test("OV-04 delayed audio and duplicate completion cannot corrupt or auto-send a draft", async () => {
  const f = fixture();
  f.get("mic").onclick();
  await f.openMic();
  f.get("mic").onclick();
  assert.deepEqual(f.transcripts, [{ id: 1, bytes: 32044 }]);
  f.emit({ id: 1, kind: "text", text: "first transcript" });
  assert.equal(f.get("input").value, "first transcript");
  // Duplicate completion for the same finished attempt must not duplicate or overwrite text.
  f.emit({ id: 1, kind: "text", text: "duplicate transcript" });
  assert.equal(f.get("input").value, "first transcript");
  assert.ok(!f.messages.includes("chat-send"), "dictation must never auto-send");

  // Delayed transcript from attempt 1 arriving after attempt 2 starts is ignored.
  f.get("mic").onclick();
  await f.openMic();
  f.emit({ id: 1, kind: "text", text: "delayed from 1" });
  assert.equal(f.get("input").value, "first transcript");
  assert.equal(f.get("mic").title, "Stop recording");
  f.escape();
  assert.equal(f.tracks(), 0);
});

test("OV-04 rapid restart releases tracks and delivers only the active recording", async () => {
  const f = fixture();
  for (let i = 0; i < 3; i++) {
    f.get("mic").onclick();
    await f.openMic();
    f.escape();
    assert.equal(f.tracks(), 0);
  }
  f.get("mic").onclick();
  await f.openMic();
  f.get("mic").onclick();
  assert.equal(f.tracks(), 0);
  assert.deepEqual(f.transcripts, [{ id: 4, bytes: 32044 }]);
  f.emit({ id: 4, kind: "text", text: "final attempt" });
  assert.equal(f.get("input").value, "final attempt");
});
