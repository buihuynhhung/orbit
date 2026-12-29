const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const bridge = require("node:fs").readFileSync(require.resolve("../src/ui/bridge.js"), "utf8");

test("PC-05 sends omission IDs without sending or accepting replacement content", () => {
  const events = [];
  const window = { ipc: { postMessage: raw => events.push(JSON.parse(raw)) } };
  vm.runInNewContext(bridge, {window, document: {addEventListener() {}}});
  window.__emit("popup-state", {invocation:5});
  window.orbit.popupReview(21, true, ["app","file:1","history:0"]);
  assert.deepEqual(events, [{ch:"popup-review",invocation:5,a:[21,true,["app","file:1","history:0"]]}]);
});

test("review sends only an ID and decision and preserves the route and panel session", () => {
  const events = [];
  const window = { ipc: { postMessage: raw => events.push(JSON.parse(raw)) } };
  vm.runInNewContext(bridge, {window, document: {addEventListener() {}}});
  const api = window.orbit;
  window.__emit("menu-state", {invocation:4, reveal:true, actions:[{id:"fix",subs:[{id:"short"}]}]});
  api.ringPick(0, 0, true);
  window.__emit("popup-state", {invocation:5});
  api.popupReview(17, false, "injected");
  api.popupReview(18, true, "injected");
  api.popupFollowUp("question", true);
  api.chatSend(5, [], {route:"local"}, true);
  api.companionAsk(6, [], true, 9, true);
  assert.deepEqual(events, [
    {ch:"ring-pick", invocation:4, a:["fix","short",true]},
    {ch:"popup-review", invocation:5, a:[17,false]}, {ch:"popup-review", invocation:5, a:[18,true]},
    {ch:"popup-followup", invocation:5, a:["question",true]},
    {ch:"chat-send", a:[5,[],{route:"local"},true]},
    {ch:"companion-ask", a:[6,[],true,9,true]}
  ]);
});
