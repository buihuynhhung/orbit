// Orbit Companion site: download links from the latest GitHub release, and the demo tabs.
(function () {
  "use strict";
  var REPO = "buihuynhhung/orbit";
  var vi = document.documentElement.lang === "vi";

  // Download buttons keep their link to the latest release page when the API cannot be reached.
  function pick(assets, test) {
    for (var i = 0; i < assets.length; i++) if (test.test(assets[i].name)) return assets[i];
    return null;
  }
  fetch("https://api.github.com/repos/" + REPO + "/releases/latest", { headers: { Accept: "application/vnd.github+json" } })
    .then(function (r) { return r.ok ? r.json() : Promise.reject(r.status); })
    .then(function (rel) {
      var assets = rel.assets || [];
      var win = pick(assets, /setup.*\.exe$/i) || pick(assets, /\.exe$/i);
      var targets = { windows: win, portable: pick(assets, /portable.*\.zip$/i), linux: pick(assets, /x86_64\.AppImage$/i) };
      document.querySelectorAll("[data-download]").forEach(function (a) {
        var asset = targets[a.getAttribute("data-download")];
        if (asset) a.href = asset.browser_download_url;
      });
      var version = (rel.tag_name || "").replace(/^v/, "");
      var text = vi
        ? "Phiên bản " + version + (win ? " · " + (win.size / 1048576).toFixed(1) + " MiB" : "") + " · Windows 10, 11 và Linux"
        : "Version " + version + (win ? " · " + (win.size / 1048576).toFixed(1) + " MiB" : "") + " · Windows 10, 11 and Linux";
      document.querySelectorAll("[data-release]").forEach(function (el) { el.textContent = text; });
    })
    .catch(function () { /* keep the fallback links */ });

  // Demo: one scene per tab; each scene's button acts on its own window.
  var tabs = Array.prototype.slice.call(document.querySelectorAll(".demo-tabs [role=tab]"));
  if (!tabs.length) return;
  var initial = {};
  tabs.forEach(function (t) {
    var scene = document.getElementById(t.getAttribute("aria-controls"));
    initial[scene.id] = scene.innerHTML;
  });

  function frame(scene) {
    var target = scene.querySelector(".cp-item.target");
    if (!target) return;
    target.classList.remove("on");
    void target.offsetWidth; // restart the animation
    target.classList.add("on");
  }

  function show(tab) {
    tabs.forEach(function (t) {
      var on = t === tab;
      var scene = document.getElementById(t.getAttribute("aria-controls"));
      t.setAttribute("aria-selected", on ? "true" : "false");
      t.tabIndex = on ? 0 : -1;
      if (on) {
        scene.innerHTML = initial[scene.id];
        scene.hidden = false;
        frame(scene);
      } else {
        scene.hidden = true;
      }
    });
  }

  tabs.forEach(function (t, i) {
    t.addEventListener("click", function () { show(t); });
    t.addEventListener("keydown", function (e) {
      var next = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
      if (!next) return;
      var to = tabs[(i + next + tabs.length) % tabs.length];
      show(to);
      to.focus();
    });
  });

  document.addEventListener("click", function (e) {
    var btn = e.target.closest ? e.target.closest("[data-act]") : null;
    if (!btn || btn.classList.contains("done")) return;
    var scene = btn.closest(".scene");
    var act = btn.getAttribute("data-act");
    // A scripted example only. Keep keyboard focus on the same button through each step.
    if (act === "interrupt" || act === "follow-up" || act === "replay") {
      var status = scene.querySelector(".panel-head small");
      var question = scene.querySelector(".p-user");
      var reply = scene.querySelector(".p-bot");
      if (act === "interrupt") {
        status.textContent = vi ? "Đang nghe" : "Listening";
        reply.textContent = vi ? "Đã ngắt câu trả lời. Bạn có thể hỏi tiếp." : "Reply interrupted. You can ask again.";
        btn.textContent = vi ? "Hỏi “Ngắn hơn được không?”" : "Ask “Can you make it shorter?”";
        btn.setAttribute("data-act", "follow-up");
      } else if (act === "follow-up") {
        status.textContent = vi ? "Đang nói" : "Speaking";
        question.textContent = vi ? "Ngắn hơn được không?" : "Can you make it shorter?";
        reply.textContent = vi ? "Bạn có thể nói “Could I have another minute?”" : "Try “Could I have another minute?”";
        btn.textContent = vi ? "Thử lại" : "Replay";
        btn.setAttribute("data-act", "replay");
      } else {
        show(document.getElementById("tab-voice"));
        scene.querySelector("[data-act]").focus({ preventScroll: true });
      }
      return;
    }
    if (act === "frame") { frame(scene); return; }
    if (act === "insert") {
      var box = scene.querySelector(".chat-input");
      box.textContent = btn.getAttribute("data-text");
      box.classList.add("filled");
    } else if (act === "type") {
      scene.querySelector(".typed").textContent = btn.getAttribute("data-text");
    } else if (act === "open") {
      scene.querySelector(".url").textContent = btn.getAttribute("data-url");
      scene.querySelector(".page").innerHTML = "";
      var p = document.createElement("p");
      p.className = "opened";
      p.textContent = btn.getAttribute("data-page");
      scene.querySelector(".page").appendChild(p);
    }
    if (btn.getAttribute("data-done")) {
      btn.textContent = btn.getAttribute("data-done");
      btn.classList.add("done");
    }
  });

  show(tabs[0]);
})();
