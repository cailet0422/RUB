(function () {
  const pending = new Map();
  let rid = 0;
  const listeners = {};

  const ICONS = {
    back: '<path d="M19 12H5M11 18l-6-6 6-6"/>',
    forward: '<path d="M5 12h14M13 6l6 6-6 6"/>',
    reload: '<path d="M20.5 12a8.5 8.5 0 1 1-2.5-6"/><path d="M20 4v5h-5"/>',
    x: '<path d="M18 6L6 18M6 6l12 12"/>',
    home: '<path d="M4 11l8-7 8 7"/><path d="M6 9.5V20h12V9.5"/>',
    plus: '<path d="M12 5v14M5 12h14"/>',
    minus: '<path d="M5 12h14"/>',
    star: '<path d="M12 3.5l2.6 5.3 5.9.9-4.3 4.1 1 5.8L12 16.9l-5.2 2.7 1-5.8-4.3-4.1 5.9-.9z"/>',
    starFill: '<path fill="currentColor" d="M12 3.5l2.6 5.3 5.9.9-4.3 4.1 1 5.8L12 16.9l-5.2 2.7 1-5.8-4.3-4.1 5.9-.9z"/>',
    download: '<path d="M12 4v11"/><path d="M7 10.5l5 5 5-5"/><path d="M5 20h14"/>',
    upload: '<path d="M12 20V9"/><path d="M7 13.5l5-5 5 5"/><path d="M5 4h14"/>',
    camera: '<path d="M4 8.5h3.2L9 6h6l1.8 2.5H20V19H4z"/><circle cx="12" cy="13.5" r="3.3"/>',
    video: '<rect x="3" y="6" width="13" height="12" rx="2.5"/><path d="M16 10.5l5-3v9l-5-3z"/>',
    puzzle: '<path d="M5 7.5h3.5a2 2 0 1 1 4 0H16v3.5a2 2 0 1 1 0 4V19h-3.5a2 2 0 1 0-4 0H5z"/>',
    more: '<circle cx="12" cy="5.5" r="1.5" fill="currentColor" stroke="none"/><circle cx="12" cy="12" r="1.5" fill="currentColor" stroke="none"/><circle cx="12" cy="18.5" r="1.5" fill="currentColor" stroke="none"/>',
    lock: '<rect x="5.5" y="10.5" width="13" height="10" rx="2"/><path d="M8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5"/>',
    globe: '<circle cx="12" cy="12" r="8.5"/><path d="M3.5 12h17M12 3.5c2.5 2.5 3.5 5.5 3.5 8.5s-1 6-3.5 8.5c-2.5-2.5-3.5-5.5-3.5-8.5s1-6 3.5-8.5z"/>',
    search: '<circle cx="11" cy="11" r="6.5"/><path d="M20 20l-4.2-4.2"/>',
    folder: '<path d="M3.5 7a2 2 0 0 1 2-2h3.8l2 2h7.2a2 2 0 0 1 2 2v8.5a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/>',
    file: '<path d="M14 3.5H7a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8.5z"/><path d="M14 3.5v5h5"/>',
    doc: '<path d="M14 3.5H7a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8.5z"/><path d="M14 3.5v5h5M8.5 13h7M8.5 16.5h5"/>',
    image: '<rect x="3.5" y="4.5" width="17" height="15" rx="2.5"/><circle cx="9" cy="10" r="1.8"/><path d="M20.5 16l-5-5-9.5 8.5"/>',
    music: '<path d="M9 17.5V5.5l10.5-2v12"/><circle cx="6.5" cy="17.5" r="2.5"/><circle cx="17" cy="15.5" r="2.5"/>',
    archive: '<rect x="3.5" y="4" width="17" height="5" rx="1.2"/><path d="M5 9v9.5a1.5 1.5 0 0 0 1.5 1.5h11a1.5 1.5 0 0 0 1.5-1.5V9M10 13h4"/>',
    app: '<rect x="4" y="4" width="16" height="16" rx="3.5"/><path d="M4 9h16M7 6.5h.01M9.5 6.5h.01"/>',
    bookmark: '<path d="M6.5 3.5h11v17l-5.5-3.8-5.5 3.8z"/>',
    history: '<path d="M3.5 12a8.5 8.5 0 1 0 2.6-6.1"/><path d="M3.5 4v4.5H8"/><path d="M12 7.5V12l3 2"/>',
    settings: '<path d="M4 7h9M17 7h3M4 12h3M11 12h9M4 17h11M19 17h1"/><circle cx="15" cy="7" r="2"/><circle cx="9" cy="12" r="2"/><circle cx="17" cy="17" r="2"/>',
    sun: '<circle cx="12" cy="12" r="3.8"/><path d="M12 2.5v2M12 19.5v2M4.6 4.6L6 6M18 18l1.4 1.4M2.5 12h2M19.5 12h2M4.6 19.4L6 18M18 6l1.4-1.4"/>',
    moon: '<path d="M19.5 14.5A7.5 7.5 0 1 1 9.5 4.5a6 6 0 0 0 10 10z"/>',
    winMin: '<path d="M6 12h12" stroke-width="1.3"/>',
    winMax: '<rect x="6.5" y="6.5" width="11" height="11" rx="1" stroke-width="1.3"/>',
    winRestore: '<rect x="6" y="8.5" width="9.5" height="9.5" rx="1" stroke-width="1.3"/><path d="M8.5 8.5V6h9.5v9.5h-2.5" stroke-width="1.3"/>',
    winClose: '<path d="M6.5 6.5l11 11M17.5 6.5l-11 11" stroke-width="1.3"/>',
    volume: '<path d="M4 9.5h3.5L12 5.5v13l-4.5-4H4z"/><path d="M15.5 9a4 4 0 0 1 0 6M18 6.5a7.5 7.5 0 0 1 0 11"/>',
    mute: '<path d="M4 9.5h3.5L12 5.5v13l-4.5-4H4z"/><path d="M16 9.5l5 5M21 9.5l-5 5"/>',
    pin: '<path d="M12 16.5V21M8.5 3.5h7l-1 5.5 3 3v2h-11v-2l3-3z"/>',
    trash: '<path d="M4.5 7h15M10 11v6M14 11v6M6.5 7l.8 12.5a1.5 1.5 0 0 0 1.5 1.5h6.4a1.5 1.5 0 0 0 1.5-1.5L17.5 7M9.5 7V4.5h5V7"/>',
    external: '<path d="M14 4h6v6M20 4l-8.5 8.5M18 14v4.5a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 4 18.5v-11A1.5 1.5 0 0 1 5.5 6H10"/>',
    tag: '<path d="M3.5 12V4.5a1 1 0 0 1 1-1H12l8.5 8.5-8.5 8.5z"/><circle cx="8" cy="8" r="1.5"/>',
    check: '<path d="M5 12.5l4.5 4.5L19 7.5"/>',
    chevR: '<path d="M9.5 6l6 6-6 6"/>',
    chevL: '<path d="M14.5 6l-6 6 6 6"/>',
    chevD: '<path d="M6 9.5l6 6 6-6"/>',
    edit: '<path d="M4 20h4L19 9l-4-4L4 16z"/><path d="M13.5 6.5l4 4"/>',
    grid: '<rect x="4" y="4" width="7" height="7" rx="1.8"/><rect x="13" y="4" width="7" height="7" rx="1.8"/><rect x="4" y="13" width="7" height="7" rx="1.8"/><rect x="13" y="13" width="7" height="7" rx="1.8"/>',
    copy: '<rect x="8.5" y="8.5" width="11.5" height="11.5" rx="2"/><path d="M15.5 8.5V5.5a1.5 1.5 0 0 0-1.5-1.5H5.5A1.5 1.5 0 0 0 4 5.5V14a1.5 1.5 0 0 0 1.5 1.5h3"/>',
    pause: '<path d="M8.5 5.5v13M15.5 5.5v13"/>',
    play: '<path d="M7.5 5l11 7-11 7z"/>',
    crop: '<path d="M6.5 2.5v13a2 2 0 0 0 2 2h13"/><path d="M2.5 6.5h13a2 2 0 0 1 2 2v13"/>',
    fullscreen: '<path d="M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5"/>',
    monitor: '<rect x="3" y="4" width="18" height="12" rx="2"/><path d="M8.5 20h7M12 16v4"/>',
    page: '<rect x="6" y="2.5" width="12" height="19" rx="2"/><path d="M9 7h6M9 10.5h6M9 14h4"/>',
    link: '<path d="M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1"/><path d="M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1"/>',
    info: '<circle cx="12" cy="12" r="8.5"/><path d="M12 11v5.5M12 7.8v.1"/>',
    sparkle: '<path d="M12 3l1.9 5.1L19 10l-5.1 1.9L12 17l-1.9-5.1L5 10l5.1-1.9z"/><path d="M18.5 15.5l.7 1.8 1.8.7-1.8.7-.7 1.8-.7-1.8-1.8-.7 1.8-.7z"/>',
    printer: '<path d="M7 9V3.5h10V9"/><rect x="3.5" y="9" width="17" height="8" rx="2"/><path d="M7 14h10v6.5H7z"/>',
    code: '<path d="M8.5 6l-6 6 6 6M15.5 6l6 6-6 6"/>',
    power: '<path d="M12 3.5v8"/><path d="M6.4 6.6a7.5 7.5 0 1 0 11.2 0"/>',
    palette: '<path d="M12 3.5a8.5 8.5 0 0 0 0 17c1 0 1.4-.7 1.4-1.4 0-.8-.6-1.1-.6-1.9 0-.8.7-1.4 1.5-1.4h2.2a4 4 0 0 0 4-4c0-4.7-3.8-8.3-8.5-8.3z"/><circle cx="7.5" cy="11" r="1"/><circle cx="10" cy="7.3" r="1"/><circle cx="14.8" cy="7.3" r="1"/>',
    drag: '<path d="M9 5.5h.01M15 5.5h.01M9 12h.01M15 12h.01M9 18.5h.01M15 18.5h.01" stroke-width="3"/>',
    filter: '<path d="M4 5h16l-6 7.5V19l-4-2v-4.5z"/>',
    activity: '<path d="M3 12h4l3-7.5 4 15 3-7.5h4"/>',
    trashSweep: '<path d="M4 7h16M9 7V4.5h6V7M6.5 7l1 13h9l1-13"/><path d="M10 11l4 5M14 11l-4 5"/>',
    folderMove: '<path d="M3.5 7a2 2 0 0 1 2-2h3.8l2 2h7.2a2 2 0 0 1 2 2v8.5a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/><path d="M10 13h5M13 10.5l2.5 2.5-2.5 2.5"/>',
    sidebar: '<rect x="3.5" y="4.5" width="17" height="15" rx="2.5"/><path d="M9 4.5v15"/>',
    keyboard: '<rect x="2.5" y="6" width="19" height="12" rx="2"/><path d="M6 10h.01M10 10h.01M14 10h.01M18 10h.01M7.5 14h9"/>',
  };

  function ic(name, size = 16, cls = "") {
    const body = ICONS[name] || ICONS.globe;
    return `<svg class="ic ${cls}" viewBox="0 0 24 24" width="${size}" height="${size}" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${body}</svg>`;
  }

  function esc(s) {
    return String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
  }

  function host(url) {
    try { return new URL(url).hostname.replace(/^www\./, ""); } catch (e) { return ""; }
  }

  const BRRR = {
    lang: "ko",
    settings: null,
    theme: "system",
    ic, esc, host, ICONS,
    call(cmd, args = {}) {
      return new Promise((res) => {
        const id = ++rid;
        pending.set(id, res);
        window.ipc.postMessage(JSON.stringify(Object.assign({ cmd, rid: id }, args)));
      });
    },
    send(cmd, args = {}) {
      window.ipc.postMessage(JSON.stringify(Object.assign({ cmd }, args)));
    },
    on(type, fn) {
      (listeners[type] = listeners[type] || []).push(fn);
    },
    _recv(msg) {
      (listeners[msg.type] || []).forEach((f) => {
        try { f(msg.data); } catch (e) { console.error(e); }
      });
    },
    _resolve(id, data) {
      const r = pending.get(id);
      if (r) { pending.delete(id); r(data); }
    },
    t(key, params) {
      const d = (window.I18N && (window.I18N[BRRR.lang] || window.I18N.ko)) || {};
      let s = d[key];
      if (s == null) s = (window.I18N && window.I18N.ko && window.I18N.ko[key]) || key;
      if (params) for (const k in params) s = s.replace("{" + k + "}", params[k]);
      return s;
    },
    applyI18n(root = document) {
      root.querySelectorAll("[data-i18n]").forEach((el) => { el.textContent = BRRR.t(el.dataset.i18n); });
      root.querySelectorAll("[data-i18n-ph]").forEach((el) => { el.placeholder = BRRR.t(el.dataset.i18nPh); });
      root.querySelectorAll("[data-tip]").forEach((el) => { el.title = BRRR.t(el.dataset.tip); });
      document.documentElement.lang = BRRR.lang;
    },
    isDark(theme) {
      theme = theme || BRRR.theme;
      if (theme === "dark") return true;
      if (theme === "light") return false;
      return window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches;
    },
    applyTheme(theme) {
      BRRR.theme = theme || BRRR.theme;
      document.documentElement.dataset.theme = BRRR.isDark() ? "dark" : "light";
    },
    applySettings(s) {
      if (!s) return;
      BRRR.settings = s;
      BRRR.lang = s.language || s.lang || "ko";
      BRRR.applyTheme(s.theme);
      BRRR.applyI18n();
    },
    favicon(url, size) {
      const h = host(url);
      return h ? `/api/favicon?domain=${encodeURIComponent(h)}` : "";
    },
    fmtBytes(n) {
      if (n == null || n < 0) return "";
      if (n < 1024) return n + " B";
      if (n < 1048576) return (n / 1024).toFixed(1) + " KB";
      if (n < 1073741824) return (n / 1048576).toFixed(1) + " MB";
      return (n / 1073741824).toFixed(2) + " GB";
    },
    fmtDate(ms) {
      if (!ms) return "";
      const d = new Date(ms);
      const loc = BRRR.lang === "en" ? "en-US" : BRRR.lang === "ja" ? "ja-JP" : "ko-KR";
      const today = new Date();
      if (d.toDateString() === today.toDateString()) return d.toLocaleTimeString(loc, { hour: "2-digit", minute: "2-digit" });
      return d.toLocaleDateString(loc, { year: d.getFullYear() === today.getFullYear() ? undefined : "numeric", month: "short", day: "numeric" });
    },
    fmtDuration(s) {
      s = Math.round(s || 0);
      const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), sec = s % 60;
      return (h ? h + ":" + String(m).padStart(2, "0") : m) + ":" + String(sec).padStart(2, "0");
    },
    flash(text) {
      const d = document.createElement("div");
      d.className = "toast-inline";
      d.textContent = text;
      document.body.appendChild(d);
      setTimeout(() => d.remove(), 2200);
    },
    fileIcon(cat) {
      return { doc: "doc", image: "image", video: "video", audio: "music", archive: "archive", program: "app" }[cat] || "file";
    },
  };

  if (window.matchMedia) {
    window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => BRRR.applyTheme());
  }
  BRRR.on("settings", (s) => BRRR.applySettings(s));
  window.BRRR = BRRR;
})();
