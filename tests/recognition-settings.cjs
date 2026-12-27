const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const read = file => require("node:fs").readFileSync(require.resolve("../src/ui/" + file), "utf8");
const html = read("settings/settings.html");
const model = "whisper-small-int8";

function page(settings, sttReadiness = "missing", speechModels = []) {
  const start = html.indexOf("function recognitionEditor(");
  const end = html.indexOf("async function load()", start);
  assert.ok(start >= 0 && end > start, "Voice must initialize the speech recognition control");
  const nodes = {}, sent = [], status = [], timers = new Set();
  const element = tag => ({
    tag, children: [], dataset: {}, focus() { document.activeElement = this; }, setAttribute(k, v) { this[k] = v; },
    append(...items) { this.children.push(...items); },
    replaceChildren(...items) {
      if (this.contains(document.activeElement)) document.activeElement = document.body;
      this.children = items;
    },
    contains(child) { return this === child || this.children.some(el => el.contains(child)); }
  });
  const $ = id => nodes[id] ??= element("div");
  const window = { ipc: { postMessage(raw) { sent.push(JSON.parse(raw)); } }, confirm: () => false };
  const document = { body: {}, addEventListener() {}, createElement: element };
  $("removemodelquestion").textContent = html.match(/id="removemodelquestion">([^<]+)/)?.[1];
  vm.runInNewContext(read("bridge.js"), { window, document });
  const init = vm.runInNewContext(html.slice(start, end) + "\nrecognitionEditor", {
    $, window, document, confirm: msg => window.confirm(msg), say: (...args) => status.push(args),
    setTimeout(fn) { timers.add(fn); return fn; }, clearTimeout(fn) { timers.delete(fn); }
  });
  init({ settings, defaults: { sttModelId: model }, sttReadiness, speechModels });
  const flatten = el => [el, ...(el.children || []).flatMap(flatten)];
  const list = () => flatten($("speechmodels"));
  const button = label => list().find(el => el.tag === "button" && el.textContent === label && !el.disabled);
  return { $, sent, status, window, list, button, timers, init, document };
}

const local = { sttProvider: "local", sttModelId: model };
const item = {id: model, version: 1, source: "https://test.invalid/model", bytes: 2000000,
  diskBytes: 4000000, license: "MIT", languages: "vi, en", status: "missing", selected: true};

test("OV-03 no approved model means no actions, and Gemini shows no catalog", () => {
  assert.equal(page({}).$("speechmodels").hidden, true);
  const f = page(local);
  assert.equal(f.$("speechmodels").hidden, false);
  assert.ok(f.list().some(el => el.textContent === "No speech models have been approved yet."));
  assert.ok(!f.list().some(el => el.tag === "button"));
  assert.equal(f.sent.length, 0);
  assert.equal(f.timers.size, 0);
});

test("OV-03 reopening during installation checks status locally until completion or replacement", async () => {
  const running = {...item, status:"installing"};
  const f = page(local, "installing", [running]);
  assert.ok(f.button("Cancel"));
  assert.equal(f.timers.size, 1);
  const update = [...f.timers][0]();
  assert.equal(f.sent[0].ch, "settings-speech-model-status");
  assert.deepEqual(f.sent[0].a, []);
  f.window.__resolve(f.sent[0].id, {busy:true});
  await update;
  assert.ok(f.button("Cancel"));
  assert.equal(f.timers.size, 1);
  const completed = [...f.timers][0]();
  assert.deepEqual(f.sent.map(x => x.ch), ["settings-speech-model-status", "settings-speech-model-status"]);
  f.window.__resolve(f.sent[1].id, {statuses:{[model]:"ready"}});
  await completed;
  assert.ok(f.list().some(el => el.textContent === item.source));
  assert.ok(f.list().some(el => el.textContent === "Selected"));
  assert.equal(f.$("sttstatus").textContent, "Model ready");
  assert.equal(f.timers.size, 0);
  const replaced = page(local, "installing", [running]);
  const old = [...replaced.timers][0];
  replaced.init({settings:{sttProvider:"gemini"}});
  await old();
  assert.equal(replaced.sent.length, 0);
  assert.equal(replaced.$("speechmodels").hidden, true);
});

test("OV-03 a delayed status poll cannot overwrite a cancellation result", async () => {
  const f = page(local, "installing", [{...item, status:"installing"}]);
  const poll = [...f.timers][0]();
  const cancel = f.button("Cancel").onclick();
  assert.deepEqual(f.sent.map(x => x.ch), ["settings-speech-model-status", "settings-speech-model"]);
  f.window.__resolve(f.sent[1].id, {ok:true, speechModels:[item]});
  await cancel;
  f.window.__resolve(f.sent[0].id, {statuses:{[model]:"ready"}});
  await poll;
  assert.equal(f.$("sttstatus").textContent, "Model not installed");
  assert.ok(f.button("Download"));
  assert.equal(f.timers.size, 0);
});

