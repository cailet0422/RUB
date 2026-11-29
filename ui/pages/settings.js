(function () {
  const { ic, t } = BRRR;
  const $ = (id) => document.getElementById(id);
  let S = {}, ST = {};
  $("logo").classList.add("ruby");
  $("logo").innerHTML = '<img src="/shared/rub.png" alt="">';

  const ENGINES = [
    ["google", "Google", "google.com"], ["naver", "NAVER", "naver.com"], ["duckduckgo", "DuckDuckGo", "duckduckgo.com"],
    ["bing", "Bing", "bing.com"], ["daum", "Daum", "daum.net"], ["brave", "Brave Search", "search.brave.com"],
    ["ecosia", "Ecosia", "ecosia.org"], ["yahoojp", "Yahoo! JAPAN", "yahoo.co.jp"], ["custom", "Custom", ""],
  ];
  const set = (patch) => { Object.assign(S, patch); BRRR.send("set_settings", { patch }); };
  const mins = (arr) => arr.map((n) => [n, n === 0 ? t("s_off") : n + t("s_min")]);

  const SECTIONS = [
    { id: "general", icon: "settings", title: "s_general", rows: [
      { type: "select", key: "language", label: "s_language", desc: "s_language_d", options: () => [["ko", "한국어"], ["en", "English"], ["ja", "日本語"]] },
      { type: "select", key: "startup", label: "s_startup", options: () => [["newtab", t("s_startup_new")], ["restore", t("s_startup_restore")]] },
      { type: "text", key: "home_url", label: "s_home" },
      { type: "switch", key: "mouse_gestures", label: "s_mouse_gestures", desc: "s_mouse_gestures_d", when: () => ST.os === "windows" },
    ] },
    { id: "appearance", icon: "sun", title: "s_appearance", rows: [
      { type: "seg", key: "theme", label: "s_theme", options: () => [["system", t("s_theme_system")], ["light", t("s_theme_light")], ["dark", t("s_theme_dark")]] },
      { type: "switch", key: "show_bookmark_bar", label: "s_bm_bar" },
      { type: "switch", key: "force_dark_web", label: "s_force_dark", desc: "s_force_dark_d", restart: true, when: () => ST.os !== "linux" },
    ] },
    { id: "theme", icon: "brush", title: "s_theme_custom", custom: (card) => ThemeEditor.build(card, S.ui || {}, (ui) => set({ ui: Object.assign({}, ui) })) },
    { id: "search", icon: "search", title: "s_search", custom: engines },
    { id: "newtab", icon: "grid", title: "s_newtab", rows: [
      { type: "button", label: "s_newtab_open", desc: "s_newtab_d", btn: "s_newtab_open", fn: () => BRRR.send("navigate", { text: "rub://newtab#customize" }) },
    ] },
    { id: "downloads", icon: "download", title: "s_downloads", rows: [
      { type: "path", key: "download_dir", label: "s_dl_dir", def: () => ST.downloadDir },
      { type: "switch", key: "ask_download", label: "s_ask_dl" },
      { type: "switch", key: "auto_sort_downloads", label: "s_auto_sort" },
    ] },
    { id: "capture", icon: "camera", title: "s_capture", rows: [
      { type: "path", key: "capture_dir", label: "s_cap_dir", def: () => ST.captureDir },
      { type: "switch", key: "capture_copy", label: "s_cap_copy", desc: "s_cap_keys" },
    ] },
    { id: "video", icon: "video", title: "s_video", custom: video },
    { id: "performance", icon: "activity", title: "s_performance", rows: [
      { type: "switch", key: "hw_accel", label: "s_hw_accel", desc: "s_hw_accel_d", restart: true },
      { type: "select", key: "tab_sleep_minutes", num: true, label: "s_sleep", desc: "s_sleep_d", options: () => mins([0, 5, 10, 30, 60]) },
      { type: "select", key: "tab_discard_minutes", num: true, label: "s_discard", desc: "s_discard_d", options: () => mins([0, 30, 60, 120, 240]) },
      { type: "button", label: "s_task", desc: "s_task_d", btn: "open", fn: () => BRRR.send("action", { name: "task_manager" }) },
    ] },
    { id: "passwords", icon: "key", title: "s_passwords", rows: [
      { type: "switch", key: "pw_offer_save", label: "pw_offer" },
      { type: "switch", key: "pw_autofill", label: "pw_autofill" },
      { type: "button", label: "s_pw_open", desc: "pw_hello_off", btn: "open", fn: () => BRRR.send("open_page", { name: "passwords" }) },
    ] },
    { id: "privacy", icon: "lock", title: "s_privacy", custom: privacy },
    { id: "system", icon: "download", title: "s_system", custom: system },
    { id: "about", icon: "info", title: "s_about", custom: about },
  ];

  function row(r) {
    const el = document.createElement("div");
    el.className = "set-row";
    el.innerHTML = `<div class="lbl"><b></b>${r.desc ? "<small></small>" : ""}</div><div class="ctl"></div>`;
    el.querySelector("b").textContent = t(r.label);
    if (r.desc) el.querySelector("small").textContent = t(r.desc);
    const ctl = el.querySelector(".ctl");
    const v = S[r.key];
    if (r.type === "switch") {
      ctl.innerHTML = '<label class="switch"><input type="checkbox"><span></span></label>';
      const c = ctl.querySelector("input");
      c.checked = !!v;
      c.onchange = () => {
        set({ [r.key]: c.checked });
        if (r.restart && !ctl.querySelector(".restart-btn")) {
          // Engine-level settings: offer to restart right here.
          const b = document.createElement("button");
          b.className = "btn sm primary restart-btn";
          b.textContent = t("s_restart_now");
          b.onclick = () => BRRR.send("action", { name: "restart_browser" });
          ctl.prepend(b);
        }
      };
    } else if (r.type === "select") {
      const s = document.createElement("select");
      s.className = "input";
      r.options().forEach(([val, label]) => {
        const o = document.createElement("option");
        o.value = val;
        o.textContent = label;
        if (String(val) === String(v)) o.selected = true;
        s.append(o);
      });
      s.onchange = () => set({ [r.key]: r.num ? +s.value : s.value });
      ctl.append(s);
    } else if (r.type === "seg") {
      const seg = document.createElement("div");
      seg.className = "seg";
      r.options().forEach(([val, label]) => {
        const b = document.createElement("button");
        b.textContent = label;
        if (val === v) b.className = "on";
        b.onclick = () => { seg.querySelectorAll("button").forEach((x) => x.classList.toggle("on", x === b)); set({ [r.key]: val }); };
        seg.append(b);
      });
      ctl.append(seg);
    } else if (r.type === "text") {
      const i = document.createElement("input");
      i.className = "input";
      i.style.width = "300px";
      i.value = v || "";
      i.onchange = () => set({ [r.key]: i.value.trim() });
      ctl.append(i);
    } else if (r.type === "path") {
      ctl.innerHTML = `<span class="path"></span><button class="btn sm"></button>`;
      const p = ctl.querySelector(".path");
      p.textContent = v || (r.def && r.def()) || "";
      p.title = p.textContent;
      const b = ctl.querySelector("button");
      b.textContent = t("s_change");
      b.onclick = async () => {
        const res = await BRRR.call("pick_folder");
        if (res && res.path) { set({ [r.key]: res.path }); p.textContent = res.path; p.title = res.path; }
      };
    } else if (r.type === "button") {
      const b = document.createElement("button");
      b.className = "btn sm" + (r.danger ? " danger" : "");
      b.textContent = t(r.btn || r.label);
      b.onclick = r.fn;
      ctl.append(b);
    }
    return el;
  }

  function engines(card) {
    const g = document.createElement("div");
    g.className = "engines-grid";
    ENGINES.forEach(([k, name, dom]) => {
      const b = document.createElement("button");
      b.className = "engine-card" + (S.search_engine === k ? " on" : "");
      b.innerHTML = dom ? `<img src="/api/favicon?domain=${dom}" alt=""><span></span>` : `${ic("edit", 18)}<span></span>`;
      b.querySelector("span").textContent = name;
      const img = b.querySelector("img");
      if (img) img.onerror = () => img.remove();
      b.onclick = () => { set({ search_engine: k }); build(); };
      g.append(b);
    });
    card.append(g);
    if (S.search_engine === "custom") {
      const r = row({ type: "text", key: "custom_search", label: "s_custom_engine" });
      r.querySelector("input").placeholder = "https://example.com/search?q=%s";
      card.append(r);
    }
    card.append(row({ type: "switch", key: "search_suggest", label: "s_suggest" }));
  }

  // A path field for an external program: type a path, browse, or find it automatically.
  function toolRow(card, o) {
    const tools = ST.tools || {};
    const found = tools[o.tool];
    const r = document.createElement("div");
    r.className = "set-row";
    r.innerHTML = `<div class="lbl"><b></b><small></small></div><div class="ctl"><input class="input" style="width:260px"><button class="btn sm" data-a="browse"></button><button class="btn sm" data-a="detect"></button></div>`;
    r.querySelector("b").textContent = t(o.label);
    const small = r.querySelector("small");
    small.append(document.createTextNode(t(o.desc) + " "));
    const st = document.createElement("span");
    st.className = found ? "tag-ok" : "tag-no";
    st.textContent = found ? `${t(S[o.key] ? "s_using" : "s_found_auto")}: ${found}` : (S[o.key] ? t("s_path_bad") : t("s_not_found"));
    small.append(st, document.createTextNode(" · "));
    const a = document.createElement("a");
    a.href = o.link;
    a.target = "_blank";
    a.textContent = t("s_get_tool");
    small.append(a);
    const inp = r.querySelector("input");
    inp.value = S[o.key] || "";
    inp.placeholder = t("s_auto_ph");
    inp.onchange = () => { set({ [o.key]: inp.value.trim() }); setTimeout(refreshTools, 200); };
    const browse = r.querySelector('[data-a="browse"]');
    browse.textContent = t("s_browse");
    browse.onclick = async () => {
      const res = await BRRR.call("pick_file");
      if (res && res.path) { inp.value = res.path; set({ [o.key]: res.path }); setTimeout(refreshTools, 200); }
    };
    // Auto-detect: search the usual places and use what was found (clears a broken manual path).
    const det = r.querySelector('[data-a="detect"]');
    det.textContent = t("s_detect_auto");
    det.onclick = async () => {
      const res = await BRRR.call("detect_tools", { auto: true });
      if (res && res[o.tool]) {
        set({ [o.key]: "" });
        BRRR.flash(`${t("s_found")}: ${res[o.tool]}`);
      } else {
        BRRR.flash(t("s_not_found"));
      }
      setTimeout(refreshTools, 200);
    };
    card.append(r);
  }

  function privacy(card) {
    if (ST.os === "windows") {
      card.append(row({ type: "switch", key: "ad_blocking", label: "s_ad_blocking", desc: "s_ad_blocking_d" }));
      const allowRow = document.createElement("div");
      allowRow.className = "set-row";
      allowRow.style.flexWrap = "wrap";
      allowRow.innerHTML = `<div class="lbl"><b></b><small></small></div><div class="ctl" style="flex-wrap:wrap;justify-content:flex-end"></div>`;
      allowRow.querySelector("b").textContent = t("s_adblock_allow");
      allowRow.querySelector("small").textContent = t("s_adblock_allow_d");
      const ctl = allowRow.querySelector(".ctl");
      const list = S.adblock_allowlist || [];
      if (!list.length) {
        const empty = document.createElement("span");
        empty.className = "muted";
        empty.style.fontSize = "12px";
        empty.textContent = t("s_adblock_allow_none");
        ctl.append(empty);
      } else {
        list.forEach((host) => {
          const chip = document.createElement("span");
          chip.className = "chip";
          chip.style.gap = "6px";
          const txt = document.createElement("span");
          txt.textContent = host;
          const x = document.createElement("button");
          x.className = "icon-btn";
          x.style.cssText = "width:18px;height:18px";
          x.innerHTML = ic("x", 12);
          x.title = t("remove");
          x.onclick = () => {
            const next = (S.adblock_allowlist || []).filter((h) => h !== host);
            set({ adblock_allowlist: next });
            build();
          };
          chip.append(txt, x);
          ctl.append(chip);
        });
      }
      card.append(allowRow);
    }
    card.append(row({ type: "button", label: "s_clear_history", btn: "remove", danger: true, fn: async () => { if (confirm(t("h_clear_confirm"))) { await BRRR.call("history_clear"); BRRR.flash(t("s_cleared")); } } }));
    card.append(row({ type: "button", label: "s_clear_data", btn: "remove", danger: true, fn: () => BRRR.send("action", { name: "open_clear_data" }) }));
  }

  function video(card) {
    toolRow(card, { tool: "ytdlp", key: "ytdlp_path", label: "s_ytdlp", desc: "s_ytdlp_d", link: "https://github.com/yt-dlp/yt-dlp/releases/latest" });
    toolRow(card, { tool: "ffmpeg", key: "ffmpeg_path", label: "s_ffmpeg_path", desc: "s_ffmpeg_d", link: "https://ffmpeg.org/download.html" });
    const n = document.createElement("div");
    n.className = "set-row";
    n.innerHTML = `<div class="lbl"><small></small></div>`;
    n.querySelector("small").textContent = t("media_note");
    card.append(n);
  }

  let UP = null, DEF = null, sysCard = null;
  function system(card) {
    sysCard = card;
    card.innerHTML = "";
    const u = UP || {};
    // version + update
    const r1 = document.createElement("div");
    r1.className = "set-row";
    r1.innerHTML = `<div class="lbl"><b></b><small></small></div><div class="ctl"></div>`;
    r1.querySelector("b").textContent = `${t("up_current")} · v${u.current || ST.version || ""}`;
    const st = {
      checking: t("up_checking"), uptodate: t("up_uptodate"), available: `${t("up_available")} · v${u.latest}`,
      downloading: `${t("up_downloading")} · ${Math.round((u.progress || 0) * 100)}%`, ready: `${t("up_ready")} · v${u.latest}`,
      manual: `${t("up_available")} · v${u.latest} — ${t("up_manual_d")}`, error: `${t("up_error")}: ${u.error || ""}`,
    }[u.state] || (u.enabled === false ? t("up_dev") : "");
    r1.querySelector("small").textContent = st;
    const ctl = r1.querySelector(".ctl");
    const btn = (label, fn, primary) => { const b = document.createElement("button"); b.className = "btn sm" + (primary ? " primary" : ""); b.textContent = t(label); b.onclick = fn; ctl.append(b); return b; };
    if (u.state === "ready") btn("up_restart_long", () => BRRR.send("update_restart"), true);
    else if (u.state === "available") btn("up_download", () => BRRR.send("update_download"), true);
    else if (u.state === "manual") btn("up_page", () => BRRR.send("update_page"), true);
    const c = btn("up_check", async () => { UP = await BRRR.call("update_check"); system(card); });
    c.disabled = u.state === "checking" || u.state === "downloading";
    card.append(r1);
    const r2 = row({ type: "switch", key: "auto_update", label: "up_auto", desc: "up_auto_d" });
    card.append(r2);
    // default browser
    const r3 = document.createElement("div");
    r3.className = "set-row";
    r3.innerHTML = `<div class="lbl"><b></b><small></small></div><div class="ctl"></div>`;
    r3.querySelector("b").textContent = t("db_title");
    const isDef = DEF && DEF.isDefault;
    r3.querySelector("small").textContent = isDef ? t("db_is") : `${t("db_not")} · ${t("db_hint")}`;
    if (!isDef) {
      const b = document.createElement("button");
      b.className = "btn sm primary";
      b.textContent = t("db_set");
      b.onclick = async () => {
        await BRRR.call("default_set");
        // Windows Settings is open; reflect the change when the user comes back.
        let n = 0;
        const poll = setInterval(async () => {
          DEF = await BRRR.call("default_status");
          if (DEF.isDefault || ++n > 60) { clearInterval(poll); system(card); }
        }, 2000);
      };
      r3.querySelector(".ctl").append(b);
    } else {
      const ok = document.createElement("span");
      ok.className = "tag-ok";
      ok.innerHTML = ic("check", 16);
      r3.querySelector(".ctl").append(ok);
    }
    card.append(r3);
  }
  BRRR.on("update", (u) => { UP = u; if (sysCard) system(sysCard); });

  async function refreshTools() {
    const r = await BRRR.call("detect_tools");
    ST.tools = r;
    build();
  }

  function about(card) {
    [["s_version", ST.version], ["s_webview", (ST.engine || "WebView2") + " " + (ST.webview || "")], ["s_data", ST.dataDir]].forEach(([k, v]) => {
      const r = document.createElement("div");
      r.className = "set-row";
      r.innerHTML = `<div class="lbl"><b></b></div><div class="ctl"><span class="path" style="direction:ltr"></span></div>`;
      r.querySelector("b").textContent = t(k);
      r.querySelector(".path").textContent = v || "";
      card.append(r);
    });
  }

  function build() {
    document.title = t("s_title");
    const nav = $("nav"), content = $("content");
    const scrollY = content.scrollTop;
    nav.innerHTML = "";
    content.innerHTML = `<div class="topbar"><h1></h1></div>`;
    content.querySelector("h1").textContent = t("s_title");
    // Features the engine on this OS doesn't have (passwords need Windows for now).
    SECTIONS.filter((sec) => !(sec.id === "passwords" && ST.passwords === false)).forEach((sec) => {
      const a = document.createElement("a");
      a.innerHTML = `${ic(sec.icon, 16)}<span></span>`;
      a.querySelector("span").textContent = t(sec.title);
      a.dataset.id = sec.id;
      a.onclick = () => document.getElementById("sec-" + sec.id).scrollIntoView({ behavior: "smooth" });
      nav.append(a);
      const s = document.createElement("section");
      s.className = "section";
      s.id = "sec-" + sec.id;
      s.innerHTML = `<h2>${ic(sec.icon, 16)}<span></span></h2><div class="set-card"></div>`;
      s.querySelector("h2 span").textContent = t(sec.title);
      const card = s.querySelector(".set-card");
      if (sec.custom) sec.custom(card);
      else sec.rows.filter((r) => !r.when || r.when()).forEach((r) => card.append(row(r)));
      content.append(s);
    });
    content.scrollTop = scrollY;
    spy();
    if (location.hash && !build.done) {
      const el = document.getElementById("sec-" + location.hash.slice(1));
      if (el) el.scrollIntoView();
    }
    build.done = true;
  }

  function spy() {
    const content = $("content");
    let cur = SECTIONS[0].id;
    SECTIONS.forEach((s) => {
      const el = document.getElementById("sec-" + s.id);
      if (el && el.offsetTop - content.scrollTop < 120) cur = s.id;
    });
    $("nav").querySelectorAll("a").forEach((a) => a.classList.toggle("on", a.dataset.id === cur));
  }
  $("content").addEventListener("scroll", spy);

  BRRR.on("goto_section", (id) => {
    const el = document.getElementById("sec-" + id);
    if (el) el.scrollIntoView({ behavior: "smooth" });
  });
  BRRR.on("settings", (s) => {
    const rebuild = s.language !== S.language || JSON.stringify(s.adblock_allowlist || []) !== JSON.stringify(S.adblock_allowlist || []);
    S = s;
    if (rebuild) build();
  });

  BRRR.call("get_state").then(async (st) => {
    ST = st;
    UP = await BRRR.call("update_status");
    DEF = await BRRR.call("default_status");
    S = st.settings;
    BRRR.applySettings(S);
    document.title = t("s_title");
    build();
  });
})();
