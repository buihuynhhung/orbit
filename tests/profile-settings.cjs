const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const read = file => require("node:fs").readFileSync(require.resolve("../src/ui/" + file), "utf8");

function draft() {
  const html = read("settings/settings.html");
  assert.match(html, /id="tab-profiles" aria-controls="p-profiles"/);
  const start = html.indexOf("function profileDraft(");
  const end = html.indexOf("function profileEditor(", start);
  assert.ok(start >= 0 && end > start);
  const saved = { enabled: false, profiles: [
    { id: "a", name: "Editor", applications: ["Code.exe"], actionIds: ["fix", "review"] }
  ] };
  const create = vm.runInNewContext(html.slice(start, end) + "\nprofileDraft", { MAX_RING: 12 });
  return { saved, model: create(saved, "windows") };
}

test("profile draft duplicates only actions and moves an app only after confirmation", () => {
  const { model, saved } = draft();
  const copy = model.create("b", model.data.profiles[0]);
  assert.equal(copy.applications.length, 0);
  assert.deepEqual([...copy.actionIds], ["fix", "review"]);
  assert.equal(model.assign(copy, " code ").id, "a");
  assert.equal(copy.applications.length, 0);
  model.assign(copy, "code", true);
  assert.equal(model.data.profiles[0].applications.length, 0);
  assert.deepEqual([...copy.applications], ["code"]);
  assert.deepEqual(saved.profiles[0].applications, ["Code.exe"]);
  assert.equal(saved.profiles.length, 1);
});

test("profile order, removal, action cap and Cancel are isolated from saved settings", () => {
  const { model, saved } = draft();
  const p = model.data.profiles[0];
  model.move(p, 1, 0);
  assert.deepEqual([...p.actionIds], ["review", "fix"]);
  model.add(p, "fix");
  for (let i = 0; i < 12; i++) model.add(p, "custom" + i);
  assert.equal(p.actionIds.length, 12);
  assert.equal(new Set(p.actionIds).size, 12);
  model.data.profiles.splice(0, 1);
  model.reset();
  assert.deepEqual(JSON.parse(JSON.stringify(model.data)), saved);
});

test("profile save sends a partial patch and keeps the draft after failure", async () => {
  const { model } = draft();
  model.data.enabled = true;
  model.data.profiles[0].name = "Work";
  const r = await model.save(async patch => {
    assert.deepEqual(Object.keys(patch), ["contextProfiles"]);
    return { ok: false, error: "failed" };
  });
  assert.equal(r.ok, false);
  assert.equal(model.data.profiles[0].name, "Work");
  await model.save(async patch => ({ ok: true, contextProfiles: patch.contextProfiles }));
  model.data.profiles[0].name = "discard";
  model.reset();
  assert.equal(model.data.profiles[0].name, "Work");
});

test("program picker requests names only through Settings IPC", async () => {
  const window = { ipc: { postMessage(raw) {
    const { ch, id, a } = JSON.parse(raw);
    assert.equal(ch, "settings-profile-apps");
    assert.deepEqual(a, []);
    window.__resolve(id, ["editor"]);
  } } };
  vm.runInNewContext(read("bridge.js"), { window, document: { addEventListener() {} } });
  assert.deepEqual(await window.orbit.profileApps(), ["editor"]);
});

test("Actions autosave removes obsolete references without committing a profile draft", () => {
  const { model, saved } = draft();
  const edited = model.data.profiles[0];
  edited.name = "Renamed";
  const latest = JSON.parse(JSON.stringify(saved));
  latest.profiles[0].actionIds = ["fix"];
  model.updateSaved(latest, new Set(["fix"]));
  assert.deepEqual([...edited.actionIds], ["fix"]);
  assert.equal(edited.name, "Renamed");
  model.reset();
  assert.equal(model.data.profiles[0].name, "Editor");
  assert.deepEqual([...model.data.profiles[0].actionIds], ["fix"]);
});

test("a localized template starts a fresh editable profile without app assignments", async () => {
  const { model, saved } = draft();
  const template = { name: "Programmation", actionIds: ["explain", "fix", "simplify", "translate", "examples"] };
  const original = JSON.stringify(template);
  const p = model.create("first", template, template.name);
  assert.equal(p.name, template.name);
  assert.equal(p.applications.length, 0);
  assert.deepEqual([...p.actionIds], template.actionIds);
  p.name = "Work";
  model.move(p, 1, 0);
  model.add(p, "review");
  assert.equal(JSON.stringify(template), original);
  model.reset();
  assert.deepEqual(JSON.parse(JSON.stringify(model.data)), saved);

  const next = model.create("second", template, template.name);
  assert.deepEqual([...next.actionIds], template.actionIds);
  next.name = "Work";
  model.move(next, 1, 0);
  model.add(next, "review");
  await model.save(async patch => {
    assert.deepEqual(Object.keys(patch), ["contextProfiles"]);
    const data = JSON.parse(JSON.stringify(patch.contextProfiles));
    assert.equal(data.enabled, false);
    assert.deepEqual(data.profiles[0], saved.profiles[0]);
    assert.deepEqual(data.profiles[1], {
      id: "second", name: "Work", applications: [],
      actionIds: ["fix", "explain", "simplify", "translate", "examples", "review"]
    });
    return { ok: true, contextProfiles: data };
  });
});
