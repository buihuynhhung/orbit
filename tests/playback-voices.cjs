// node --test tests/playback-voices.cjs
// Verifies OV-05 playback provider switching, per-provider voice preservation,
// explicit voice refresh discarding stale responses, and offline system voice filtering.
const { test } = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const read = (file) => require("node:fs").readFileSync(require.resolve("../src/ui/" + file), "utf8");
const html = read("settings/settings.html");

// Exercise the embedded bridge and player without a real sound device or wall clock.
function player(linux = false) {
  const sent = [], timers = new Map(), spoken = [];
  let next = 0, audio, context, release;
  const closed = new Promise((resolve) => { release = resolve; });
  const ctx = vm.createContext({
    atob, Blob, URL, Event, EventTarget,
    ipc: { postMessage: (json) => sent.push(JSON.parse(json)) },
    document: { addEventListener() {}, getElementById: () => ({ style: {}, querySelectorAll: () => [] }) },
    setTimeout(cb) { timers.set(++next, cb); return next; },
    clearTimeout(id) { timers.delete(id); },
    Audio: class {
      constructor() { audio = this; this.paused = true; }
      pause() { this.paused = true; }
      removeAttribute() { this.src = ""; }
      load() {}
      async play() { this.paused = false; this.onplaying(); }
    },
    AudioContext: class {
      constructor() { context = this; this.currentTime = 0; }
      createBuffer() { return { copyToChannel() {}, duration: 1 }; }
      createBufferSource() { return { connect() {}, start() {} }; }
      resume() {}
      close() { return closed; }
    },
  });
  ctx.window = ctx;
  vm.runInContext(read("bridge.js"), ctx);
  if (linux) {
    vm.runInContext(read("bridge-linux-speech.js"), ctx);
    ctx.__ttsVoices([["Installed", "en-US"]]);
  } else {
    ctx.SpeechSynthesisUtterance = class {};
    ctx.speechSynthesis = {
      getVoices: () => [{ name: "Installed", lang: "en-US", localService: true }],
      cancel() {},
      speak(u) { spoken.push(u); u.onstart(); },
    };
  }
  vm.runInContext(read("speech/speech.html").split("<script>")[1].split("</script>")[0], ctx);
  const emit = ctx.__emit;
  const play = (job, mode = "system", companion = true) =>
    emit("speech-play", { job, mode, companion, chunks: ["synthetic", "second"], rate: 1, lang: "en" });
  const tick = async () => {
    await new Promise(setImmediate);
    const callbacks = [...timers.values()];
    timers.clear();
    callbacks.forEach((fn) => fn());
    await new Promise(setImmediate);
  };
  return { ctx, sent, spoken, play, emit, tick, release, audio, context: () => context };
}

test("Voice Companion waits for Linux Speech Dispatcher to confirm cancel", async () => {
  const { ctx, play, emit, sent, tick } = player(true);
  play("9007199254740993");
  await tick();
  const id = sent.find((m) => m.ch === "tts-speak").a[0];
  emit("speech-stop", { job: "9" });
  assert.equal(ctx.speechSynthesis.speaking, true);
  emit("speech-stop", { job: "9007199254740993" });
  await tick();
  assert.equal(sent.at(-1).ch, "tts-cancel");
  ctx.__ttsEnd(id + 1, "canceled");
  await tick();
  assert.equal(sent.at(-1).ch, "tts-cancel");
  ctx.__ttsEnd(id, "canceled");
  await tick();
  await tick();
  assert.deepEqual(sent.at(-1), { ch: "speech-stopped", a: [{ job: "9007199254740993" }] });
  assert.equal(sent.filter((m) => m.ch === "tts-speak").length, 1);
});

test("Voice Companion stops queued system speech and ignores stale utterance callbacks", async () => {
  const { play, emit, sent, spoken, tick } = player();
  play("1");
  await tick();
  emit("speech-stop", { job: "1" });
  spoken[0].onend();
  await tick();
  assert.deepEqual(sent.map((m) => m.ch), ["speech-started", "speech-stopped"]);
  play("2");
  await tick();
  spoken[0].onend();
  assert.equal(spoken.length, 2);
  spoken[1].onend();
  spoken[2].onend();
  await tick();
  assert.deepEqual(sent.at(-1), { ch: "speech-done", a: [{ job: "2", ok: true }] });
  assert.equal(sent.filter((m) => m.ch === "speech-started").length, 2);
});

