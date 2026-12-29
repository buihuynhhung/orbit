const assert = require("node:assert/strict");
const fs = require("node:fs");
const test = require("node:test");
const vm = require("node:vm");
const html = fs.readFileSync(require.resolve("../src/ui/settings/settings.html"), "utf8");

test("Smart Ring is an accessible opt-in beside the menu style and persists across partial saves", () => {
  assert.match(html, /for="smartring">Smart Ring/);
  assert.match(html, /id="smartring" class="switch" type="checkbox" role="switch" aria-checked="false" \/>/);
  const control = { setAttribute(name, value) { this[name] = value; } };
  const changes = [];
  const page = vm.createContext({
    $: id => { assert.equal(id, "smartring"); return control; },
    d: { settings: {} },
    save() { changes.push(vm.runInContext("({" + patch + "}).smartRing", page)); }
  });
  const init = html.slice(html.indexOf('    $("smartring").checked ='), html.indexOf('    $("menuscale").value = d.settings.menuScale;'));
  const patch = html.match(/smartRing: \$\("smartring"\)\.checked,/)[0];
  vm.runInContext(html.slice(html.indexOf('  $("smartring").onchange'), html.indexOf('  $("menuscale").oninput')), page);
  for (const value of [undefined, false, "true", true]) {
    page.d.settings.smartRing = value;
    vm.runInContext(init, page);
    assert.equal(control.checked, value === true);
    assert.equal(control["aria-checked"], String(value === true));
  }
  assert.deepEqual(changes, []);
  for (const value of [false, true]) {
    control.checked = value;
    control.onchange();
    assert.equal(control["aria-checked"], String(value));
  }
  assert.deepEqual(changes, [false, true]);
});

test("Smart Ring action, composer and capture strings are available in every translated UI", () => {
  const keys = ["Smart Ring", "Show up to four suggested actions and open More for the rest", "Smart Ring must be on or off.",
    "Reading selection…", "Selection", "No selection", "Selection unavailable or protected", "Screen text",
    "Ask", "Write", "More", "Back", "Ask a question", "Describe what to write", "Use selected text", "Use screen text"];
  for (const lang of ["ar", "de", "es", "fa", "fr", "tr", "zh"]) {
    const { exact } = require("../data/i18n/" + lang + ".json");
    for (const key of keys) {
      const entries = exact.filter(([source]) => source === key);
      assert.equal(entries.length, 1, lang + " " + key);
      assert.ok(entries[0][1].trim().length);
    }
  }
});
