// Run with node --test tests/control-model-settings.cjs. No desktop or provider.
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");

const html = fs.readFileSync(require.resolve("../src/ui/settings/settings.html"), "utf8");
const start = html.indexOf("function controlModelEditor(");
const end = html.indexOf("let getControlModel", start);

const PROVIDERS = [
  { id: "anthropic", label: "Anthropic", defaultModel: "claude-haiku-5-5", keyless: false },
  { id: "gemini", label: "Google Gemini", defaultModel: "gemini-flash-lite-latest", keyless: false },
  { id: "openai", label: "OpenAI", defaultModel: "gpt-6-luna", keyless: false },
  { id: "ollama", label: "Ollama (local)", defaultModel: "qwen3.5:4b", keyless: true },
  { id: "custom", label: "Custom", defaultModel: "", keyless: false },
];

function createEditor(settings = {}, hasKey = { gemini: true }) {
  assert.ok(start >= 0 && end > start, "Settings must define controlModelEditor");
  const nodes = {};
  const element = (tag) => ({
    tag,
    value: "",
    placeholder: "",
    textContent: "",
    hidden: false,
    children: [],
    replaceChildren(...items) { this.children = items; },
  });
  const $ = (id) => (nodes[id] ??= element(id === "agentprovider" ? "select" : "div"));
  $("provider").value = "anthropic";
  $("model").value = "chat-model";
  const document = { createElement: element };
  const saves = [];
  const save = () => saves.push({ ...api.values() });
  const editor = vm.runInNewContext(html.slice(start, end) + "\ncontrolModelEditor", { $, document, save, later: save });
  const api = editor({ settings, providers: PROVIDERS, hasKey });
  return { $, api, saves };
}

test("changing only the control provider or model triggers auto-save without saving on load", () => {
  const { $, saves } = createEditor({ agentProvider: "gemini", agentModel: "gemini-test" });
  assert.deepEqual(saves, []);
  $("agentprovider").value = "ollama";
  $("agentprovider").onchange();
  assert.deepEqual(saves, [{ agentProvider: "ollama", agentModel: "" }]);
  $("agentmodel").value = "local:4b";
  $("agentmodel").oninput();
  assert.deepEqual(saves[1], { agentProvider: "ollama", agentModel: "local:4b" });
});

test("populates providers, placeholders, and keeps chat controls untouched", () => {
  const { $, api } = createEditor({ agentProvider: "gemini", agentModel: "" }, { gemini: true });
  assert.deepEqual($("agentprovider").children.map((o) => o.value), PROVIDERS.map((p) => p.id));
  assert.equal($("agentmodel").placeholder, "gemini-flash-lite-latest");
  assert.equal($("agentmodelnoterow").hidden, true);
  assert.equal($("provider").value, "anthropic");
  assert.equal($("model").value, "chat-model");
  assert.deepEqual({ ...api.values() }, { agentProvider: "gemini", agentModel: "" });
});

test("shows notes for missing key, Ollama, and Custom and returns only agent fields", () => {
  const { $, api } = createEditor({ agentProvider: "openai", agentModel: "<img onerror=1>" }, { gemini: true });
  assert.equal($("agentmodel").value, "<img onerror=1>");
  assert.equal($("agentmodelnoterow").hidden, false);
  assert.equal($("agentmodelnote").textContent, "No API key for this provider yet. Add it under AI provider.");
  assert.equal($("agentmodel").placeholder, "gpt-6-luna");

  $("agentprovider").value = "ollama";
  $("agentprovider").onchange();
  assert.equal($("agentmodelnoterow").hidden, false);
  assert.equal($("agentmodelnote").textContent, "Runs on this computer. Screenshots are sent only if the model supports images.");
  assert.equal($("agentmodel").placeholder, "qwen3.5:4b");

  $("agentprovider").value = "custom";
  $("agentprovider").onchange();
  assert.equal($("agentmodelnoterow").hidden, false);
  assert.equal($("agentmodelnote").textContent, "Uses the Custom server address under AI provider. Reads app controls only, never screenshots.");
  assert.equal($("agentmodel").placeholder, "Load models, or type a name");

  assert.deepEqual({ ...api.values() }, { agentProvider: "custom", agentModel: "" });
  assert.equal($("provider").value, "anthropic");
  assert.equal($("model").value, "chat-model");
});
