(function () {
  const { ic, t } = BRRR;
  const $ = (id) => document.getElementById(id);
  const byKey = Object.fromEntries(PRESETS.map((p) => [p.key, p]));
  const ENGINES = [
    ["google", "Google", "google.com"], ["naver", "NAVER", "naver.com"], ["duckduckgo", "DuckDuckGo", "duckduckgo.com"],
    ["bing", "Bing", "bing.com"], ["daum", "Daum", "daum.net"], ["brave", "Brave", "search.brave.com"],
    ["ecosia", "Ecosia", "ecosia.org"], ["yahoojp", "Yahoo! JAPAN", "yahoo.co.jp"],
  ];
  const BGS = [
    ["auto", null],
    ["teal", false], ["dawn", false], ["sunset", false], ["night", false], ["forest", false], ["ocean", false], ["mono-light", true], ["mono-dark", false],
  ];
  const AI = ["gemini", "chatgpt", "claude", "perplexity", "copilot"];
  const COLORS = ["#ff1e1e", "#ff6f0f", "#ffbf00", "#03c75a", "#10a37f", "#14b8a6", "#3182f6", "#5865f2", "#816bff", "#e1306c", "#24292f", "#8a929e"];

  let id = 0;
  const nid = () => "t" + Date.now().toString(36) + (id++).toString(36);
  const tile = (key) => ({ id: nid(), title: presetName(byKey[key], BRRR.lang), url: byKey[key].url, preset: key, color: byKey[key].color, look: "glass" });
  // First-run shortcuts: widely used sites (each user customizes from here).
  const DEFAULT = () => ({
    v: 1,
    tiles: ["naver", "youtube", "google", "daum", "instagram", "daangn", "namu", "coupang", "netflix", "naverwebtoon", "papago", "navermap"].map(tile),
    bg: "auto", bgImage: "", dim: 0, cols: 7, size: "m", showSearch: true, showAi: true, ai: ["gemini", "chatgpt", "claude"], style: "auto", clock: false,
  });

  let cfg = null;
  let settings = {};

  function save() {
    BRRR.send("set_settings", { patch: { newtab: cfg } });
  }

  // ------------------------------------------------------------ render
  function render() {
    // background
    const bg = $("bg");
    bg.className = "bg";
    bg.style.backgroundImage = "";
    let light = false;
    if (cfg.bg === "custom" && cfg.bgImage) {
      bg.style.backgroundImage = `url("/api/bg?name=${encodeURIComponent(cfg.bgImage)}")`;
    } else {
      const b = BGS.find((x) => x[0] === cfg.bg) || BGS[0];
      bg.classList.add("bg-" + b[0]);
      // "auto": plain white in light mode, plain black in dark mode.
      light = b[1] === null ? !BRRR.isDark() : b[1];
    }
    document.body.classList.toggle("on-light", light);
    document.body.classList.toggle("bgauto", cfg.bg === "auto" || !BGS.some((x) => x[0] === cfg.bg) && cfg.bg !== "custom");
    $("dim").style.opacity = (cfg.dim || 0) / 100;

    // clock
    $("clock").classList.toggle("hidden", !cfg.clock);
    tickClock();

    // search
    $("search").classList.toggle("hidden", !cfg.showSearch);
    const e = ENGINES.find((x) => x[0] === settings.search_engine) || ENGINES[0];
    $("engine").innerHTML = `<img src="/api/favicon?domain=${e[2]}" alt=""><span></span>${ic("chevD", 13)}`;
    $("engine").querySelector("span").textContent = settings.search_engine === "custom" ? "Custom" : e[1];
    $("engine").querySelector("img").onerror = function () { this.remove(); };
    document.querySelector(".go").innerHTML = ic("search", 18);
    document.querySelector(".go").setAttribute("aria-label", t("o_search"));
    $("q").setAttribute("aria-label", t("nt_search_ph"));
    $("suggestions").setAttribute("aria-label", t("o_suggestions"));

    // AI shortcuts
    const ai = $("ai");
    ai.innerHTML = "";
    ai.classList.toggle("hidden", !cfg.showAi || !(cfg.ai || []).length);
    (cfg.ai || []).forEach((k) => {
      const p = byKey[k];
      if (!p) return;
      const a = document.createElement("a");
      a.href = p.url;
      a.innerHTML = `<img src="${BRRR.favicon(p.url)}" alt=""><span></span>`;
      a.querySelector("span").textContent = presetName(p, BRRR.lang);
      a.querySelector("img").onerror = function () { this.replaceWith(document.createRange().createContextualFragment(ic("sparkle", 18))); };
      ai.append(a);
    });

    // tiles
    const grid = $("grid");
    grid.innerHTML = "";
    grid.style.setProperty("--cols", cfg.cols || 7);
    grid.className = "grid size-" + (cfg.size || "m");
    cfg.tiles.forEach((tl, i) => grid.append(tileEl(tl, i)));
    const add = document.createElement("a");
    add.className = "tile add";
    add.href = "#";
    add.innerHTML = `<div class="ib">${ic("plus", 26)}</div><div class="nm"></div>`;
    add.querySelector(".nm").textContent = t("nt_add");
    add.onclick = (ev) => { ev.preventDefault(); openAdd(); };
    grid.append(add);

    $("customize").innerHTML = `${ic("palette", 15)}<span></span>`;
    $("customize").querySelector("span").textContent = t("nt_customize");
    BRRR.applyI18n();
  }

  function lookOf(tl) {
    if (cfg.style && cfg.style !== "auto") return cfg.style;
    return tl.look || (tl.preset ? "brand" : "glass");
  }

  function iconInto(box, tl) {
    const src = BRRR.favicon(tl.url);
    const letter = () => {
      box.innerHTML = "";
      const s = document.createElement("span");
      s.className = "letter";
      s.textContent = (tl.title || BRRR.host(tl.url) || "?").trim().charAt(0).toUpperCase();
      box.append(s);
      if (!box.closest(".look-brand")) box.style.background = tl.color || "#5b6370";
    };
    if (!src) return letter();
    const img = document.createElement("img");
    img.alt = "";
    img.src = src;
    img.onerror = letter;
    box.append(img);
  }

  function tileEl(tl, i) {
    const a = document.createElement("a");
    a.className = "tile look-" + lookOf(tl);
    a.href = tl.url;
    a.draggable = true;
    a.dataset.i = i;
    a.style.setProperty("--c", tl.color || "#5b6370");
    a.innerHTML = `<div class="ib"></div><div class="nm"></div><button class="more">${ic("more", 13)}</button>`;
    a.querySelector(".nm").textContent = tl.title;
    a.title = tl.url;
    iconInto(a.querySelector(".ib"), tl);
    a.querySelector(".more").onclick = (e) => { e.preventDefault(); e.stopPropagation(); tileMenu(i, e.clientX, e.clientY); };
    a.addEventListener("contextmenu", (e) => { e.preventDefault(); tileMenu(i, e.clientX, e.clientY); });
    a.addEventListener("dragstart", (e) => { e.dataTransfer.setData("text/brrr-tile", String(i)); a.classList.add("dragging"); });
    a.addEventListener("dragend", () => a.classList.remove("dragging"));
    a.addEventListener("dragover", (e) => { if (e.dataTransfer.types.includes("text/brrr-tile")) { e.preventDefault(); a.classList.add("drop-before"); } });
    a.addEventListener("dragleave", () => a.classList.remove("drop-before"));
    a.addEventListener("drop", (e) => {
      e.preventDefault();
      a.classList.remove("drop-before");
      const from = +e.dataTransfer.getData("text/brrr-tile");
      let to = i;
      if (from === to) return;
      const [m] = cfg.tiles.splice(from, 1);
      if (from < to) to -= 1;
      cfg.tiles.splice(to, 0, m);
      save();
      render();
    });
    return a;
  }

  function tileMenu(i, x, y) {
    const m = $("tilemenu");
    m.innerHTML = "";
    const add = (icon, label, fn, cls) => {
      const d = document.createElement("div");
      d.className = "mi " + (cls || "");
      d.innerHTML = `${ic(icon, 15)}<span></span>`;
      d.querySelector("span").textContent = label;
      d.onclick = () => { m.classList.add("hidden"); fn(); };
      m.append(d);
    };
    const tl = cfg.tiles[i];
    add("external", t("b_open_newtab"), () => BRRR.send("open_url", { url: tl.url, newtab: true }));
    add("edit", t("edit"), () => openEdit(i));
    add("trash", t("remove"), () => { cfg.tiles.splice(i, 1); save(); render(); }, "danger");
    m.classList.remove("hidden");
    m.style.left = Math.min(x, innerWidth - 170) + "px";
    m.style.top = Math.min(y, innerHeight - 120) + "px";
  }
  document.addEventListener("click", (e) => {
    if (!e.target.closest("#tilemenu")) $("tilemenu").classList.add("hidden");
    if (!e.target.closest("#engines") && !e.target.closest("#engine")) $("engines").classList.add("hidden");
  });

  // ------------------------------------------------------------ search
  const query = $("q"), suggestions = $("suggestions");
  let timer, revision = 0, draft = "", selected = -1;

  function dismissSuggestions(restore = false) {
    clearTimeout(timer);
    revision++;
    if (restore && selected >= 0) query.value = draft;
    selected = -1;
    suggestions.replaceChildren();
    suggestions.classList.add("hidden");
    query.setAttribute("aria-expanded", "false");
    query.removeAttribute("aria-activedescendant");
  }

  function search(text, suggested) {
    dismissSuggestions();
    if (text) BRRR.send("navigate", { text, search: suggested });
  }

  function suggest() {
    draft = query.value;
    const text = draft.trim();
    if (!text || !settings.search_suggest) return dismissSuggestions();
    // Keep the previous list until the new one arrives, so it does not jump on every key.
    clearTimeout(timer);
    revision++;
    suggestions.children[selected]?.setAttribute("aria-selected", "false");
    query.removeAttribute("aria-activedescendant");
    selected = -1;
    const current = revision;
    timer = setTimeout(async () => {
      const words = await BRRR.call("search_suggestions", { text });
      if (revision !== current || document.activeElement !== query) return;
      if (!words?.length) return dismissSuggestions();
      suggestions.replaceChildren();
      words.forEach((word, i) => {
        const row = document.createElement("button");
        row.type = "button";
        row.tabIndex = -1;
        row.id = "suggestion-" + i;
        row.setAttribute("role", "option");
        row.setAttribute("aria-selected", "false");
        row.innerHTML = ic("search", 17) + "<span></span>";
        BRRR.paintSuggestion(row.lastElementChild, word, text);
        row.onmousedown = (e) => e.preventDefault();
        row.onclick = () => { query.value = word; search(word, true); };
        suggestions.append(row);
      });
      suggestions.classList.remove("hidden");
      query.setAttribute("aria-expanded", "true");
    }, 120);
  }

  query.addEventListener("input", suggest);
  query.addEventListener("focus", () => {
    $("engines").classList.add("hidden");
    suggest();
  });
  query.addEventListener("blur", () => dismissSuggestions(true));
  query.addEventListener("keydown", (e) => {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === "Escape") {
      e.preventDefault();
      dismissSuggestions(true);
      return;
    }
    const rows = suggestions.children;
    if (!rows.length || (e.key !== "ArrowDown" && e.key !== "ArrowUp")) return;
    e.preventDefault();
    if (selected >= 0) rows[selected].setAttribute("aria-selected", "false");
    selected += e.key === "ArrowDown" ? 1 : -1;
    if (selected >= rows.length) selected = -1;
    if (selected < -1) selected = rows.length - 1;
    const row = rows[selected];
    query.value = row ? row.textContent : draft;
    if (row) {
      row.setAttribute("aria-selected", "true");
      query.setAttribute("aria-activedescendant", row.id);
      row.scrollIntoView({ block: "nearest" });
    } else {
      query.removeAttribute("aria-activedescendant");
    }
  });
  document.querySelector(".go").onmousedown = (e) => e.preventDefault();
  $("search").addEventListener("submit", (e) => {
    e.preventDefault();
    search(query.value.trim(), selected >= 0);
  });
  $("engine").onclick = () => {
    dismissSuggestions(true);
    const box = $("engines");
    if (!box.classList.contains("hidden")) return box.classList.add("hidden");
    box.innerHTML = '<div class="menu"></div>';
    const menu = box.firstChild;
    ENGINES.forEach(([k, name, dom]) => {
      const d = document.createElement("div");
      d.className = "mi" + (settings.search_engine === k ? " on" : "");
      d.innerHTML = `<img src="/api/favicon?domain=${dom}" alt=""><span></span>`;
      d.querySelector("span").textContent = name;
      d.onclick = () => { box.classList.add("hidden"); settings.search_engine = k; BRRR.send("set_settings", { patch: { search_engine: k } }); render(); };
      menu.append(d);
    });
    box.classList.remove("hidden");
  };

  function tickClock() {
    if (!cfg || !cfg.clock) return;
    const d = new Date();
    $("clock").textContent = d.toLocaleTimeString(BRRR.lang === "en" ? "en-US" : BRRR.lang === "ja" ? "ja-JP" : "ko-KR", { hour: "2-digit", minute: "2-digit" });
  }
  setInterval(tickClock, 15000);

  // ------------------------------------------------------------ modal helpers
  function modal(title) {
    const back = document.createElement("div");
    back.className = "modal-back";
    back.innerHTML = `<div class="modal"><header><span></span><span class="spacer"></span><button class="icon-btn">${ic("x", 16)}</button></header><div class="content"></div></div>`;
    back.querySelector("header span").textContent = title;
    const closeM = () => back.remove();
    back.querySelector("header .icon-btn").onclick = closeM;
    back.addEventListener("mousedown", (e) => { if (e.target === back) closeM(); });
    document.addEventListener("keydown", function esc(e) { if (e.key === "Escape") { closeM(); document.removeEventListener("keydown", esc); } });
    document.body.append(back);
    return { back, box: back.querySelector(".content"), close: closeM };
  }

  function presetTile(p, added) {
    const d = document.createElement("div");
    d.className = "ptile look-brand";
    d.style.setProperty("--c", p.color);
    d.innerHTML = `<div class="ib"></div><div class="nm"></div>${added ? `<span class="chk">${ic("check", 12)}</span>` : ""}`;
    d.querySelector(".nm").textContent = presetName(p, BRRR.lang);
    iconInto(d.querySelector(".ib"), { url: p.url, title: presetName(p, BRRR.lang), color: p.color });
    return d;
  }

  function openAdd() {
    const m = modal(t("nt_add_site"));
    m.box.innerHTML = `<div class="tabsw"><button data-t="p" class="on"></button><button data-t="c"></button></div><div class="body"></div>`;
    const [bp, bc] = m.box.querySelectorAll(".tabsw button");
    bp.textContent = t("nt_presets");
    bc.textContent = t("nt_custom");
    const body = m.box.querySelector(".body");
    let cat = "all", q = "";
    function showPresets() {
      body.innerHTML = `<input class="input" style="width:100%;margin-bottom:10px"><div class="cats"></div><div class="pgrid"></div>`;
      const inp = body.querySelector("input");
      inp.placeholder = t("nt_preset_search");
      inp.value = q;
      inp.oninput = () => { q = inp.value; fill(); };
      const cats = body.querySelector(".cats");
      PRESET_CATS.forEach((c) => {
        const b = document.createElement("button");
        b.textContent = t("cat_" + c);
        if (c === cat) b.className = "on";
        b.onclick = () => { cat = c; cats.querySelectorAll("button").forEach((x) => x.classList.toggle("on", x === b)); fill(); };
        cats.append(b);
      });
      function fill() {
        const g = body.querySelector(".pgrid");
        g.innerHTML = "";
        PRESETS.filter((p) => (cat === "all" || p.cat === cat) && (!q || p.names.join(" ").toLowerCase().includes(q.toLowerCase()) || p.url.includes(q.toLowerCase()))).forEach((p) => {
          const added = cfg.tiles.some((x) => x.preset === p.key || x.url === p.url);
          const el = presetTile(p, added);
          el.onclick = () => {
            if (added) {
              cfg.tiles = cfg.tiles.filter((x) => !(x.preset === p.key || x.url === p.url));
            } else {
              cfg.tiles.push({ id: nid(), title: presetName(p, BRRR.lang), url: p.url, preset: p.key, color: p.color, look: "brand" });
            }
            save();
            render();
            fill();
          };
          g.append(el);
        });
      }
      fill();
      setTimeout(() => inp.focus(), 30);
    }
    bp.onclick = () => { bp.classList.add("on"); bc.classList.remove("on"); showPresets(); };
    bc.onclick = () => { bc.classList.add("on"); bp.classList.remove("on"); customForm(body, null, m.close); };
    showPresets();
  }

  function customForm(body, idx, done) {
    const cur = idx != null ? Object.assign({}, cfg.tiles[idx]) : { id: nid(), title: "", url: "", color: COLORS[6], look: "glass" };
    body.innerHTML = `<div class="form-grid">
      <div class="preview"></div>
      <label><span></span><input class="input" name="title"></label>
      <label><span></span><input class="input" name="url" placeholder="https://"></label>
      <label><span></span><div class="swatches"></div></label>
      <label><span></span><div class="seg"><button data-l="glass"></button><button data-l="brand"></button><button data-l="solid"></button></div></label>
    </div><footer style="padding:16px 0 4px;display:flex;justify-content:flex-end;gap:8px"><button class="btn" data-a="c"></button><button class="btn primary" data-a="s"></button></footer>`;
    const spans = body.querySelectorAll("label > span");
    spans[0].textContent = t("nt_title");
    spans[1].textContent = t("nt_url");
    spans[2].textContent = t("nt_color");
    spans[3].textContent = t("nt_style");
    const ti = body.querySelector('[name="title"]'), ui = body.querySelector('[name="url"]');
    ti.value = cur.title;
    ui.value = cur.url;
    const sw = body.querySelector(".swatches");
    const preview = () => {
      const p = body.querySelector(".preview");
      p.innerHTML = "";
      const fake = Object.assign({}, cur, { title: ti.value || "?", url: normUrl(ui.value) || "" });
      const el = tileEl(fake, -1);
      el.onclick = (e) => e.preventDefault();
      el.querySelector(".more").remove();
      el.style.color = "var(--text)";
      el.className = "tile look-" + (cur.look || "glass");
      el.querySelector(".nm").style.textShadow = "none";
      p.style.background = "linear-gradient(160deg,#127d79,#4fa996)";
      p.style.borderRadius = "12px";
      p.style.padding = "16px";
      el.style.color = "#fff";
      p.append(el);
    };
    COLORS.forEach((c) => {
      const b = document.createElement("button");
      b.style.background = c;
      if (c === cur.color) b.className = "on";
      b.onclick = (e) => { e.preventDefault(); cur.color = c; sw.querySelectorAll("button").forEach((x) => x.classList.toggle("on", x === b)); preview(); };
      sw.append(b);
    });
    body.querySelectorAll(".seg button").forEach((b) => {
      b.textContent = t("nt_" + b.dataset.l);
      b.classList.toggle("on", (cur.look || "glass") === b.dataset.l);
      b.onclick = (e) => { e.preventDefault(); cur.look = b.dataset.l; body.querySelectorAll(".seg button").forEach((x) => x.classList.toggle("on", x === b)); preview(); };
    });
    ti.oninput = ui.oninput = preview;
    preview();
    const [bc, bs] = body.querySelectorAll("footer button");
    bc.textContent = t("cancel");
    bs.textContent = t("save");
    bc.onclick = done;
    bs.onclick = () => {
      const url = normUrl(ui.value);
      if (!url) { ui.focus(); return; }
      cur.url = url;
      cur.title = ti.value.trim() || BRRR.host(url) || url;
      if (idx != null) cfg.tiles[idx] = cur;
      else cfg.tiles.push(cur);
      save();
      render();
      done();
    };
    setTimeout(() => (idx != null ? ti : ui).focus(), 30);
  }

  function normUrl(v) {
    v = (v || "").trim();
    if (!v) return "";
    if (!/^[a-z][a-z0-9+.-]*:/i.test(v)) v = "https://" + v;
    try { return new URL(v).href; } catch (e) { return ""; }
  }

  function openEdit(i) {
    const m = modal(t("nt_edit_site"));
    m.box.innerHTML = '<div class="body"></div>';
    customForm(m.box.querySelector(".body"), i, m.close);
  }

  // ------------------------------------------------------------ customize drawer
  function openDrawer() {
    const d = $("drawer");
    d.innerHTML = `<header><span></span><span class="spacer"></span><button class="icon-btn">${ic("x", 16)}</button></header><div class="body"></div>`;
    d.querySelector("header span").textContent = t("nt_customize");
    d.querySelector("header .icon-btn").onclick = () => d.classList.remove("open");
    const body = d.querySelector(".body");
    const h = (k) => { const e = document.createElement("h4"); e.textContent = t(k); body.append(e); };

    h("nt_bg");
    const bgs = document.createElement("div");
    bgs.className = "bgs";
    BGS.forEach(([k]) => {
      const b = document.createElement("button");
      b.className = "bg-" + k + (cfg.bg === k ? " on" : "");
      if (k === "auto") b.title = t("nt_bg_auto");
      b.onclick = () => { cfg.bg = k; save(); render(); openDrawer(); };
      bgs.append(b);
    });
    const cb = document.createElement("button");
    cb.className = "custom" + (cfg.bg === "custom" ? " on" : "");
    if (cfg.bgImage) { cb.style.backgroundImage = `url("/api/bg?name=${encodeURIComponent(cfg.bgImage)}")`; cb.style.backgroundSize = "cover"; }
    else cb.innerHTML = `${ic("image", 14)}<span></span>`;
    if (cb.querySelector("span")) cb.querySelector("span").textContent = t("nt_bg_custom");
    cb.onclick = async () => {
      const r = await BRRR.call("pick_bg");
      if (r && r.ok) { cfg.bg = "custom"; cfg.bgImage = r.name; save(); render(); openDrawer(); }
      else if (cfg.bgImage) { cfg.bg = "custom"; save(); render(); openDrawer(); }
    };
    bgs.append(cb);
    body.append(bgs);
    body.append(rangeRow("nt_dim", 0, 70, cfg.dim || 0, (v) => { cfg.dim = v; render(); }, save));

    h("nt_layout");
    body.append(rangeRow("nt_cols", 4, 10, cfg.cols || 7, (v) => { cfg.cols = v; render(); }, save));
    body.append(segRow("nt_size", [["s", "nt_small"], ["m", "nt_medium"], ["l", "nt_large"]], cfg.size || "m", (v) => { cfg.size = v; save(); render(); }));
    body.append(segRow("nt_style", [["auto", "s_theme_system"], ["glass", "nt_glass"], ["brand", "nt_brand"], ["solid", "nt_solid"]], cfg.style || "auto", (v) => { cfg.style = v; save(); render(); }, { auto: "Auto" }));
    body.append(switchRow("nt_show_search", cfg.showSearch, (v) => { cfg.showSearch = v; save(); render(); }));
    body.append(switchRow("nt_clock", cfg.clock, (v) => { cfg.clock = v; save(); render(); }));

    h("nt_ai");
    body.append(switchRow("nt_show_ai", cfg.showAi, (v) => { cfg.showAi = v; save(); render(); }));
    const checks = document.createElement("div");
    checks.className = "checks";
    AI.forEach((k) => {
      const p = byKey[k];
      const l = document.createElement("label");
      l.innerHTML = `<input type="checkbox"><img src="${BRRR.favicon(p.url)}" alt=""><span></span>`;
      l.querySelector("span").textContent = presetName(p, BRRR.lang);
      const c = l.querySelector("input");
      c.checked = (cfg.ai || []).includes(k);
      c.onchange = () => {
        const set = new Set(cfg.ai || []);
        c.checked ? set.add(k) : set.delete(k);
        cfg.ai = AI.filter((x) => set.has(x));
        save();
        render();
      };
      checks.append(l);
    });
    body.append(checks);

    const reset = document.createElement("button");
    reset.className = "btn danger";
    reset.style.marginTop = "24px";
    reset.textContent = t("nt_reset");
    reset.onclick = () => { cfg = DEFAULT(); save(); render(); openDrawer(); };
    body.append(reset);
    d.classList.add("open");
  }

  function rangeRow(k, min, max, val, oninput, onchange) {
    const r = document.createElement("div");
    r.className = "drow";
    r.innerHTML = `<span></span><input type="range" min="${min}" max="${max}" value="${val}">`;
    r.firstChild.textContent = t(k);
    const inp = r.querySelector("input");
    inp.oninput = () => oninput(+inp.value);
    inp.onchange = () => onchange();
    return r;
  }
  function segRow(k, opts, val, fn, raw) {
    const r = document.createElement("div");
    r.className = "drow";
    r.innerHTML = `<span></span><div class="seg"></div>`;
    r.firstChild.textContent = t(k);
    const seg = r.querySelector(".seg");
    opts.forEach(([v, lk]) => {
      const b = document.createElement("button");
      b.textContent = raw && raw[v] ? raw[v] : t(lk);
      if (v === val) b.className = "on";
      b.onclick = () => { seg.querySelectorAll("button").forEach((x) => x.classList.toggle("on", x === b)); fn(v); };
      seg.append(b);
    });
    return r;
  }
  function switchRow(k, val, fn) {
    const r = document.createElement("div");
    r.className = "drow";
    r.innerHTML = `<span></span><label class="switch"><input type="checkbox"><span></span></label>`;
    r.firstChild.textContent = t(k);
    const c = r.querySelector("input");
    c.checked = !!val;
    c.onchange = () => fn(c.checked);
    return r;
  }

  $("customize").onclick = openDrawer;
  if (window.matchMedia) window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => cfg && render());
  if (location.hash === "#customize") setTimeout(openDrawer, 50);

  // ------------------------------------------------------------ boot
  function adopt(s) {
    if (!s?.search_suggest || settings.search_engine !== s.search_engine || !s.newtab?.showSearch) {
      dismissSuggestions(true);
    }
    settings = s || {};
    BRRR.applySettings(settings);
    const nt = settings.newtab;
    if (nt && nt.v && Array.isArray(nt.tiles)) {
      cfg = Object.assign(DEFAULT(), nt);
      return false;
    }
    cfg = DEFAULT();
    return true;
  }

  BRRR.on("settings", (s) => {
    adopt(s);
    document.title = t("new_tab");
    render();
  });

  BRRR.call("get_state").then((st) => {
    const fresh = adopt(st.settings);
    if (fresh) save();
    document.title = t("new_tab");
    render();
  });
})();
