const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const read = file => require("node:fs").readFileSync(require.resolve("../src/ui/" + file), "utf8");

test("Privacy uses the existing sharing switches and has three preview choices", () => {
  const html = read("settings/settings.html");
  assert.match(html, /id="tab-privacy" aria-controls="p-privacy"/);
  for (const id of ["sharectx", "seewindow"]) assert.equal(html.split('id="' + id + '"').length, 2);
  const group = html.match(/<fieldset [^>]*id="requestpreview"[^>]*>([\s\S]*?)<\/fieldset>/)[1];
  assert.deepEqual([...group.matchAll(/name="requestPreview" value="(.*?)"/g)].map(m => m[1]), ["always", "standard", "accept"]);
  assert.match(group, /value="standard" checked/);
  const advanced = html.match(/<details id="privacyadvanced">([\s\S]*?)<\/details>/)[1];
  for (const id of ["privacycontrols", "exclusionfields", "destinations"]) assert.ok(advanced.includes('id="' + id + '"'));
});

test("Privacy saves only the selected mode and restores the last saved radio on failure", async () => {
  const html = read("settings/settings.html");
  const elements = ["always", "standard", "accept"].map(value => ({value}));
  const group = {elements};
  const writes = [];
  const window = {orbit: {saveSettings: async patch => {
    writes.push(JSON.stringify(patch));
    return {ok: writes.length === 1};
  }}};
  const source = html.slice(html.indexOf("  const previewOptions ="), html.indexOf("  // Only an explicit recognition change"));
  vm.runInNewContext(source, {window, $: id => id === "requestpreview" ? group : {hidden:true}, say() {}});
  await group.onchange({target:elements[2]});
  await group.onchange({target:elements[0]});
  assert.deepEqual(writes.map(raw => JSON.parse(raw)), [{requestPreview:"accept"}, {requestPreview:"always"}]);
  assert.deepEqual(elements.map(e => e.checked), [false, false, true]);
  assert.equal(group.disabled, false);
});

test("Privacy bridge separates listing, one host and confirmed revoke-all", async () => {
  const messages = [];
  const window = { ipc: { postMessage: raw => messages.push(JSON.parse(raw)) } };
  const bridge = read("bridge.js");
  vm.runInNewContext(bridge, {window, document: { addEventListener() {} }});
  const api = window.orbit;
  for (const [invoke, channel, args] of [
    [() => api.approvedDestinations(), "settings-destinations", []],
    [() => api.revokeDestination("localhost:1234"), "settings-revoke", ["one","localhost:1234"]],
    [() => api.revokeAllDestinations(), "settings-revoke", ["all",true]]
  ]) {
    const response = invoke();
    const {ch,a,id} = messages.shift();
    assert.equal(ch, channel);
    assert.deepEqual(a,args);
    window.__resolve(id,{ok:false});
    assert.equal((await response).ok,false);
  }
});