test("Voice Companion rejects stale audio and does not complete a suspended PCM stream", async () => {
  const { play, emit, tick, sent, release, context } = player();
  play("3", "pcm");
  emit("speech-audio", { job: "1", data: "AAA=", last: true });
  assert.equal(context(), undefined);
  emit("speech-audio", { job: "3", data: "AAA=", last: true });
  await tick();
  assert.deepEqual(sent.map((m) => m.ch), ["speech-started"]);
  context().currentTime = 2;
  await tick();
  emit("speech-stop", { job: "3" });
  await tick();
  assert.equal(sent.length, 1);
  release();
  await tick();
  assert.deepEqual(sent.at(-1), { ch: "speech-stopped", a: [{ job: "3" }] });
  assert.equal(sent.length, 2);
});

test("Voice Companion cancels media playback and regular read-aloud keeps its job ID", async () => {
  const { play, emit, tick, sent, audio, spoken } = player();
  play("4", "audio");
  emit("speech-audio", { job: "4", data: "AAA=", last: true });
  assert.equal(audio.paused, false);
  emit("speech-stop", { job: "4" });
  assert.equal(audio.paused, true);
  assert.equal(audio.src, "");
  // A queued mode switch belonging to the canceled stream must not restart the audio.
  play("4", "audio");
  emit("speech-audio", { job: "4", data: "AAA=", last: true });
  assert.equal(audio.paused, true);
  await tick();
  assert.deepEqual(sent.at(-1), { ch: "speech-stopped", a: [{ job: "4" }] });
  play("5", "system", false);
  await tick();
  spoken[0].onend();
  spoken[1].onend();
  assert.deepEqual(sent.at(-1), { ch: "speech-done", a: [{ job: "5", ok: true }] });
});

function harness(initialVoices = [], confirmFn = () => false) {
  const start = html.indexOf("const VIENEU_VOICES =");
  const end = html.indexOf("speechSynthesis.addEventListener(", start);
  assert.ok(start > 0 && end > start, "fillVoices block must exist");
  const nodes = {};
  const makeEl = (tag = "div") => ({
    tag,
    value: "",
    textContent: "",
    hidden: false,
    disabled: false,
    children: [],
    appendChild(el) { this.children.push(el); return el; },
  });
  const $ = (id) => (nodes[id] ??= makeEl());
  $("voicereadquestion").textContent = html.match(/id="voicereadquestion">([^<]+)/)?.[1];
  $("speaktestquestion").textContent = html.match(/id="speaktestquestion">([^<]+)/)?.[1];
  const ctx = vm.createContext({
    $,
    confirm: confirmFn,
    document: { createElement: makeEl },
    speechSynthesis: { getVoices: () => initialVoices },
    GEMINI_VOICES: ["Zephyr", "Puck", "Charon", "Kore"],
    OPENAI_VOICES: ["marin", "cedar", "alloy"],
    hasKey: { elevenlabs: true, fishaudio: false, vieneu: true },
    savedVoice: "Kore",
    savedTtsProvider: "gemini",
  });
  vm.runInContext(html.slice(start, end), ctx);
  return { $, ctx };
}

test("OV-05 system playback lists only confirmed local offline voices", () => {
  const { $, ctx } = harness([
    { name: "Microsoft Online Voice", lang: "vi-VN", localService: false },
    { name: "Unknown", lang: "vi-VN" },
    { name: "Microsoft An Desktop", lang: "vi-VN", localService: true },
    { name: "Microsoft David Desktop", lang: "en-US", localService: true },
  ]);
  $("tts").value = "system";
  ctx.fillVoices();
  const values = $("voice").children.map((o) => o.value);
  assert.ok(values.includes("Microsoft An Desktop"));
  assert.ok(values.includes("Microsoft David Desktop"));
  assert.ok(!values.includes("Microsoft Online Voice"));
  assert.ok(!values.includes("Unknown"));
  assert.equal($("ttsnote").hidden, true);
  assert.equal($("ttskeyrow").hidden, true);
  assert.equal($("voiceidrow").hidden, true);
  assert.equal($("refreshvoices").hidden, true);
});

test("OV-05 playback requires an explicit local flag even for a saved voice", () => {
  const page = read("speech/speech.html");
  const pick = vm.runInNewContext(page.slice(page.indexOf("function pick("), page.indexOf("function finish(")) + "\npick");
  const voices = [
    { name: "Saved", lang: "vi-VN" },
    { name: "Unknown", lang: "vi-VN", localService: null },
    { name: "Online", lang: "vi-VN", localService: false },
  ];
  assert.equal(pick(voices, "Saved", "vi"), null);
  const local = { name: "Installed", lang: "en-US", localService: true };
  assert.equal(pick([...voices, local], "Saved", "vi"), local);
});

