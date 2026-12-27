// Run the embedded recorder and its private bridge with synthetic Web Audio frames.
const { test } = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const read = file => require("node:fs").readFileSync(require.resolve("../src/ui/" + file), "utf8");
const noop = () => {};
const flush = () => new Promise(resolve => setImmediate(resolve));

function fixture() {
  const messages = [], requests = [], tracks = [];
  let processFrame, deadline;
  const window = { ipc: { postMessage(raw) { messages.push(JSON.parse(raw)); } } };
  class AudioContext {
    sampleRate = 16000;
    createMediaStreamSource() { return { connect: noop, disconnect: noop }; }
    createScriptProcessor() {
      return { connect() { processFrame = this.onaudioprocess; }, disconnect: noop };
    }
    async resume() {}
    async close() {}
  }
  const page = vm.createContext({
    window, AudioContext,
    btoa(s) {
      assert.ok(tracks.every(t => t.stopped), "close all tracks before encoding");
      return btoa(s);
    },
    navigator: { mediaDevices: { getUserMedia: () => new Promise(resolve => requests.push(resolve)) } },
    setTimeout(fn) { deadline = fn; return 1; }, clearTimeout() { deadline = null; },
  });
  vm.runInContext(read("rec-bridge.js"), page);
  for (const [, script] of read("voice/recorder.html").matchAll(/<script>([\s\S]*?)<\/script>/g)) {
    vm.runInContext(script, page);
  }
  return {
    start(id) { window.__emit("voice-rec-start", id); },
    stop(id, send) { window.__emit("voice-rec-stop", { id, send }); },
    async resolveMic() {
      const track = { stopped: false, stop() { this.stopped = true; }, readyState: "live" };
      tracks.push(track);
      requests.shift()({ getTracks: () => [track] });
      await flush();
      return track;
    },
    frames(count, level = 0) {
      const data = new Float32Array(1024).fill(level);
      for (let i = 0; i < count; i++) processFrame({ inputBuffer: { getChannelData: () => data } });
    },
    events(kind) { return messages.filter(m => m.ch === "voice-rec-" + kind).map(m => m.a); },
    deadline() { deadline?.(); },
  };
}

test("two captures yield exactly two WAVs, short pauses remain one utterance", async () => {
  const f = fixture();
  for (const id of ["9007199254740993", "9007199254740994"]) {
    f.start(id);
    const track = await f.resolveMic();
    f.frames(20);
    f.frames(1, 0.15); // a single click is not speech
    f.frames(8);
    assert.equal(f.events("speech-start").filter(a => a[0] === id).length, 0);
    f.frames(5, 0.15);
    f.frames(4);
    f.frames(5, 0.15);
    f.frames(7);
    assert.equal(f.events("silence").filter(a => a[0] === id).length, 0);
    f.frames(5);
    assert.equal(f.events("speech-start").filter(a => a[0] === id).length, 2);
    const end = f.events("speech-end").at(-1);
    const silence = f.events("silence").at(-1);
    assert.equal(silence[0], id);
    assert.equal(silence[1], end[1]);
    assert.ok(silence[2] >= 500);
    assert.equal(f.events("audio").filter(a => a[0] === id).length, 0);
    f.stop(id, true);
    f.stop(id, true);
    assert.equal(track.stopped, true);
    const [sent, wav] = f.events("audio").at(-1);
    assert.equal(sent, id);
    assert.equal(Buffer.from(wav, "base64").toString("ascii", 0, 4), "RIFF");
  }
  assert.equal(f.events("audio").length, 2);
  assert.equal(f.events("silence").length, 2);
  assert.equal(f.events("stopped").length, 2);
});

test("cancel during device open or after detected silence never delivers audio", async () => {
  const f = fixture();
  f.start("1");
  f.stop("1", false);
  f.start("2");
  assert.ok((await f.resolveMic()).stopped);
  const track = await f.resolveMic();
  assert.deepEqual(f.events("ready"), [["2"]]);
  f.stop("1", true);
  assert.equal(track.stopped, false);
  f.frames(6, 0.15);
  f.frames(8);
  f.stop("2", false);
  f.stop("2", true);
  f.deadline();
  assert.ok(track.stopped);
  assert.deepEqual(f.events("audio"), []);
});

test("an unanswered turn expires without allowing a delayed send", async () => {
  const f = fixture();
  f.start("1");
  const track = await f.resolveMic();
  f.frames(5, 0.15);
  f.frames(8);
  assert.ok(track.stopped);
  f.deadline();
  f.stop("1", true);
  assert.equal(f.events("audio").length, 0);
  assert.deepEqual(f.events("fail"), [["1", "timeout"]]);
});

for (const reason of ["onended", "onmute", "timeout"]) {
  test(reason + " stops capture, drops buffered samples and ignores late callbacks", async () => {
    const f = fixture();
    f.start("1");
    const track = await f.resolveMic();
    f.frames(5, 0.15);
    if (reason === "timeout") f.deadline();
    else track[reason]();
    assert.ok(track.stopped);
    f.frames(10);
    f.stop("1", true);
    assert.equal(f.events("fail").length, 1);
    assert.deepEqual(f.events("audio"), []);
    assert.deepEqual(f.events("silence"), []);
  });
}
