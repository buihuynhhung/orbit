const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const page = require("node:fs").readFileSync(require.resolve("../src/ui/settings/settings.html"), "utf8");

test("exclusions save only identifiers and preserve the list on failure", async () => {
  const start = page.indexOf("function exclusionList(");
  const end = page.indexOf("function exclusionEditor(", start);
  assert.ok(start >= 0 && end > start);
  const create = vm.runInNewContext(page.slice(start,end) + "\nexclusionList");
  const saved = ["Editor"];
  const writes = [];
  let ok = false;
  const model = create(saved, async patch => { writes.push(patch); return {ok}; });
  assert.equal(await model.add("private/path"), false);
  assert.equal(writes.length,0);
  assert.equal(await model.remove("Editor"), false);
  assert.deepEqual([...model.apps],saved);
  ok = true;
  assert.equal(await model.add(" Talk.app "),true);
  assert.deepEqual(Object.keys(writes.at(-1)),["excludedApps"]);
  assert.deepEqual([...model.apps],["Editor","Talk.app"]);
  assert.equal(await model.remove("Editor"),true);
  assert.deepEqual([...model.apps],["Talk.app"]);
  assert.deepEqual(saved,["Editor"]);
});
