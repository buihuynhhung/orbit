// Points the download buttons at the newest release on GitHub.
// Without network or with the API rate limit hit, the buttons keep their
// fallback link to the latest release page.
(function () {
  var REPO = "buihuynhhung/orbit";
  var lang = document.documentElement.lang === "vi" ? "vi" : "en";
  var text = {
    vi: { version: "Bản mới nhất: ", date: " · phát hành ", size: " MB" },
    en: { version: "Latest version: ", date: " · released ", size: " MB" }
  }[lang];

  function pick(assets, test) {
    for (var i = 0; i < assets.length; i++) {
      if (test.test(assets[i].name)) return assets[i];
    }
    return null;
  }

  fetch("https://api.github.com/repos/" + REPO + "/releases/latest", {
    headers: { Accept: "application/vnd.github+json" }
  })
    .then(function (r) { return r.ok ? r.json() : Promise.reject(r.status); })
    .then(function (rel) {
      var assets = rel.assets || [];
      var win = pick(assets, /setup.*\.exe$/i) || pick(assets, /\.exe$/i);
      var portable = pick(assets, /portable.*\.zip$/i);
      var linux = pick(assets, /x86_64\.AppImage$/i);
      var targets = { windows: win, portable: portable, linux: linux };

      document.querySelectorAll("[data-download]").forEach(function (a) {
        var asset = targets[a.getAttribute("data-download")];
        if (asset) a.href = asset.browser_download_url;
      });

      var version = (rel.tag_name || "").replace(/^v/, "");
      var day = rel.published_at
        ? new Date(rel.published_at).toLocaleDateString(lang === "vi" ? "vi-VN" : "en-GB")
        : "";
      var size = win ? " · Windows " + (win.size / 1048576).toFixed(1) + text.size : "";
      document.querySelectorAll("[data-release]").forEach(function (el) {
        el.textContent = text.version + version + (day ? text.date + day : "") + size;
      });
    })
    .catch(function () { /* keep the fallback links */ });
})();
