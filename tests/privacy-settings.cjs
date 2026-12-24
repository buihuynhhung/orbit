const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const read = file => require("node:fs").readFileSync(require.resolve("../src/ui/" + file), "utf8");

test("Privacy uses the existing sharing switches and has three preview choices", () => {
  const html = read("settings/settings.html");
  assert.match(html, /id="tab-privacy" aria-controls="p-privacy"/);
  for (const id of ["sharectx", "seewindow"]) assert.equal(html.split('id="' + id + '"').length, 2);
  const select = html.match(/<select id="requestpreview"[^>]*>([\s\S]*?)<\/select>/)[1];
  assert.deepEqual([...select.matchAll(/value="(.*?)"/g)].map(m => m[1]), ["standard", "remote", "always"]);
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
