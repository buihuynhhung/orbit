// Stands in for Orbit's preload: the same `window.orbit` surface the windows already call, carried over WebView2 messages.
(() => {
  const listeners = {};
  const pending = new Map();
  let next = 0;
  const on = (ch) => (cb) => {
    (listeners[ch] = listeners[ch] || []).push(cb);
  };
  const send = (ch, ...a) => window.ipc.postMessage(JSON.stringify({ ch, a }));
  const call = (ch, ...a) =>
    new Promise((resolve) => {
      const id = ++next;
      pending.set(id, resolve);
      window.ipc.postMessage(JSON.stringify({ ch, a, id }));
    });
  window.__emit = (ch, payload) => (listeners[ch] || []).forEach((f) => f(payload));
  window.__resolve = (id, value) => {
    const r = pending.get(id);
    pending.delete(id);
    if (r) r(value);
  };
  window.orbit = {
    onState: on("menu-state"),
    onBadge: on("badge-show"),
    badgeOpen: () => send("badge-open"),
    badgeRun: () => send("badge-run"),
    badgeHover: (inside) => send("badge-hover", inside),
    onCompanion: on("companion-set"),
    companionOpen: () => send("companion-open"),
    companionChat: () => send("companion-chat"),
    companionHide: () => send("companion-hide"),
    companionMove: (dx, dy) => send("companion-move", dx, dy),
    companionDrop: () => send("companion-drop"),
    companionImage: (dataUrl) => call("companion-image", dataUrl),
    onPopup: on("popup-state"),
    onPopupPartial: on("popup-partial"),
    onPopupEdit: on("popup-edit"),
    popupCopy: () => send("popup-copy"),
    popupCancel: () => send("popup-cancel"),
    popupSend: () => send("popup-send"),
    popupSettings: () => send("popup-settings"),
    popupAsk: () => send("popup-ask"),
    popupFollowUp: (q) => send("popup-followup", q),
    popupHover: (inside) => send("popup-hover", inside),
    popupExpand: (open) => send("popup-expand", open),
    popupSize: (h) => send("popup-size", h),
    popupGrab: (kind) => send("popup-grab", kind),
    popupStyle: (s) => send("popup-style", s),
    getSettings: () => call("settings-get"),
    saveSettings: (s) => call("settings-save", s),
    setKey: (p, k) => call("settings-key-set", p, k),
    clearKey: (p) => call("settings-key-clear", p),
    testConnection: (p, m) => call("settings-test", p, m),
    ollamaStatus: () => call("ollama-status"),
    ollamaPull: (m) => send("ollama-pull", m),
    ollamaPullCancel: () => send("ollama-pull-cancel"),
    listModels: (u) => call("settings-models", u),
    speakTest: (v, r) => call("settings-speak-test", v, r),
    updateStatus: () => call("settings-update-status"),
    updateCheck: () => call("settings-update-check"),
    updateOpen: () => send("settings-update-open"),
    clearHistory: () => call("settings-history-clear"),
    listHistory: () => call("settings-history-list"),
    deleteHistory: (at) => call("settings-history-delete", at),
    showTutorial: () => send("tutorial-show"),
    onTutorial: on("tutorial-start"),
    onTutorialNext: on("tutorial-next"),
    tutorialDone: () => send("tutorial-done"),
    chatInfo: () => call("chat-info"),
    chatSend: (id, messages) => send("chat-send", id, messages),
    chatStop: () => send("chat-stop"),
    chatScreen: () => send("chat-screen"),
    chatAct: (task) => send("chat-act", task),
    onChatAttach: on("chat-attach"),
    chatDictate: () => send("chat-dictate"),
    chatDictateStop: () => send("chat-dictate-stop"),
    chatDictateCancel: () => send("chat-dictate-cancel"),
    onChatDictation: on("chat-dictation"),
    chatCopy: (text) => send("chat-copy", text),
    chatClose: () => send("chat-close"),
    chatSettings: () => send("chat-settings"),
    onChatDelta: on("chat-delta"),
    onChatDone: on("chat-done"),
    onChatStopped: on("chat-stopped"),
    onChatError: on("chat-error"),
    onChatFocus: on("chat-focus"),
    onSpeech: on("speech-play"),
    onSpeechAudio: (cb) => on("speech-audio")((p) => {
      const bin = atob(p.data);
      const bytes = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
      cb({ data: bytes, last: p.last, hz: p.hz });
    }),
    onSpeechStop: on("speech-stop"),
    speechDone: (res) => send("speech-done", res),
    regionDone: (drag) => send("region-done", drag),
    regionCancel: () => send("region-cancel"),
    submitManual: (t) => send("manual-submit", t),
    cancelManual: () => send("manual-cancel"),
    ringHover: (index, sub) => send("ring-hover", index, sub ?? null),
    ringPick: (index, sub) => send("ring-pick", index, sub ?? null),
    ringDismiss: () => send("ring-dismiss"),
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
          el.addEventListener("pointermove", () => { if (k !== m.on) { m.select(k); send("ring-hover", m.parent, k); } });
          el.addEventListener("pointerenter", () => (m.under = k));
          el.addEventListener("pointerleave", () => { if (m.under === k) m.under = -1; });
          el.addEventListener("click", (e) => { e.stopPropagation(); if (e.button === 0) send("ring-pick", m.parent, k); });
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

  // Fork: the companion in a corner of the screen. Click opens the action menu for the current selection, double-click opens the
  // chat, a drag moves the window (deltas in physical pixels), right-click hides it until the tray shows it again.
  document.addEventListener("DOMContentLoaded", () => {
    const c = document.getElementById("orbit-companion");
    if (!c) return;
    const img = document.getElementById("skin-custom");
    let down = null;
    let dragging = false;
    let clickTimer = null;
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
          window.orbit.companionOpen();
        }, 260);
      }
    });
    c.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      window.orbit.companionHide();
    });
    window.orbit.onCompanion((p) => {
      if (!p) return;
      if (p.skin) c.dataset.skin = p.skin === "custom" && !p.image ? "robot" : p.skin;
      if (p.image !== undefined) img.src = p.image || "";
      if (p.state !== undefined) c.classList.toggle("thinking", p.state === "thinking");
      if (p.pop) {
        c.classList.remove("pop");
        c.getBoundingClientRect();
        c.classList.add("pop");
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
    go.addEventListener("click", () => window.orbit.badgeRun());
    badge.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      window.orbit.badgeRun();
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
