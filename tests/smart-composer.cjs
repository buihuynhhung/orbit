const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const read = name => require("node:fs").readFileSync(require.resolve("../src/ui/" + name), "utf8");

function open(mode, reference) {
  const html = read("manual-input/manual.html").replace("{{mode}}", mode).replace("{{reference}}", reference);
  const events = [], nodes = {};
  const document = {
    addEventListener() {},
    getElementById(id) {
      return nodes[id] ??= { hidden: true, checked: false, value: "", setAttribute(k, v) { this[k] = v; },
        addEventListener(k, f) { this[k] = f; } };
    }
  };
  const window = { ipc: { postMessage: msg => events.push(JSON.parse(msg)) } };
  const page = vm.createContext({ document, window });
  vm.runInContext(read("bridge.js"), page);
  vm.runInContext(html.split("<script>")[1].split("</script>")[0], page);
  return { events, nodes };
}

test("typed composer starts blank, requires opt-in and submits only once", () => {
  for (const mode of ["ask", "write"]) for (const ref of ["", "selection", "screen"]) {
    const { events, nodes } = open(mode, ref);
    assert.equal(nodes.t.value, "");
    assert.equal(nodes.attach.hidden, !ref);
    assert.equal(nodes.include.checked, false);
    nodes.t.value = "synthetic";
    nodes.t.keydown({key: "Enter", ctrlKey: true, repeat: true, preventDefault() {}});
    assert.deepEqual(events, []);
    nodes.go.onclick();
    nodes.go.onclick();
    assert.deepEqual(events, [{ ch: "manual-submit", a: ["synthetic", false] }]);
    const next = open(mode, ref);
    next.nodes.include.checked = true;
    next.nodes.t.value = "second";
    next.nodes.go.onclick();
    assert.deepEqual(next.events[0].a, ["second", !!ref]);
  }
});
test("manual cancellation is terminal and legacy submissions keep the original shape", () => {
  const {events,nodes} = open("write", "");
  nodes.cancel.onclick();
  nodes.t.value = "late";
  nodes.go.onclick();
  assert.deepEqual(events, [{ch:"manual-cancel",a:[]}]);
  const old = open("", "");
  old.nodes.t.value = "typed";
  old.nodes.go.onclick();
  assert.deepEqual(old.events, [{ch:"manual-submit",a:["typed"]}]);
});
