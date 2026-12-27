// Run with node --test tests/mcp-settings.cjs. No desktop or provider.
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");

const html = fs.readFileSync(require.resolve("../src/ui/settings/settings.html"), "utf8");
const start = html.indexOf("function mcpSlug(");
const end = html.indexOf("load().then(checkModel);", start);

function createEl(tag = "div") {
  return {
    tag,
    value: "",
    type: "",
    placeholder: "",
    autocomplete: "",
    textContent: "",
    hidden: false,
    disabled: false,
    checked: false,
    className: "",
    dataset: {},
    attrs: {},
    children: [],
    setAttribute(k, v) { this.attrs[k] = v; },
    replaceChildren(...items) { this.children = items; },
    append(...items) { this.children.push(...items); },
  };
}

function setup({ initial = { servers: [] }, status = { servers: [] }, apiOverrides = {} } = {}) {
  assert.ok(start >= 0 && end > start, "Settings must define mcpSettingsController");
  const nodes = {};
  const $ = (id) => (nodes[id] ??= createEl());
  const document = { createElement: createEl };
  const calls = [];
  const api = {
    saveSettings: async (patch) => {
      calls.push(["saveSettings", patch]);
      return { ok: true, mcp: patch.mcp, mcpStatus: status };
    },
    mcpConnect: async (id) => { calls.push(["mcpConnect", id]); return { ok: true, mcpStatus: status }; },
    mcpDisconnect: async (id) => { calls.push(["mcpDisconnect", id]); return { ok: true, mcpStatus: status }; },
    mcpRevokeServer: async (id) => {
      calls.push(["mcpRevokeServer", id]);
      return { ok: true, mcp: { servers: initial.servers.map(s => s.id === id ? { ...s, toolPermissions: {} } : s) }, mcpStatus: status };
    },
    mcpSetKey: async (id, key) => { calls.push(["mcpSetKey", id, key]); return { ok: true, mcpStatus: { servers: [{ id, status: "disconnected", tools: [], hasKey: true }] } }; },
    mcpClearKey: async (id) => { calls.push(["mcpClearKey", id]); return { ok: true, mcpStatus: { servers: [{ id, status: "disconnected", tools: [], hasKey: false }] } }; },
    mcpStatus: async () => status,
    ...apiOverrides,
  };
  const notes = [];
  const controllerFn = vm.runInNewContext(html.slice(start, end) + "\nmcpSettingsController", { $, document, JSON });
  const ctrl = controllerFn({ initial, status, api, notify: (m, ok) => notes.push([m, ok]) });
  return { $, ctrl, calls, notes };
}

test("MCP settings tab exists and stays separate from Privacy and About", () => {
  assert.match(html, /id="tab-mcp" aria-controls="p-mcp"/);
  assert.match(html, /id="p-mcp" role="tabpanel"/);
});

test("adding a server persists normalized config and isolates permissions per server", async () => {
  const { $, ctrl, calls } = setup();
  assert.equal($("mcpempty").hidden, false);
  $("mcpname").value = "Notes A";
  $("mcpurl").value = "http://127.0.0.1:9001/mcp";
  $("mcptimeout").value = "25";
  $("mcpenabled").checked = true;
  await $("mcpsave").onclick();

  assert.equal(calls[0][0], "saveSettings");
  assert.deepEqual(JSON.parse(JSON.stringify(calls[0][1].mcp.servers)), [{
    id: "notes-a",
    name: "Notes A",
    url: "http://127.0.0.1:9001/mcp",
    timeoutSecs: 25,
    enabled: true,
    toolPermissions: {},
  }]);
  assert.equal(ctrl.getConfig().servers.length, 1);
  assert.equal($("mcpempty").hidden, true);
});

test("failed save keeps previous config and surfaces error", async () => {
  const initial = {
    servers: [{ id: "srv-a", name: "Server A", url: "http://127.0.0.1:9001/mcp", enabled: true, timeoutSecs: 30, toolPermissions: {} }],
  };
  const { $, ctrl } = setup({
    initial,
    apiOverrides: {
      saveSettings: async () => ({ ok: false, error: "Disk write failed." }),
    },
  });
  $("mcpname").value = "Server B";
  $("mcpurl").value = "http://127.0.0.1:9002/mcp";
  $("mcptimeout").value = "30";
  $("mcpenabled").checked = true;
  await $("mcpsave").onclick();

  assert.equal($("mcperror").textContent, "Disk write failed.");
  assert.equal(ctrl.getConfig().servers.length, 1);
});

test("server key save clears input immediately and never exposes token text", async () => {
  const initial = {
    servers: [{ id: "srv-a", name: "Server A", url: "http://127.0.0.1:9001/mcp", enabled: true, timeoutSecs: 30, toolPermissions: { write_note: "ask" } }],
  };
  const status = {
    servers: [{
      id: "srv-a",
      local: true,
      hasKey: false,
      status: "connected",
      tools: [{ name: "write_note", description: "Write", readOnly: false, destructive: false, allowed: true }],
    }],
  };
  const { $, calls } = setup({ initial, status });
  const card = $("mcpservers").children[0];
  const keyRow = card.children[2];
  const keyInp = keyRow.children[0];
  const saveKeyBtn = keyRow.children[1];
  keyInp.value = "sk-mcp-token-secret";
  await saveKeyBtn.onclick();

  assert.deepEqual(calls[0], ["mcpSetKey", "srv-a", "sk-mcp-token-secret"]);
  assert.equal(keyInp.value, "");
  assert.ok(!JSON.stringify($("mcpservers")).includes("sk-mcp-token-secret"));

  const revokeBtn = card.children[3].children[2];
  await revokeBtn.onclick();
  assert.deepEqual(calls[1], ["mcpRevokeServer", "srv-a"]);
});