test("OV-05 cloud playback providers preserve per-provider voice IDs across switches", () => {
  const { $, ctx } = harness([]);
  vm.runInContext(
    'ttsVoices = { elevenlabs: "el-id-1", fishaudio: "fa-ref-2", vieneu: "ngoc" };',
    ctx
  );

  $("tts").value = "elevenlabs";
  ctx.fillVoices();
  assert.equal($("voiceid").value, "el-id-1");
  assert.equal(ctx.activeTtsVoice(), "el-id-1");
  assert.equal($("refreshvoices").hidden, false);
  assert.equal($("ttskeystate").textContent, "Key saved");
  assert.equal($("clearttskey").hidden, false);

  $("tts").value = "fishaudio";
  ctx.fillVoices();
  assert.equal($("voiceid").value, "fa-ref-2");
  assert.equal(ctx.activeTtsVoice(), "fa-ref-2");
  assert.equal($("refreshvoices").hidden, false);
  assert.equal($("ttskeystate").textContent, "Not set");
  assert.equal($("clearttskey").hidden, true);

  $("tts").value = "vieneu";
  ctx.fillVoices();
  assert.equal($("voiceid").value, "ngoc");
  assert.equal($("voice").value, "ngoc");
  assert.equal($("refreshvoices").hidden, true);
  assert.match($("ttsnote").textContent, /charges/i);

  // Switch back to ElevenLabs: original ID is still restored.
  $("tts").value = "elevenlabs";
  ctx.fillVoices();
  assert.equal($("voiceid").value, "el-id-1");
});

test("OV-06 cloud playback consent prompts name provider, scope, and charges; system voices stay silent", () => {
  const prompts = [];
  let allow = false;
  const { ctx } = harness([], (msg) => {
    prompts.push(msg);
    return allow;
  });

  // System voices never prompt.
  assert.equal(ctx.confirmCloudPlayback("system", "voicereadquestion"), true);
  assert.equal(ctx.confirmCloudPlayback("system", "speaktestquestion"), true);
  assert.equal(prompts.length, 0);

  for (const [id, label] of [
    ["gemini", "Google Gemini"],
    ["openai", "OpenAI"],
    ["elevenlabs", "ElevenLabs"],
    ["fishaudio", "Fish Audio"],
    ["vieneu", "VieNeu"],
  ]) {
    allow = false;
    assert.equal(ctx.confirmCloudPlayback(id, "voicereadquestion"), false);
    assert.ok(prompts.at(-1).includes(label), prompts.at(-1));
    assert.match(prompts.at(-1), /answer text/i);
    assert.match(prompts.at(-1), /charges/i);

    allow = true;
    assert.equal(ctx.confirmCloudPlayback(id, "speaktestquestion"), true);
    assert.ok(prompts.at(-1).includes(label), prompts.at(-1));
    assert.match(prompts.at(-1), /fixed sample/i);
    assert.match(prompts.at(-1), /charges/i);
  }
});

test("OV-05 Settings page includes all three new cloud playback providers and i18n keys", () => {
  for (const opt of ['value="elevenlabs"', 'value="fishaudio"', 'value="vieneu"']) {
    assert.ok(html.includes(opt), opt);
  }
  const keys = [
    "Voice API key",
    "Refresh voices",
    "Voice ID",
    "Voices loaded",
    "No offline system voice available. Install a system voice in OS settings or choose a cloud voice.",
    "Privacy: text you read aloud or test is sent to the selected voice provider using its API key and may incur provider charges. System voices keep everything on this PC.",
    "Read voice answers aloud with {provider}? Orbit will send the answer text to {provider}, which may incur provider charges. You can turn this off at any time.",
    "Test voice with {provider}? Orbit will send only the fixed sample sentence to {provider}, which may incur provider charges.",
  ];
  for (const language of ["ar", "de", "es", "fa", "fr", "tr", "zh"]) {
    const table = new Map(require("../data/i18n/" + language + ".json").exact);
    for (const key of keys) {
      const value = table.get(key);
      assert.ok(value, language + " " + key);
      if (key.includes("{provider}")) {
        assert.ok(value.includes("{provider}"), language + " missing {provider} in " + key);
      }
    }
  }
});
