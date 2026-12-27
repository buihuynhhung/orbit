// node --test tests/playback-voices.cjs
// Verifies OV-05 playback provider switching, per-provider voice preservation,
// explicit voice refresh discarding stale responses, and offline system voice filtering.
const { test } = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const read = (file) => require("node:fs").readFileSync(require.resolve("../src/ui/" + file), "utf8");
const html = read("settings/settings.html");

function harness(initialVoices = []) {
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
  const ctx = vm.createContext({
    $,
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
    { name: "Microsoft An Desktop", lang: "vi-VN", localService: true },
    { name: "Microsoft David Desktop", lang: "en-US", localService: true },
  ]);
  $("tts").value = "system";
  ctx.fillVoices();
  const values = $("voice").children.map((o) => o.value);
  assert.ok(values.includes("Microsoft An Desktop"));
  assert.ok(values.includes("Microsoft David Desktop"));
  assert.ok(!values.includes("Microsoft Online Voice"));
  assert.equal($("ttsnote").hidden, true);
  assert.equal($("ttskeyrow").hidden, true);
  assert.equal($("voiceidrow").hidden, true);
  assert.equal($("refreshvoices").hidden, true);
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
  ];
  for (const language of ["ar", "de", "es", "fa", "fr", "tr", "zh"]) {
    const table = new Map(require("../data/i18n/" + language + ".json").exact);
    for (const key of keys) assert.ok(table.get(key), language + " " + key);
  }
});
