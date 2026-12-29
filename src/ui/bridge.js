// Stands in for Orbit's preload: the same `window.orbit` surface the windows already call, carried over WebView2 messages.
(() => {
  const listeners = {};
  const pending = new Map();
  let next = 0;
  const on = (ch) => (cb) => {
    (listeners[ch] = listeners[ch] || []).push(cb);
  };
  // Slots are a rendering detail. Resolve them against the displayed menu, then
  // pass the native host only the invocation and stable parent/child IDs.
  let menu, menuDone = false, popup, badge, badgeDone = false;
  const captureStates = new Set(["Reading selection…", "Selection", "No selection",
    "Selection unavailable or protected", "Screen text"]);
  const smartIcons = new Map([
    ["@ask", '<path d="M5 4h14a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2h-8l-6 4v-4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2Z"/><path d="M10 9a2 2 0 1 1 3 1.7l-1 .7M12 14h.01"/>'],
    ["@write", '<path d="m4 16 12-12a2.8 2.8 0 0 1 4 4L8 20l-5 1Z M14 6l4 4M13 20h8"/>'],
    ["@more", '<circle cx="5" cy="12" r="1.5"/><circle cx="12" cy="12" r="1.5"/><circle cx="19" cy="12" r="1.5"/>'],
    ["@back", '<path d="M20 12H4m7-7-7 7 7 7"/>']
  ]);
  let touched = false, firstPoint;
  const touchMenu = () => {
    if (!menu || menuDone || touched || !captureStates.has(menu.capture)) return;
    touched = true;
    send("ring-touch");
  };
  // A press begun on one action or card must not activate another on release.
  let surface, pressed, reordered = false;
  const watchPress = () => {
    document.addEventListener("pointermove", e => {
      reordered = false;
      if (touched || !menu || !captureStates.has(menu.capture)) return;
      firstPoint ??= [e.clientX, e.clientY];
      if (Math.hypot(e.movementX, e.movementY) >= 4 ||
          Math.hypot(e.clientX - firstPoint[0], e.clientY - firstPoint[1]) >= 4) touchMenu();
    }, true);
    document.addEventListener("pointerdown", () => { pressed = surface; touchMenu(); }, true);
    const check = e => {
      if (pressed !== undefined && pressed !== surface && (e.detail || e.type === "contextmenu")) {
        e.preventDefault();
        e.stopImmediatePropagation();
      }
      pressed = undefined;
    };
    document.addEventListener("click", check, true);
    document.addEventListener("contextmenu", check, true);
  };
  const scope = ch => ch.startsWith("ring-") ? menu?.invocation
    : ch.startsWith("popup-") ? popup : ch.startsWith("badge-") ? badge : undefined;
  const post = (ch, a, id) => window.ipc.postMessage(JSON.stringify({ ch, a, id, invocation: scope(ch) }));
  const send = (ch, ...a) => post(ch, a);
  const call = (ch, ...a) =>
    new Promise((resolve) => {
      const id = ++next;
      pending.set(id, resolve);
      post(ch, a, id);
    });
  window.__emit = (ch, payload) => {
    if (ch === "menu-state" || ch === "popup-state" || ch === "badge-show") {
      const id = payload?.invocation;
      if (!Number.isSafeInteger(id) || id < 0) return;
      if (surface === undefined) watchPress();
      if (ch === "menu-state") {
        if (!Array.isArray(payload.actions) || id === 0) return;
        if (payload.reveal) {
          if (menu && id <= menu.invocation) return;
          menuDone = false;
          firstPoint = undefined;
          touched = false;
        } else if (id !== menu?.invocation || menuDone) return;
        menu = payload;
        const order = JSON.stringify([id, menu.actions.map(a => [a.id, a.subs?.map(s => s.id)])]);
        reordered = !menu.reveal && (reordered || surface !== order);
        surface = order;
      } else if (ch === "popup-state") {
        if (id <= popup) return;
        popup = id;
        surface = id;
      } else {
        if (id <= badge) return;
        badge = id;
        badgeDone = false;
        surface = id;
      }
    } else if (ch === "ring-release") {
      if (!menu || menuDone || payload !== menu.invocation) return;
      // Selection capture may have moved another action under a stationary pointer.
      if (reordered) return window.orbit.ringDismiss();
    } else if (ch === "popup-partial" || ch === "replace-blocked" || ch === "popup-edit" || ch === "review-clear") {
      if (popup === undefined || payload?.invocation !== popup) return;
      if (ch === "popup-edit") {
        payload = payload.editing;
        if (typeof payload !== "boolean") return;
      } else if (ch !== "review-clear") {
        payload = ch === "popup-partial" ? payload.text : payload.reason;
        if (typeof payload !== "string") return;
      }
    }
    (listeners[ch] || []).forEach((f) => f(payload));
  };
  const ringAction = (ch, index, sub, review) => {
    if (!menu || menuDone || !Number.isInteger(index)) return;
    const action = menu.actions[index];
    if (!action?.id || (sub != null && (!Number.isInteger(sub) || !action.subs?.[sub]?.id))) return;
    if (ch === "ring-pick") menuDone = true;
    send(ch, action.id, sub == null ? null : action.subs[sub].id, ...(review ? [true] : []));
  };
  const badgeAction = (ch, ...a) => {
    if (badge === undefined || badgeDone) return;
    badgeDone = true;
    send(ch, ...a);
  };
  window.__resolve = (id, value) => {
    const r = pending.get(id);
    pending.delete(id);
    if (r) r(value);
  };
  window.orbit = {
    onState: cb => {
      const status = document.getElementById("capture");
      const labels = new Map(ui.exact);
      on("menu-state")(state => {
        const smart = captureStates.has(state.capture);
        const text = smart ? labels.get(state.capture) ?? state.capture : "";
        if (status.textContent !== text) status.textContent = text;
        status.hidden = !smart;
        if (!smart) return cb(state);
        const actions = state.actions.map(a => {
          if (!smartIcons.has(a.id)) return a;
          const icon = smartIcons.get(a.id);
          return { ...a, label: labels.get(a.label) ?? a.label,
            icon: ui.rtl && a.id === "@back" ? '<g transform="translate(24 0) scale(-1 1)">' + icon + "</g>" : icon };
        });
        // Rust adds a 44 DIP status row below the normal menu bounds.
        cb({ ...state, actions, captureHeight: 44 });
      });
    },
    onBadge: on("badge-show"),
    badgeOpen: () => badgeAction("badge-open"),
    badgeRun: (review = false) => badgeAction("badge-run", review),
    badgeHover: (inside) => send("badge-hover", inside),
    onPopup: on("popup-state"),
    onPopupPartial: on("popup-partial"),
    onReplaceBlocked: on("replace-blocked"),
    onPopupEdit: on("popup-edit"),
    popupCopy: () => call("popup-copy"),
    popupCancel: () => send("popup-cancel"),
    popupSend: (id) => send("popup-send", id),
    popupReview: (id, sendOnce, omit) => sendOnce && Array.isArray(omit)
      ? send("popup-review", id, true, omit)
      : send("popup-review", id, sendOnce),
    onReviewClear: on("review-clear"),
    popupSettings: () => send("popup-settings"),
    popupAsk: () => send("popup-ask"),
    popupFollowUp: (q, review = false) => send("popup-followup", q, review),
    popupHover: (inside) => send("popup-hover", inside),
    popupExpand: (open) => send("popup-expand", open),
    popupSize: (h) => send("popup-size", h),
    popupGrab: (kind) => send("popup-grab", kind),
    popupStyle: (s) => send("popup-style", s),
    getSettings: () => call("settings-get"),
    speechModelStatus: () => call("settings-speech-model-status"),
    profileApps: () => call("settings-profile-apps"),
    approvedDestinations: () => call("settings-destinations"),
    revokeDestination: (host) => call("settings-revoke", "one", host),
    revokeAllDestinations: () => call("settings-revoke", "all", true),
    mcpStatus: () => call("mcp-status"),
    mcpConnect: (serverId) => call("mcp-connect", serverId),
    mcpDisconnect: (serverId) => call("mcp-disconnect", serverId),
    mcpRevokeTool: (serverId, toolName) => call("mcp-revoke", serverId, toolName),
    mcpRevokeServer: (serverId) => call("mcp-revoke", serverId),
    mcpSetKey: (serverId, key) => call("mcp-key-set", serverId, key),
    mcpClearKey: (serverId) => call("mcp-key-clear", serverId),
    chatMcpStatus: () => call("mcp-chat-status"),
    chatMcpCall: (serverId, toolName, args) => call("mcp-call", serverId, toolName, args),
    chatMcpDecide: (callId, token, approve, serverId, toolName, args) => call("mcp-call-decide", callId, token, approve, serverId, toolName, args),
    chatMcpCancel: (callId) => call("mcp-call-cancel", callId),
    onMcpState: on("mcp-state"),
    onChatToolStep: on("mcp-chat-step"),
    onMcpCallDone: on("mcp-call-done"),
    saveSettings: (s) => call("settings-save", s),
    speechModel: (action, id, version) => call("settings-speech-model", action, id, version),
    setKey: (p, k) => call("settings-key-set", p, k),
    clearKey: (p) => call("settings-key-clear", p),
    testConnection: (p, m) => call("settings-test", p, m),
    ollamaStatus: () => call("ollama-status"),
    ollamaPull: (m) => send("ollama-pull", m),
    ollamaPullCancel: () => send("ollama-pull-cancel"),
    listModels: (u) => call("settings-models", u),
    speakTest: (v, r, p) => call("settings-speak-test", v, r, p),
    listTtsVoices: (p) => call("settings-tts-voices", p),
    updateStatus: () => call("settings-update-status"),
    updateCheck: () => call("settings-update-check"),
    updateOpen: () => send("settings-update-open"),
    clearHistory: () => call("settings-history-clear"),
    listHistory: () => call("settings-history-list"),
    deleteHistory: (at) => call("settings-history-delete", at),
    clearChatHistory: () => call("settings-chat-history-clear"),
    showTutorial: () => send("tutorial-show"),
    onTutorial: on("tutorial-start"),
    onTutorialNext: on("tutorial-next"),
    tutorialDone: () => send("tutorial-done"),
    chatInfo: () => call("chat-info"),
    onChatInfo: on("chat-info"),
    chatModels: () => call("chat-models"),
    chatModelsRefresh: (providerId) => call("chat-models-refresh", providerId),
    chatSelect: (providerId, model) => call("chat-select", providerId, model),
    chatSelectDefault: () => call("chat-select-default"),
    chatNew: () => send("chat-new"),
    chatTemp: () => send("chat-temp"),
    chatHistoryList: (query = "") => call("chat-history-list", query),
    chatHistoryOpen: (id) => call("chat-history-open", id),
    chatHistoryRename: (id, title) => call("chat-history-rename", id, title),
    chatHistoryPin: (id, pinned) => call("chat-history-pin", id, pinned),
    chatHistoryDelete: (id) => call("chat-history-delete", id),
    chatHistoryClear: () => call("chat-history-clear"),
    onChatHistoryUpdated: on("chat-history-updated"),
    onChatHistoryError: on("chat-history-error"),
    onChatReview: on("chat-review"),
    chatSend: (id, messages, shown, review = false, transferMode = null, tools = null) =>
      tools ? send("chat-send", id, messages, shown, review, transferMode, tools) : transferMode
        ? send("chat-send", id, messages, shown, review, transferMode)
        : send("chat-send", id, messages, shown, review),
    chatStop: () => send("chat-stop"),
    chatScreen: (id) => send("chat-screen", id),
    onChatAttach: on("chat-attach"),
    chatDictate: (id) => send("chat-dictate", id),
    chatDictateStop: (id) => send("chat-dictate-stop", id),
    chatDictateCancel: (id) => send("chat-dictate-cancel", id),
    onChatDictation: on("chat-dictation"),
    chatCopy: (text) => call("chat-copy", text),
    chatClose: () => send("chat-close"),
    chatSettings: () => send("chat-settings"),
    onChatDelta: on("chat-delta"),
    onChatDone: on("chat-done"),
    onChatStopped: on("chat-stopped"),
    onChatError: on("chat-error"),
    onChatFocus: on("chat-focus"),
    onChatLoad: on("chat-load"),
    onSpeech: on("speech-play"),
    onSpeechAudio: (cb) => on("speech-audio")((p) => {
      const bin = atob(p.data);
      const bytes = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
      cb({ data: bytes, last: p.last, hz: p.hz, job: p.job });
    }),
    onSpeechStop: on("speech-stop"),
    speechStarted: (job) => send("speech-started", { job }),
    speechStopped: (job) => send("speech-stopped", { job }),
    speechDone: (res) => send("speech-done", res),
    regionDone: (drag) => send("region-done", drag),
    regionCancel: () => send("region-cancel"),
    submitManual: (t, option) => typeof option === "boolean" ? send("manual-submit", t, option) : send("manual-submit", t),
    cancelManual: () => send("manual-cancel"),
    ringHover: (index, sub) => ringAction("ring-hover", index, sub),
    ringPick: (index, sub, review = false) => ringAction("ring-pick", index, sub, review),
    ringDismiss: () => {
      if (!menu || menuDone) return;
      menuDone = true;
      send("ring-dismiss");
    },
    // A callback from a detached page must not resolve its old slot in the new menu.
    menuItemEvents: el => (type, fn) => el.addEventListener(type, e => {
      if (el.isConnected) fn(e);
    }),
    // Sub-options of the highlighted action (#133), shared by the Stack, Arc and Dock. The page draws one (make, which also
    // places it) and says what a highlight shows (label); this keeps which one is highlighted or under the pointer.
    subMenu: ({ make, label }) => {
      const m = { on: -1, under: -1, key: "", parent: -1, els: [] };
      m.select = (k) => {
        m.on = k;
        m.els.forEach((el, j) => el.classList.toggle("on", j === k));
        if (label) label(k);
      };
      m.reset = () => (m.key = "");
      m.show = (actions, i) => {
        const a = actions[i], key = a ? a.id + ":" + i : "";
        if (key === m.key) return false; // same group: keys move inside it, nothing is redrawn
        m.els.forEach((el) => el.remove());
        Object.assign(m, { key, parent: i, on: -1, under: -1 });
        const subs = (a && a.subs) || [];
        m.els = subs.map((b, k) => {
          const el = make(b, k, subs.length, i);
          el.setAttribute("role", "menuitem");
          el.setAttribute("aria-label", b.label);
          const listen = window.orbit.menuItemEvents(el);
          listen("pointermove", () => { if (k !== m.on) { m.select(k); window.orbit.ringHover(m.parent, k); } });
          listen("pointerenter", () => (m.under = k));
          listen("pointerleave", () => { if (m.under === k) m.under = -1; });
          listen("click", (e) => { e.stopPropagation(); if (e.button === 0) window.orbit.ringPick(m.parent, k, e.ctrlKey); });
          return el;
        });
        return true;
      };
      return m;
    },
    onRelease: on("ring-release"),
  };

  // Bundled Vazirmatn font: injected only for the Persian (`fa`) interface.
  const injectFont = () => {
    const b64 = window.__ORBIT_FONT_B64;
    if (!b64 || !document.head || document.getElementById("orbit-font")) return;
    const src = 'url("data:font/woff2;base64,' + b64 + '") format("woff2")';
    const css =
      '@font-face{font-family:"OrbitVazirmatn";src:' + src + ';font-weight:100 900;font-style:normal;font-display:swap;}' +
      ':root[lang="fa"]{--font:"OrbitVazirmatn","Vazirmatn","Segoe UI Variable Text","Segoe UI Variable","Segoe UI",system-ui,sans-serif;}';
    const style = document.createElement("style");
    style.id = "orbit-font";
    style.textContent = css;
    document.head.appendChild(style);
  };

  document.addEventListener("DOMContentLoaded", () => {
    const badge = document.getElementById("orbit-badge");
    if (!badge) return;
    // Split badge: the mark opens the menu; the label half (and a right-click anywhere on it) runs the action Rust picked
    // for the selection (word: Translate, sentence: Explain, paragraph: Summarize).
    const go = document.getElementById("orbit-badge-go");
    document.getElementById("orbit-badge-btn").addEventListener("click", () => window.orbit.badgeOpen());
    go.addEventListener("click", (e) => window.orbit.badgeRun(e.ctrlKey));
    badge.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      window.orbit.badgeRun(e.ctrlKey);
    });
    badge.addEventListener("mouseenter", () => window.orbit.badgeHover(true));
    badge.addEventListener("mouseleave", () => window.orbit.badgeHover(false));
    document.addEventListener("contextmenu", (e) => e.preventDefault());
    window.orbit.onBadge((p) => {
      if (p && p.label) go.textContent = p.label;
      badge.classList.remove("in");
      badge.getBoundingClientRect();
      badge.classList.add("in");
    });
  });

  // Interface translation, as Orbit's preload did it: exact English text first, then "{x}" patterns.
  // English (and anything unknown) is left exactly as written; on Linux it has a few entries for texts that name Windows.
  const ui = window.__UI || { lang: "en", rtl: false, exact: [], patterns: [] };
  if (ui.lang !== "en" || ui.exact.length) {
    const exact = new Map(ui.exact);
    const patterns = ui.patterns.map((p) => ({ re: new RegExp(p.src, "s"), to: p.to, slots: p.slots }));
    const tx = (text) => {
      const t = text.trim();
      if (!t) return text;
      const hit = exact.get(t);
      if (hit !== undefined) return text.replace(t, hit);
      for (const p of patterns) {
        const m = p.re.exec(t);
        if (!m) continue;
        const got = {};
        p.slots.forEach((n, i) => (got[n] = tx(m[i + 1])));
        return text.replace(t, p.to.replace(/\{(\w+)\}/g, (_x, k) => got[k] ?? ""));
      }
      return text;
    };
    const ATTRS = ["placeholder", "aria-label", "title", "alt"];
    const SKIP = new Set(["SCRIPT", "STYLE", "TEXTAREA"]);
    const walk = (n) => {
      if (n.nodeType === Node.TEXT_NODE) {
        if (n.parentElement && n.parentElement.closest("[data-notr]")) return; // chat messages are content, never interface text
        const v = n.nodeValue || "";
        const out = tx(v);
        if (out !== v) n.nodeValue = out;
        return;
      }
      if (n.nodeType !== Node.ELEMENT_NODE) return;
      if (n.hasAttribute("data-notr")) return;
      for (const a of ATTRS) {
        const v = n.getAttribute(a);
        if (v) {
          const out = tx(v);
          if (out !== v) n.setAttribute(a, out);
        }
      }
      if (!SKIP.has(n.tagName)) n.childNodes.forEach(walk); // a textarea's text is the user's, its placeholder is interface
    };
    document.addEventListener("DOMContentLoaded", () => {
      document.documentElement.lang = ui.lang;
      if (ui.rtl) document.documentElement.dir = "rtl";
      if (ui.lang === "fa") injectFont();
      walk(document.documentElement);
      new MutationObserver((records) => {
        for (const r of records) {
          if (r.type === "childList") r.addedNodes.forEach(walk);
          else if (r.type === "characterData") walk(r.target);
          else if (r.target instanceof Element) walk(r.target);
        }
      }).observe(document.documentElement, { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ATTRS });
    });
  }
})();