test("OV-03 shows terms and size before explicit download, supports retry and cancel", async () => {
  const f = page(local, "missing", [item]);
  const text = f.list().map(el => el.textContent).join(" ");
  for (const value of [item.source, item.license, item.version, "vi, en", "2 MB", "4 MB"])
    assert.ok(text.includes(value), value);
  assert.equal(f.sent.length, 0);
  f.button("Download").focus();
  const started = f.button("Download").onclick();
  assert.equal(f.timers.size, 0);
  assert.equal(f.sent[0].ch, "settings-speech-model");
  assert.deepEqual(f.sent[0].a, ["download", model, 1]);
  assert.ok(f.button("Cancel"));
  assert.equal(f.document.activeElement, f.button("Cancel"));
  f.window.__resolve(f.sent[0].id, {ok:false, speechModels:[item]});
  await started;
  assert.equal(f.status.at(-1)[1], false);
  const retry = f.button("Retry").onclick();
  const cancel = f.button("Cancel").onclick();
  assert.deepEqual(f.sent[1].a, ["retry", model, 1]);
  assert.deepEqual(f.sent[2].a, ["cancel", model, 1]);
  f.window.__resolve(f.sent[2].id, {ok:true, speechModels:[{...item, status:"installing"}]});
  await cancel;
  assert.ok(!f.button("Cancel"));
  f.window.__resolve(f.sent[1].id, {ok:false, cancelled:true, speechModels:[item]});
  await retry;
  assert.ok(f.button("Retry"));
  assert.deepEqual(f.status.at(-1), ["Cancelled.", true]);
  assert.equal(f.$("sttstatus").textContent, "Model not installed");
  assert.equal(f.$("stt").value, "local");
});

test("OV-03 a failed download is not a successful cancellation in either reply order", async () => {
  for (const workerFirst of [true, false]) {
    const f = page(local, "missing", [item]);
    const download = f.button("Download").onclick();
    const cancel = f.button("Cancel").onclick();
    for (const i of workerFirst ? [0, 1] : [1, 0]) {
      f.window.__resolve(f.sent[i].id, {ok:false, speechModels:[item]});
      await [download, cancel][i];
    }
    assert.deepEqual(f.status.at(-1), ["Could not update the speech model. Try again.", false]);
    assert.ok(f.button("Retry"));
  }
});

test("OV-03 select only verified replacements before removing the current model", async () => {
  const active = {...item, status:"ready"};
  const other = {...active, selected:false, id:"other"};
  for (const status of ["damaged", "incompatible", "missing", "installing"]) {
    assert.ok(!page(local, "ready", [active, {...other, status}]).button("Select"));
  }
  const f = page(local, "ready", [active, other]);
  f.window.confirm = () => true;
  await f.button("Remove").onclick();
  assert.equal(f.sent.length, 0);
  assert.equal(f.status.at(-1)[1], false);
  const select = f.button("Select").onclick();
  assert.deepEqual(f.sent[0].a, ["select", "other", 1]);
  const speechModels = [{...active, selected:false}, {...other, selected:true}];
  f.window.__resolve(f.sent[0].id, {ok:true, speechModels});
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(f.sent.length, 1, "selection already returned the updated model list");
  await select;
  const remove = f.button("Remove").onclick();
  assert.deepEqual(f.sent[1].a, ["remove", model, 1]);
  f.window.__resolve(f.sent[1].id, {ok:true, speechModels:[speechModels[1]]});
  await remove;
  assert.match(f.$("sttnote").textContent, /on this device/i);
});

test("OV-03 a partial removal can be retried without a download", async () => {
  const f = page(local, "ready", [{...item, status:"ready"}]);
  f.window.confirm = () => true;
  const first = f.button("Remove").onclick();
  f.window.__resolve(f.sent[0].id, {ok:false, speechModels:[{...item, status:"damaged"}]});
  await first;
  assert.equal(f.status.at(-1)[1], false);
  const retry = f.button("Remove").onclick();
  f.window.__resolve(f.sent[1].id, {ok:true, speechModels:[item]});
  await retry;
  assert.deepEqual(f.sent.map(r => r.a[0]), ["remove-selected", "remove-selected"]);
  assert.equal(f.$("stt").value, "local");
  assert.ok(!f.button("Remove"));
});

test("OV-03 removal without replacement needs consent and never switches to Gemini", async () => {
  const f = page(local, "ready", [{...item, status:"ready"}]);
  f.window.confirm = question => { assert.match(question, /remain unavailable/); return false; };
  await f.button("Remove").onclick();
  assert.equal(f.sent.length, 0);
  f.window.confirm = () => true;
  const remove = f.button("Remove").onclick();
  assert.deepEqual(f.sent[0].a, ["remove-selected", model, 1]);
  f.window.__resolve(f.sent[0].id, {ok:true, speechModels:[item]});
  await remove;
  assert.equal(f.$("stt").value, "local");
  assert.equal(f.$("sttstatus").textContent, "Model not installed");
  assert.ok(f.button("Download"));
  assert.equal(f.sent.length, 1);
});

