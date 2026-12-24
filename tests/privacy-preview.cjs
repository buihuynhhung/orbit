const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const bridge = require("node:fs").readFileSync(require.resolve("../src/ui/bridge.js"), "utf8");

test("PC-05 sends omission IDs without sending or accepting replacement content", () => {
  const events = [];
  const window = { ipc: { postMessage: raw => events.push(JSON.parse(raw)) } };
  vm.runInNewContext(bridge, {window, document: {addEventListener() {}}});
  window.orbit.popupReview(21, true, ["app","file:1","history:0"]);
  assert.deepEqual(events, [{ch:"popup-review",a:[21,true,["app","file:1","history:0"]]}]);
});

test("review sends only an ID and decision and preserves the route and panel session", () => {
  const events = [];
  const window = { ipc: { postMessage: raw => events.push(JSON.parse(raw)) } };
  vm.runInNewContext(bridge, {window, document: {addEventListener() {}}});
  const api = window.orbit;
  api.ringPick(1, 2, true);
  api.ringPick(3);
  api.popupReview(17, false, "injected");
  api.popupReview(18, true, "injected");
  api.popupFollowUp("question", true);
  api.chatSend(5, [], {route:"local"}, true);
  api.companionAsk(6, [], true, 9, true);
  assert.deepEqual(events, [
    {ch:"ring-pick", a:[1,2,true]}, {ch:"ring-pick", a:[3,null]},
    {ch:"popup-review", a:[17,false]}, {ch:"popup-review", a:[18,true]},
    {ch:"popup-followup", a:["question",true]},
    {ch:"chat-send", a:[5,[],{route:"local"},true]},
    {ch:"companion-ask", a:[6,[],true,9,true]}
  ]);
});
