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
    key: '<circle cx="8" cy="14.5" r="4"/><path d="M11 11.5l8.5-8.5M16.5 6l2.5 2.5M14 8.5l2 2"/>',
    eye: '<path d="M2.5 12s3.5-6.5 9.5-6.5S21.5 12 21.5 12s-3.5 6.5-9.5 6.5S2.5 12 2.5 12z"/><circle cx="12" cy="12" r="3"/>',
    eyeOff: '<path d="M3 3l18 18M10.6 5.6A9.7 9.7 0 0 1 12 5.5c6 0 9.5 6.5 9.5 6.5a17 17 0 0 1-3.2 4M6.4 6.5A16.5 16.5 0 0 0 2.5 12s3.5 6.5 9.5 6.5c1.6 0 3-.4 4.3-1"/><path d="M9.9 9.9a3 3 0 0 0 4.2 4.2"/>',
    shield: '<path d="M12 3l7.5 3v5.5c0 4.7-3.2 8.3-7.5 9.5-4.3-1.2-7.5-4.8-7.5-9.5V6z"/><path d="M9 12l2 2 4-4"/>',
    incognito: '<path d="M3 11h18M5 11l1.5-5.5h11L19 11"/><circle cx="7.5" cy="15.5" r="2.8"/><circle cx="16.5" cy="15.5" r="2.8"/><path d="M10.3 15.5h3.4"/>',
    phone: '<rect x="7" y="2.5" width="10" height="19" rx="2.5"/><path d="M11 18.5h2"/>',
    window: '<rect x="3" y="4.5" width="18" height="15" rx="2.5"/><path d="M3 9h18"/>',
    brush: '<path d="M14.5 4.5l5 5-8.5 8.5-5-5z"/><path d="M6 13c-2 0-3 1.5-3 3.5 0 1.5-.5 2.5-1 3 2.5 0 6-.5 6.5-3.5"/>',
    wand: '<path d="M4 20l11-11M14 4v2M19 9h2M17.5 5.5l1.5-1.5M13 7l4 4"/>',
    translate: '<path d="M4 7h10M9 4v3M6 7c.5 3.4 2.4 6.1 5.5 7.8M12 7c-.8 3-2.6 5.6-6 7.8"/><path d="M13.5 20l3.2-8.5L20 20M14.7 17.2h4.1"/>',
  };

  // ---------------------------------------------------------------- theme engine
  const THEMES = [
    { key: "default", names: ["기본", "Default", "デフォルト"] },
    { key: "whale", names: ["민트 그린", "Mint green", "ミントグリーン"], accent: "#00a37a", frame: "#d3ece4", toolbar: "#f3faf7" },
    { key: "teal", names: ["청록 행성", "Teal planet", "ティールプラネット"], accent: "#12a594", frame: "#17736f", toolbar: "#eaf6f3" },
    { key: "ocean", names: ["오션 블루", "Ocean", "オーシャン"], accent: "#2563eb", frame: "#d9e5fb", toolbar: "#f5f8ff" },
    { key: "sunset", names: ["선셋", "Sunset", "サンセット"], accent: "#ea580c", frame: "#ffe1cc", toolbar: "#fff7f1" },
    { key: "sakura", names: ["벚꽃", "Sakura", "桜"], accent: "#db2777", frame: "#fad6e6", toolbar: "#fff5fa" },
    { key: "lavender", names: ["라벤더", "Lavender", "ラベンダー"], accent: "#7c3aed", frame: "#e6ddfc", toolbar: "#faf7ff" },
    { key: "lemon", names: ["레몬", "Lemon", "レモン"], accent: "#b45309", frame: "#fbefbe", toolbar: "#fffdf0" },
    { key: "mono", names: ["모노", "Mono", "モノ"], accent: "#111827", frame: "#e4e6ea", toolbar: "#ffffff" },
    { key: "forest", names: ["포레스트", "Forest", "フォレスト"], accent: "#4ade80", frame: "#13261b", toolbar: "#1c3828" },
    { key: "midnight", names: ["미드나잇", "Midnight", "ミッドナイト"], accent: "#60a5fa", frame: "#0b1222", toolbar: "#162039" },
    { key: "grape", names: ["그레이프", "Grape", "グレープ"], accent: "#c084fc", frame: "#1d1030", toolbar: "#2c1a45" },
    { key: "coffee", names: ["커피", "Coffee", "コーヒー"], accent: "#e0a46c", frame: "#2a1e17", toolbar: "#3a2b21" },
    { key: "black", names: ["블랙", "Black", "ブラック"], accent: "#e5e7eb", frame: "#000000", toolbar: "#121212" },
  ];
  const INCOGNITO = { accent: "#a78bfa", frame: "#231d33", toolbar: "#2f2845" };

  const hexRgb = (h) => {
    const m = /^#?([0-9a-f]{6})$/i.exec((h || "").trim());
    if (!m) return null;
    const n = parseInt(m[1], 16);
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
  };
  const rgbHex = (c) => "#" + c.map((x) => Math.round(Math.max(0, Math.min(255, x))).toString(16).padStart(2, "0")).join("");
  const lum = (h) => {
    const c = hexRgb(h);
    if (!c) return 1;
    const f = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4); };
    return 0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2]);
  };
  const mix = (a, b, t) => { const x = hexRgb(a), y = hexRgb(b); if (!x || !y) return a; return rgbHex(x.map((v, i) => v + (y[i] - v) * t)); };
  const alpha = (h, a) => { const c = hexRgb(h); return c ? `rgba(${c[0]},${c[1]},${c[2]},${a})` : h; };
  const onColor = (bg) => (lum(bg) < 0.42 ? "#f2f4f7" : "#1c1f24");

  const THEME_VARS = ["--accent", "--accent-2", "--accent-soft", "--accent-text", "--link", "--font", "--chrome-bg", "--chrome-tab", "--frame-text", "--frame-text-2", "--frame-hover", "--chrome-text", "--chrome-text-2", "--chrome-hover", "--chrome-active", "--chrome-line", "--chrome-tab-hover", "--omni-bg", "--omni-hover", "--omni-focus", "--tab-h", "--tool-h", "--bm-h", "--tab-r", "--omni-r", "--btn-r", "--fs", "--tab-max", "--frame-img", "--toolbar-img"];

  function themeValues(ui, kind) {
    ui = ui || {};
    const base = THEMES.find((t) => t.key === ui.preset) || {};
    const v = {
      accent: ui.accent || base.accent || null,
      frame: ui.frame || base.frame || null,
      toolbar: ui.toolbar || base.toolbar || null,
      frameText: ui.frameText || null,
      toolbarText: ui.toolbarText || null,
    };
    if (kind === "incognito") Object.assign(v, INCOGNITO, { frameText: null, toolbarText: null });
    return v;
  }

  // Apply a theme. opts.chrome = true for the tab strip/toolbar (colors, density, shapes).
  function applyUi(ui, opts = {}) {
    ui = ui || {};
    const st = document.documentElement.style;
    THEME_VARS.forEach((k) => st.removeProperty(k));
    const dark = document.documentElement.dataset.theme === "dark";
    const v = themeValues(ui, opts.kind);
    const palette = JSON.stringify([dark, v]);
    if (palette !== iconPalette) {
      iconPalette = palette;
      queueIcons(document.documentElement);
    }
    const set = (k, val) => { if (val != null && val !== "") st.setProperty(k, val); };
    if (v.accent && hexRgb(v.accent)) {
      set("--accent", v.accent);
      set("--accent-2", dark ? mix(v.accent, "#ffffff", 0.22) : mix(v.accent, "#000000", 0.18));
      set("--accent-soft", alpha(v.accent, dark ? 0.2 : 0.13));
      set("--accent-text", lum(v.accent) < 0.42 ? "#ffffff" : "#111418");
      set("--link", dark ? mix(v.accent, "#ffffff", 0.25) : mix(v.accent, "#000000", 0.12));
    }
    if (ui.font) set("--font", `"${ui.font}", "Segoe UI", "Malgun Gothic", "Yu Gothic UI", system-ui, sans-serif`);
    if (!opts.chrome) return;
    if (v.frame && hexRgb(v.frame)) {
      const t = v.frameText || onColor(v.frame);
      const darkF = lum(v.frame) < 0.42;
      set("--chrome-bg", v.frame);
      set("--frame-text", t);
      set("--frame-text-2", alpha(t, 0.72));
      set("--frame-hover", darkF ? "rgba(255,255,255,.1)" : "rgba(0,0,0,.07)");
      set("--chrome-tab-hover", darkF ? "rgba(255,255,255,.08)" : "rgba(255,255,255,.55)");
    }
    if (v.toolbar && hexRgb(v.toolbar)) {
      const t = v.toolbarText || onColor(v.toolbar);
      const darkT = lum(v.toolbar) < 0.42;
      set("--chrome-tab", v.toolbar);
      set("--chrome-text", t);
      set("--chrome-text-2", alpha(t, 0.7));
      set("--chrome-hover", darkT ? "rgba(255,255,255,.1)" : "rgba(0,0,0,.06)");
      set("--chrome-active", darkT ? "rgba(255,255,255,.16)" : "rgba(0,0,0,.1)");
      set("--chrome-line", mix(v.toolbar, t, 0.13));
      set("--omni-bg", darkT ? mix(v.toolbar, "#000000", 0.28) : mix(v.toolbar, "#000000", 0.06));
      set("--omni-hover", darkT ? mix(v.toolbar, "#000000", 0.38) : mix(v.toolbar, "#000000", 0.1));
      set("--omni-focus", darkT ? mix(v.toolbar, "#000000", 0.2) : "#ffffff");
    }
    const dens = { compact: [34, 38, 26], comfortable: [44, 50, 32] }[ui.density] || [40, 44, 30];
    set("--tab-h", dens[0] + "px");
    set("--tool-h", dens[1] + "px");
    set("--bm-h", dens[2] + "px");
    const r = ui.radius != null && ui.radius !== "" ? +ui.radius : 10;
    set("--tab-r", r + "px");
    set("--btn-r", Math.max(0, Math.round(r * 0.8)) + "px");
    set("--omni-r", (ui.omnibox === "square" ? Math.max(3, Math.round(r * 0.7)) : Math.round((dens[1] - 10) / 2)) + "px");
    if (ui.fontSize) set("--fs", ui.fontSize + "px");
    if (ui.tabMax) set("--tab-max", ui.tabMax + "px");
    if (ui.frameImage) set("--frame-img", `url("${ui.frameImage}")`);
    if (ui.toolbarImage) set("--toolbar-img", `url("${ui.toolbarImage}")`);
    const b = document.body;
    if (b) {
      b.classList.remove("tabs-rounded", "tabs-pill", "tabs-square", "tabs-underline", "omni-filled", "omni-outline", "omni-square", "no-home", "has-frame-img", "has-toolbar-img");
      b.classList.add("tabs-" + (ui.tabStyle || "rounded"), "omni-" + (ui.omnibox || "filled"));
      if (ui.showHome === false) b.classList.add("no-home");
      if (ui.frameImage) b.classList.add("has-frame-img");
      if (ui.toolbarImage) b.classList.add("has-toolbar-img");
    }
  }


  // Servo serializes inline SVG into a separate image. Give currentColor
  // an explicit source in that image, including after a live theme change.
  // Batch reads before writes and only visit changed parts of RUB's UI.
  let iconPalette;
  const iconRoots = new Set();
  function queueIcons(root) {
    if (!root || root.nodeType !== 1 || !root.isConnected || iconRoots.has(document.documentElement)) return;
    if (!root.childElementCount && !root.matches("svg.ic")) return;
    if (!iconRoots.size) requestAnimationFrame(paintIcons);
    // Hidden pages can defer animation frames for a long time. Keep their
    // pending list bounded even when a list is repeatedly rebuilt.
    if (root === document.documentElement || iconRoots.size >= 96) {
      iconRoots.clear();
      root = document.documentElement;
    }
    iconRoots.add(root);
  }
  function paintIcons() {
    const icons = new Set();
    for (const root of iconRoots) {
      if (!root.isConnected) continue;
      if (root.matches("svg.ic")) icons.add(root);
      else root.querySelectorAll("svg.ic").forEach(icon => icons.add(icon));
    }
    iconRoots.clear();
    const changes = [];
    for (const icon of icons) {
      const color = getComputedStyle(icon).color;
      if (color && icon.getAttribute("color") !== color) changes.push([icon, color]);
    }
    for (const [icon, color] of changes) icon.setAttribute("color", color);
  }
  new MutationObserver(records => {
    for (const record of records) {
      if (record.type === "childList") {
        for (const child of record.addedNodes) queueIcons(child);
      } else if (record.target !== document.body && record.target !== document.documentElement) {
        queueIcons(record.target);
      }
    }
  }).observe(document.documentElement, { subtree: true, childList: true, attributeFilter: ["class", "aria-pressed"] });
  for (const type of ["mouseover", "mouseout"]) {
    document.addEventListener(type, event => {
      const control = event.target.closest?.("button,.mi,.nv");
      if (control && !control.contains(event.relatedTarget)) queueIcons(control);
    });
  }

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

  // The native host reads the queue from the top-level document. No command,
  // URL or sensitive argument is ever printed to the developer console.
  const outbox = [];
  const notifyHost = console.debug.bind(console, "RUB:outbox");
  const sendHost = body => {
    if (outbox.length >= 256 || body.length > 2097152) return false;
    outbox.push(body);
    if (outbox.length === 1) notifyHost();
    return true;
  };
  Object.defineProperty(window, "__rubDrain", {value: () => outbox.splice(0)});

  const BRRR = {
    lang: "ko",
    settings: null,
    theme: "system",
    ic, esc, host, ICONS, THEMES, applyUi, themeValues,
    color: { hexRgb, rgbHex, lum, mix, alpha, onColor },
    themeName(t) { return t.names[BRRR.lang === "en" ? 1 : BRRR.lang === "ja" ? 2 : 0]; },
    call(cmd, args = {}) {
      return new Promise((res) => {
        const id = ++rid;
        pending.set(id, res);
        if (!sendHost(JSON.stringify(Object.assign({ cmd, rid: id }, args)))) {
          pending.delete(id);
          res({ok: false, error: "Message limit exceeded"});
        }
      });
    },
    send(cmd, args = {}) {
      sendHost(JSON.stringify(Object.assign({ cmd }, args)));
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
      if (BRRR.uiTheme !== undefined) applyUi(BRRR.uiTheme, BRRR.uiOpts || {});
    },
    applySettings(s, opts) {
      if (!s) return;
      BRRR.settings = s;
      BRRR.lang = s.language || s.lang || "ko";
      if (opts) BRRR.uiOpts = opts;
      BRRR.uiTheme = s.ui || null;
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
    fmtSpeed(bps) {
      if (!bps || bps < 1) return "";
      return BRRR.fmtBytes(Math.round(bps)) + "/s";
    },
    fmtEta(secs) {
      if (secs == null || secs < 0 || !Number.isFinite(secs)) return "";
      const s = Math.max(1, Math.round(secs));
      const h = Math.floor(s / 3600);
      const m = Math.floor((s % 3600) / 60);
      const sec = s % 60;
      let dur = "";
      if (h > 0) dur = BRRR.t("eta_hm", { h, m });
      else if (m > 0) dur = BRRR.t("eta_ms", { m, s: sec });
      else dur = BRRR.t("eta_s", { s: sec });
      return BRRR.t("eta_left", { v: dur });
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
    hasDropUrl(dt) {
      if (!dt || !dt.types) return false;
      const ts = Array.from(dt.types);
      return ts.includes("application/x-rub-url") || ts.includes("text/uri-list") || ts.includes("text/plain");
    },
    extractDropBookmark(dt, tab) {
      if (!dt) return null;
      const rawMeta = dt.getData("application/x-rub-url");
      if (rawMeta) {
        try {
          const m = JSON.parse(rawMeta);
          const u = String((m && m.url) || "").trim();
          if (u) return { url: u, title: String((m && m.title) || "").trim() || host(u) || u };
        } catch {}
      }
      const parseUrl = (s) => {
        const v = String(s || "").trim();
        if (!v || /[\r\n]/.test(v) || /\s/.test(v)) return "";
        if (/^(https?|file|ftp|rub|brrr|view-source):/i.test(v)) return v;
        if (/^(localhost|\d{1,3}(?:\.\d{1,3}){3}|[a-z0-9-]+(?:\.[a-z0-9-]+)+)(:\d+)?(\/|$)/i.test(v)) return "https://" + v;
        return "";
      };
      let url = "";
      const uriList = dt.getData("text/uri-list") || "";
      for (const line of uriList.split(/\r?\n/)) {
        const item = line.trim();
        if (!item || item.startsWith("#")) continue;
        url = parseUrl(item);
        if (url) break;
      }
      const plain = (dt.getData("text/plain") || "").trim();
      if (!url && plain) {
        url = parseUrl(plain.split(/\r?\n/)[0]);
      }
      if (!url) return null;
      let title = "";
      const html = dt.getData("text/html") || "";
      if (html) {
        try {
          const doc = new DOMParser().parseFromString(html, "text/html");
          const a = doc.querySelector("a[href]");
          const txt = (a ? a.textContent : "").replace(/\s+/g, " ").trim();
          if (txt) title = txt;
        } catch {}
      }
      if (!title && tab && (tab.raw === url || tab.url === url)) {
        title = (tab.title || "").trim();
      }
      if (!title && plain && plain !== url && !parseUrl(plain) && plain.length <= 160 && !plain.includes("\n")) {
        title = plain;
      }
      if (!title) {
        title = host(url) || url;
      }
      return { url, title };
    },
  };

  if (window.matchMedia) {
    window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => BRRR.applyTheme());
  }
  BRRR.on("settings", (s) => BRRR.applySettings(s));
  window.BRRR = BRRR;
})();
