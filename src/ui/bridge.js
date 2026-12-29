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
    onCompanion: on("companion-set"),
    companionOpen: () => send("companion-open"),
    companionPanel: () => send("companion-panel"),
    companionPanelClose: () => send("companion-panel-close"),
    companionPanelSize: (h) => send("companion-panel-size", h),
    companionVoice: (action, session, token) => send("companion-voice", action, session, token),
    onCompanionVoice: on("companion-voice"),
    companionType: () => send("companion-type"),
    companionAsk: (id, messages, see, session, review = false) => send("companion-ask", id, messages, see, session, review),
    companionStop: (id) => send("companion-stop", id),
    companionCopy: (text) => send("companion-copy", text),
    companionContinue: (messages) => send("companion-continue", messages),
    companionTypeInto: (id) => send("companion-type-into", id),
    companionOpenLink: (id) => send("companion-open-link", id),
    companionShowMe: (id) => send("companion-show-me", id),
    companionInsert: (id) => send("companion-insert", id),
    onCompanionSpot: on("companion-spot"),
    onCompanionTyped: on("companion-typed"),
    companionSay: (what) => send("companion-say", what),
    companionQuiet: () => send("companion-quiet"),
    onCompanionTyping: on("companion-typing"),
    onCompanionDelta: on("companion-delta"),
    onCompanionDone: on("companion-done"),
    onCompanionStopped: on("companion-stopped"),
    onCompanionError: on("companion-error"),
    companionChat: () => send("companion-chat"),
    companionHide: () => send("companion-hide"),
    companionMove: (dx, dy) => send("companion-move", dx, dy),
    companionDrop: () => send("companion-drop"),
    companionImage: (dataUrl) => call("companion-image", dataUrl),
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
    onCompanionEnabled: on("companion-enabled"),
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
    chatAct: (task) => send("chat-act", task),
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
    agentPause: () => send("agent-pause"),
    agentResume: () => send("agent-resume"),
    agentApprove: () => send("agent-approve"),
    agentCancel: () => send("agent-cancel"),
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

  // Fork: the companion in a corner of the screen. Click opens its chat panel, double-click opens the chat window, a drag moves
  // the window (deltas in physical pixels), right-click hides it until the tray shows it again. It has moods (thinking, happy,
  // sad, asleep after a while with nothing to do, perked up under the pointer) and says a few words in a speech bubble.
  document.addEventListener("DOMContentLoaded", () => {
    const c = document.getElementById("orbit-companion");
    if (!c) return;
    const img = document.getElementById("skin-custom");
    const root = document.documentElement.style;
    const bubble = document.getElementById("bubble");
    const say = bubble.querySelector(".say");
    const sub = bubble.querySelector(".sub");
    const panel = document.getElementById("panel");
    const plog = document.getElementById("p-log");
    const hint = document.getElementById("p-hint");
    const input = document.getElementById("p-input");
    const SLEEP_MS = 5 * 60 * 1000;
    const MAX_MESSAGES = 12; // orbit_core::companion::PANEL_MAX_MESSAGES
    let down = null;
    let dragging = false;
    let clickTimer = null;
    let greeted = false;
    let quietTimer = 0;
    let moodTimer = 0;
    let sleepTimer = 0;
    let panelOpen = false;
    let thinking = false;

    // ---- moods ----
    const MOODS = ["happy", "sad", "sleep"];
    const setMood = (m, ms) => {
      clearTimeout(moodTimer);
      MOODS.forEach((k) => c.classList.toggle(k, k === m));
      if (m && ms) moodTimer = setTimeout(() => setMood(null), ms);
    };
    const asleep = () => c.classList.contains("sleep");
    const awake = () => {
      clearTimeout(sleepTimer);
      sleepTimer = setTimeout(() => {
        if (!panelOpen && !thinking && !down) setMood("sleep");
        else awake();
      }, SLEEP_MS);
    };

    // ---- speech bubble ----
    const greeting = () => {
      const h = new Date().getHours();
      if (h >= 5 && h < 12) return "Good morning!";
      if (h >= 12 && h < 18) return "Good afternoon!";
      if (h >= 18 && h < 23) return "Good evening!";
      return "Working late?";
    };
    const SAY = {
      greet: () => [greeting(), "Click me to ask anything.", "happy", 5000],
      done: () => ["Done!", "", "happy", 2200],
      error: () => ["That did not work.", "The card says why.", "sad", 3500],
      hello: () => ["I'm here!", "Click me if you need anything.", "happy", 3000],
    };
    const quiet = () => {
      clearTimeout(quietTimer);
      if (!bubble.classList.contains("show")) return;
      bubble.classList.remove("show");
      window.orbit.companionQuiet();
    };
    const speak = (what) => {
      const s = SAY[what];
      if (!s) return;
      const [line, more, mood, ms] = s();
      say.textContent = line;
      sub.textContent = more;
      setMood(mood, Math.min(ms, 2600));
      bubble.classList.remove("show");
      bubble.getBoundingClientRect();
      bubble.classList.add("show");
      clearTimeout(quietTimer);
      quietTimer = setTimeout(quiet, ms);
    };
    bubble.addEventListener("click", quiet);

    // ---- pointer on the character ----
    c.addEventListener("pointerenter", () => {
      c.classList.add("hover");
      if (asleep()) {
        setMood(null);
        if (!panelOpen) window.orbit.companionSay("hello");
      }
      awake();
    });
    c.addEventListener("pointerleave", () => c.classList.remove("hover"));
    c.addEventListener("pointerdown", (e) => {
      if (e.button !== 0) return;
      down = { x: e.screenX, y: e.screenY };
      dragging = false;
      c.setPointerCapture(e.pointerId);
    });
    c.addEventListener("pointermove", (e) => {
      if (!down) return;
      const dx = e.screenX - down.x;
      const dy = e.screenY - down.y;
      if (!dragging && Math.hypot(dx, dy) < 4) return;
      dragging = true;
      c.classList.add("drag");
      const r = window.devicePixelRatio || 1;
      window.orbit.companionMove(Math.round(dx * r), Math.round(dy * r));
      down = { x: e.screenX, y: e.screenY };
    });
    c.addEventListener("pointerup", () => {
      if (!down) return;
      down = null;
      c.classList.remove("drag");
      awake();
      if (dragging) {
        dragging = false;
        window.orbit.companionDrop();
        return;
      }
      if (clickTimer) {
        clearTimeout(clickTimer);
        clickTimer = null;
        window.orbit.companionChat();
      } else {
        clickTimer = setTimeout(() => {
          clickTimer = null;
          window.orbit.companionPanel();
        }, 260);
      }
    });
    c.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      window.orbit.companionHide();
    });
    document.addEventListener("contextmenu", (e) => e.preventDefault());

    // ---- the chat panel ----
    let history = [];
    let live = null;
    let turn = 0;
    let session = 0;
    let voice = null;
    let target = null; // the app the panel opened over: { app, blocked, browser, see }
    // FK-10: with "Let the companion see the window" on, each question carries a picture of that window. The chip says so;
    // its × keeps the picture back until the panel opens again.
    let seeOff = false;
    const seeChip = document.getElementById("p-see");
    const seeOn = () => !!(target && target.see) && !seeOff;
    const syncSee = () => {
      seeChip.hidden = !!voice || !seeOn();
      if (target) document.getElementById("p-see-t").textContent = "Looking at " + target.app;
    };
    let typeBtn = null;
    // A command in an answer gets a button that types it into that app (never with Enter: the user checks it and runs it).
    // With "Run commands without asking" on, Rust runs it at once (`auto`) and the row says so; a risky one waits (`held`).
    // A link opens in a new tab of the browser the panel opened over (or the default browser), on a click or at once.
    const where = () => (target && target.browser && !target.blocked ? target.app : "your browser");
    const offerLink = (after, p) => {
      const row = document.createElement("div");
      row.className = "row typerow";
      const b = document.createElement("button");
      b.type = "button";
      b.className = "type";
      b.dataset.kind = "link";
      if (p.auto) {
        b.disabled = true;
        b.textContent = "Opening in " + where() + "…";
        typeBtn = b;
      } else {
        b.textContent = "Open in " + where();
        b.addEventListener("click", () => {
          if (b.disabled) return;
          typeBtn = b;
          b.disabled = true;
          b.textContent = "Opening…";
          window.orbit.companionOpenLink(p.id);
        });
      }
      row.appendChild(b);
      after.after(row);
    };
    const offerCommand = (after, p) => {
      if (p.link) return offerLink(after, p);
      const cmd = p.command;
      if (!cmd || !target) return;
      const row = document.createElement("div");
      row.className = "row typerow";
      const b = document.createElement("button");
      b.type = "button";
      b.className = "type";
      if (p.auto) {
        b.disabled = true;
        b.textContent = "Running in " + target.app + "…";
        typeBtn = b;
      } else {
        b.textContent = "Type into " + target.app;
        if (target.blocked) {
          b.disabled = true;
          b.title = "This app runs as administrator, so Orbit cannot type into it.";
        }
        b.addEventListener("click", () => {
          if (b.disabled) return;
          typeBtn = b;
          b.disabled = true;
          b.textContent = "Typing…";
          window.orbit.companionTypeInto(p.id);
        });
      }
      row.appendChild(b);
      if (p.held) {
        const n = document.createElement("span");
        n.className = "held";
        n.textContent = "This command can change or delete things, so it waits for you.";
        row.appendChild(n);
      }
      after.after(row);
    };
    // FK-10: a suggested chat reply goes into the chat's message box on a click, never sent: the user presses Enter.
    const offerReply = (after, id) => {
      if (!target) return;
      const row = document.createElement("div");
      row.className = "row typerow";
      const b = document.createElement("button");
      b.type = "button";
      b.className = "type";
      b.dataset.kind = "reply";
      b.textContent = "Insert into " + target.app;
      if (target.blocked) {
        b.disabled = true;
        b.title = "This app runs as administrator, so Orbit cannot type into it.";
      }
      b.addEventListener("click", () => {
        if (b.disabled) return;
        typeBtn = b;
        b.disabled = true;
        b.textContent = "Typing…";
        window.orbit.companionInsert(id);
      });
      row.appendChild(b);
      after.after(row);
    };
    // FK-10: the frame shows by itself when the answer ends; this button shows it again.
    let spotBtn = null;
    const offerPoint = (after, id) => {
      const row = document.createElement("div");
      row.className = "row typerow";
      const b = document.createElement("button");
      b.type = "button";
      b.className = "type";
      b.textContent = "Show me where";
      b.addEventListener("click", () => {
        if (!b.disabled) window.orbit.companionShowMe(id);
      });
      spotBtn = b;
      row.appendChild(b);
      after.after(row);
    };
    const msgEl = (role, text) => {
      const m = document.createElement("div");
      m.className = "pm " + role;
      if (!role.includes("error")) m.setAttribute("data-notr", ""); // chat messages are content; our own error is interface text
      m.textContent = text;
      plog.appendChild(m);
      return m;
    };
    // A finished answer: fenced code shows as a code box (its language line dropped), the rest as plain text.
    // FK-10: the answer's last "Point: <name> (x%, y%)" line is for Orbit, which draws a frame there; the panel hides it.
    const unpointed = (text) => text.replace(/\n?[ \t]*\**Point:\**[^\n]*\s*$/, "");
    const render = (el, text) => {
      el.replaceChildren();
      unpointed(text).split("```").forEach((part, i) => {
        if (i % 2 === 0) {
          if (part.trim()) el.appendChild(document.createTextNode(part.replace(/^\n+|\n+$/g, "")));
          return;
        }
        const nl = part.indexOf("\n");
        const body = nl >= 0 && !part.slice(0, nl).trim().includes(" ") && part.slice(nl + 1).trim() ? part.slice(nl + 1) : part;
        const code = document.createElement("code");
        code.className = "blk";
        code.textContent = body.trim();
        el.appendChild(code);
      });
    };
    const measure = () => {
      if (!panelOpen) return;
      // The natural height: every shown part at full size (the log at its whole length), the gaps, the padding and the tail.
      const parts = [...panel.querySelector(".pin").children].filter((el) => !el.hidden);
      const inner = parts.reduce((n, el) => n + (el === plog || el.id === "v-details" ? el.scrollHeight : el.offsetHeight), 0);
      window.orbit.companionPanelSize(inner + 6 * (parts.length - 1) + 20 + 18);
    };
    const toBottom = () => { plog.scrollTop = plog.scrollHeight; };
    const setBusy = (on) => {
      document.getElementById("p-voice").hidden = on || !!voice;
      document.getElementById("p-send").hidden = on;
      document.getElementById("p-preview").hidden = on;
      document.getElementById("p-stop").hidden = !on;
    };
    const syncEmpty = () => {
      const empty = !history.length && !live;
      hint.hidden = !!voice || !empty;
      plog.hidden = !!voice || empty;
      document.getElementById("p-more").hidden = !!voice || empty || !!live;
    };
    const finish = () => {
      live = null;
      setBusy(false);
      syncEmpty();
      measure();
      toBottom();
    };
    const clearActions = () => {
      typeBtn = spotBtn = null;
      plog.querySelectorAll(".typerow").forEach((row) => row.remove());
    };
    // Voice has a separate, ephemeral transcript. It never enters history, command
    // rendering, Continue in chat, or the window-sharing path of a typed question.
    const v = (name) => document.getElementById("v-" + name);
    const voiceButton = document.getElementById("p-voice");
    const voiceLabels = {
      requesting: "Waiting", preview: "Voice", waiting: "Waiting", listening: "Listening",
      processing: "Thinking", speaking: "Speaking", muted: "Muted", idle: "Done",
      error: "Voice session ended. Check your microphone, models and voice settings.",
    };
    const voiceCommand = (action) => window.orbit.companionVoice(action, session, voice.token);
    const showVoice = () => {
      const state = voice?.state;
      const preview = state === "preview";
      const done = state === "error" || state === "idle";
      const active = voice && !preview && !done && state !== "requesting";
      voiceButton.hidden = !!voice || !!live;
      voiceButton.setAttribute("aria-expanded", String(!!voice));
      document.getElementById("p-options").hidden = !!voice;
      document.getElementById("p-form").hidden = !!voice;
      syncSee();
      syncEmpty();
      v("status").hidden = v("details").hidden = v("controls").hidden = !voice;
      v("mode").hidden = !active;
      v("status").textContent = voice?.message || voiceLabels[state] || "";
      v("status").classList.toggle("recording", state === "listening");
      v("routes").hidden = v("start").hidden = !preview;
      v("mute").hidden = !active;
      v("mute").textContent = voice?.muted ? "Unmute" : "Mute";
      v("interrupt").hidden = state !== "processing" && state !== "speaking";
      v("end").textContent = done ? "Done" : active ? "End" : "Cancel";
      measure();
      // The translation observer may wrap controls onto a second line.
      if (voice && ui.lang !== "en") window.requestAnimationFrame(measure);
    };
    const leaveVoice = () => {
      voice = null;
      for (const name of ["question", "answer", "recognition", "chat", "playback"]) v(name).textContent = "";
      showVoice();
    };
    voiceButton.addEventListener("click", () => {
      if (!panelOpen || live || voice) return;
      clearActions();
      voice = { state: "requesting", token: "" };
      showVoice();
      voiceCommand("preview");
    });
    for (const mode of ["single", "continuous"]) {
      v(mode).addEventListener("click", () => {
        if (voice?.state !== "preview" || voice.ending) return;
        voice.state = "waiting";
        v("mode").textContent = mode === "single" ? "Single turn" : "Continuous";
        showVoice();
        voiceCommand(mode);
      });
    }
    v("mute").addEventListener("click", () => {
      if (voice && !voice.ending && !v("mute").hidden) voiceCommand(voice.muted ? "unmute" : "mute");
    });
    v("interrupt").addEventListener("click", () => {
      if (voice && !voice.ending && !v("interrupt").hidden) voiceCommand("interrupt");
    });
    v("end").addEventListener("click", () => {
      if (!voice) return;
      if (voice.state !== "idle" && voice.state !== "error") {
        voiceCommand("end");
        if (voice.token) {
          // Keep the mic indicator visible until the host confirms shutdown.
          voice.ending = true;
          return;
        }
      }
      leaveVoice();
    });
    window.orbit.onCompanionVoice((p) => {
      if (!panelOpen || !voice || p?.session !== session || !Object.hasOwn(voiceLabels, p.state)) return;
      if (voice.state === "error" || voice.state === "idle") return;
      if (voice.state === "requesting") {
        if (p.state === "preview") {
          if (![p.token, p.recognition, p.chat, p.playback].every(s => typeof s === "string" && s.trim())) return;
          voice.token = p.token;
          for (const name of ["recognition", "chat", "playback"]) v(name).textContent = p[name];
        } else if (p.state !== "error") return;
      } else if (p.token !== voice.token || p.state === "preview" || p.state === "requesting") return;
      if (voice.ending && p.state === "idle") return leaveVoice();
      voice.state = p.state;
      voice.message = p.state === "error" ? p.message : "";
      voice.muted = p.state === "muted" || !!p.muted;
      if (typeof p.question === "string") {
        v("question").textContent = p.question;
        v("answer").textContent = "";
        v("details").scrollTop = 0;
      }
      if (typeof p.answer === "string") v("answer").textContent = p.answer;
      showVoice();
    });
    const ask = (review = false) => {
      const text = input.value.trim();
      if (!text || live || voice || !panelOpen) return;
      clearActions();
      plog.querySelectorAll(".pm.error").forEach((m) => m.remove());
      // Restore the oldest pair if the host rejects this turn (e.g. destination changed).
      const dropped = history.length > MAX_MESSAGES - 2 ? history.splice(0, 2) : [];
      history.push({ role: "user", content: text });
      const u = msgEl("user", text);
      const a = msgEl("assistant typing", "");
      live = { id: ++turn, u, a, text: "", typed: input.value, dropped };
      input.value = "";
      setBusy(true);
      syncEmpty();
      measure();
      toBottom();
      window.orbit.companionAsk(live.id, history, seeOn(), session, review);
    };
    const undo = () => {
      if (!live) return;
      live.u.remove();
      live.a.remove();
      history.pop();
      history.unshift(...live.dropped);
      input.value = live.typed;
    };
    document.getElementById("p-form").addEventListener("submit", (e) => {
      e.preventDefault();
      ask();
    });
    document.getElementById("p-preview").onclick = () => ask(true);
    input.addEventListener("pointerdown", () => window.orbit.companionType());
    input.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && e.ctrlKey && !e.isComposing) { e.preventDefault(); ask(true); }
      if (e.key === "Escape") {
        e.preventDefault();
        window.orbit.companionPanelClose();
      }
    });
    document.getElementById("p-see-x").addEventListener("click", () => {
      send("companion-unshare");
      seeOff = true;
      syncSee();
      measure();
    });
    document.getElementById("p-stop").addEventListener("click", () => {
      if (!live) return;
      live.stopping = true;
      window.orbit.companionStop(live.id);
    });
    document.getElementById("p-close").addEventListener("click", () => window.orbit.companionPanelClose());
    document.getElementById("p-sel").addEventListener("click", () => window.orbit.companionOpen());
    document.getElementById("p-chat").addEventListener("click", () => window.orbit.companionChat());
    document.getElementById("p-copy").addEventListener("click", () => {
      const last = [...history].reverse().find((m) => m.role === "assistant");
      if (last) window.orbit.companionCopy(unpointed(last.content));
    });
    document.getElementById("p-cont").addEventListener("click", () => {
      if (history.length && !live) window.orbit.companionContinue(history);
    });
    document.getElementById("p-new").addEventListener("click", () => {
      send("companion-new", session);
      clearActions();
      history = [];
      live = null;
      plog.replaceChildren();
      finish();
    });
    window.orbit.onCompanionTyped((p) => {
      if (!typeBtn || p.id !== turn) return;
      const b = typeBtn;
      typeBtn = null;
      if (p && p.ran && b.dataset.kind === "link") b.textContent = "Opened in " + where() + ".";
      else if (p && p.ran) b.textContent = "Ran in " + (target ? target.app : "") + ".";
      else if (p && p.ok) b.textContent = b.dataset.kind === "reply" ? "Inserted. Check it, then press Enter." : "Typed. Check it, then press Enter.";
      else {
        b.disabled = false;
        const app = target ? target.app : "";
        b.textContent = b.dataset.kind === "link" ? "Open in " + where() : b.dataset.kind === "reply" ? "Insert into " + app : "Type into " + app;
        b.title = "Click the app first, then try again.";
      }
      measure();
    });
    window.orbit.onCompanionTyping((on) => {
      if (on && voice) v("end").focus();
      else if (on) input.focus();
      else input.blur();
    });
    window.orbit.onCompanionDelta((p) => {
      if (!live || live.stopping || p.id !== live.id) return;
      live.text = p.text;
      live.a.textContent = unpointed(p.text);
      measure();
      toBottom();
    });
    window.orbit.onCompanionDone((p) => {
      if (!live || live.stopping || p.id !== live.id) return;
      live.a.classList.remove("typing");
      render(live.a, p.text);
      history.push({ role: "assistant", content: p.text });
      offerCommand(live.a, p);
      if (p.reply) offerReply(live.a, p.id);
      if (p.point) offerPoint(live.a, p.id);
      finish();
    });
    window.orbit.onCompanionSpot((p) => {
      if (!spotBtn || p.id !== turn) return;
      spotBtn.disabled = !p.ok;
      spotBtn.textContent = p.ok ? "Show me where" : "Could not find it on screen.";
    });
    window.orbit.onCompanionStopped((p) => {
      if (!live || p.id !== live.id) return;
      if (live.text) {
        live.a.classList.remove("typing");
        history.push({ role: "assistant", content: live.text });
      } else {
        undo();
        if (p.launched) input.value = "";
      }
      finish();
    });
    window.orbit.onCompanionError((p) => {
      if (!live || live.stopping || p.id !== live.id) return;
      undo();
      msgEl("assistant error", p.message);
      finish();
      hint.hidden = true;
      plog.hidden = false;
      measure();
      toBottom();
    });

    // ---- from Rust ----
    window.orbit.onCompanion((p) => {
      if (!p) return;
      if (p.stopSharing) { seeOff = true; syncSee(); }
      if (p.skin) c.dataset.skin = p.skin === "custom" && !p.image ? "robot" : p.skin;
      if (p.image !== undefined) img.src = p.image || "";
      if (p.state !== undefined) {
        thinking = p.state === "thinking";
        c.classList.toggle("thinking", thinking);
        if (thinking) setMood(null);
        awake();
      }
      if (p.mood) setMood(p.mood, 2600);
      if (p.pop) {
        c.classList.remove("pop");
        c.getBoundingClientRect();
        c.classList.add("pop");
      }
      if (p.layout) {
        const l = p.layout;
        root.setProperty("--size", l.size + "px");
        root.setProperty("--cx", l.cx + "px");
        root.setProperty("--cy", l.cy + "px");
        root.setProperty("--bx", l.bx + "px");
        root.setProperty("--by", l.by + "px");
        root.setProperty("--bw", l.bw + "px");
        root.setProperty("--bh", l.bh + "px");
        root.setProperty("--tail", l.tail + "px");
        bubble.classList.toggle("below", !!l.below);
        panel.classList.toggle("below", !!l.below);
      }
      if (p.target !== undefined) {
        if (voice && session !== p.session) leaveVoice();
        session = p.session;
        turn = session;
        target = p.target;
        seeOff = false;
        syncSee();
      }
      if (p.panel !== undefined) {
        const was = panelOpen;
        panelOpen = !!p.panel;
        if (was && !panelOpen) {
          if (voice) leaveVoice();
          clearActions();
          undo();
          finish();
        }
        panel.classList.toggle("show", panelOpen);
        if (panelOpen) {
          setMood(null);
          clearTimeout(quietTimer);
          bubble.classList.remove("show");
          syncEmpty();
          if (!was) {
            measure();
            toBottom();
          }
        }
      }
      if (p.say !== undefined) {
        if (p.say) speak(p.say);
        else {
          clearTimeout(quietTimer);
          bubble.classList.remove("show");
        }
      }
      if (!greeted && p.skin) {
        greeted = true;
        awake();
        setTimeout(() => window.orbit.companionSay("greet"), 700);
      }
    });
  });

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