test("OV-02 recognition defaults to Gemini and only explicit changes send an STT patch", async () => {
  const f = page({ provider: "ollama", ttsProvider: "system", voice: "test" });
  assert.equal(f.$("stt").value, "gemini");
  assert.equal(f.$("stt")["aria-describedby"], "voicenote");
  assert.equal(f.sent.length, 0);
  f.$("stt").value = "local";
  const done = f.$("stt").onchange();
  assert.equal(f.$("stt").disabled, true);
  const [request] = f.sent;
  assert.equal(request.ch, "settings-save");
  assert.deepEqual(request.a, [{sttProvider: "local", sttModelId: model}]);
  f.window.__resolve(request.id, {ok:true});
  await done;
  assert.equal(f.$("stt").disabled, false);
  assert.equal(f.$("voicenote").hidden, true);
  assert.equal(f.$("stt")["aria-describedby"], "sttstatus sttnote");
  assert.match(f.$("sttnote").textContent, /unavailable/i);
});

test("OV-02 local remains blocked after restart and failed Gemini reselection", async () => {
  const f = page({ sttProvider: "local", sttModelId: model });
  assert.equal(f.$("stt").value, "local");
  assert.equal(f.sent.length, 0);
  f.$("stt").value = "gemini";
  const done = f.$("stt").onchange();
  f.window.__resolve(f.sent[0].id, {ok:false});
  await done;
  assert.equal(f.$("stt").value, "local");
  assert.equal(f.$("voicenote").hidden, true);
  assert.equal(f.status.at(-1)[1], false);
});

test("OV-02 invalid preferences require an explicit choice, without a startup save", async () => {
  const f = page({ sttProvider: "invalid" });
  assert.equal(f.$("stt").value, "invalid");
  assert.equal(f.$("stt")["aria-describedby"], "sttnote");
  assert.equal(f.$("voicenote").hidden, true);
  assert.equal(f.sent.length, 0);
  f.$("stt").value = "gemini";
  const done = f.$("stt").onchange();
  assert.deepEqual(f.sent[0].a, [{sttProvider: "gemini", sttModelId: model}]);
  f.window.__resolve(f.sent[0].id, {ok:true});
  await done;
  assert.equal(f.$("voicenote").hidden, false);
});

test("OV-02 model states are distinct and reflect on-device readiness", () => {
  const statuses = ["missing", "installing", "ready", "damaged", "incompatible"].map(state => {
    const f = page({sttProvider: "local", sttModelId: model}, state);
    if (state === "ready") assert.match(f.$("sttnote").textContent, /on this device/i);
    else assert.match(f.$("sttnote").textContent, /unavailable/i);
    assert.equal(f.sent.length, 0);
    return f.$("sttstatus").textContent;
  });
  assert.equal(new Set(statuses).size, 5);
  assert.ok(html.includes('for="stt">Speech recognition'));
  assert.ok(html.includes('value="local">Local (on-device)'));
  assert.ok(html.includes("recognitionEditor(d);"));
});

test("OV-02, OV-03 and OV-04 recognition strings exist in every translated interface", () => {
  const keys = ["Speech recognition", "Playback engine", "Local (on-device)",
    "Source", "Download size", "Disk space required", "Languages", "License", "Selected",
    "Retry", "Select", "No speech models have been approved yet.",
    "Select another model before removing this one.", "Could not update the speech model. Try again.",
    "Remove the selected model? Local speech recognition will remain unavailable until you select a replacement.",
    "Installing model", "Damaged model", "Incompatible model",
    "Choose a valid speech recognition provider and model.",
    "Local speech recognition is unavailable. Download a speech model or select Gemini in Settings to use the microphone.",
    "Audio is transcribed on this device with the selected model. Your chosen AI provider still handles text requests.",
    "Google Gemini receives audio for dictation and voice commands. Orbit does not save the audio. Your chosen AI provider handles requests separately."];
  for (const language of ["ar", "de", "es", "fa", "fr", "tr", "zh"]) {
    const table = new Map(require("../data/i18n/" + language + ".json").exact);
    for (const key of keys) assert.ok(table.get(key), language + " " + key);
  }
});

test("OV-03 replaces an incompatible revision without deleting the old bundle first", async () => {
  const old = {...item, status:"incompatible", version:2};
  const f = page(local, "incompatible", [old]);
  assert.ok(f.button("Download"));
  const request = f.button("Download").onclick();
  assert.deepEqual(f.sent[0].a, ["download", model, 2]);
  f.window.__resolve(f.sent[0].id, {ok:false, speechModels:[old]});
  await request;
  assert.ok(f.button("Retry"));
  assert.equal(f.$("sttstatus").textContent, "Incompatible model");
});
