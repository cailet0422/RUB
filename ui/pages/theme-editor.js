// Theme editor used by the settings page (section "theme").
window.ThemeEditor = (function () {
  const { ic, t, THEMES, color } = BRRR;
  const ACCENTS = ["#10a493", "#00a37a", "#2563eb", "#7c3aed", "#db2777", "#ea580c", "#ca8a04", "#16a34a", "#0891b2", "#e11d48", "#111827", "#64748b"];
  const FONTS = [["", "th_font_default"], ["Malgun Gothic", "맑은 고딕"], ["Segoe UI", "Segoe UI"], ["Pretendard", "Pretendard"], ["Noto Sans KR", "Noto Sans KR"], ["NanumGothic", "나눔고딕"], ["NanumSquare", "나눔스퀘어"], ["Gulim", "굴림"], ["Yu Gothic UI", "Yu Gothic UI"], ["Meiryo", "Meiryo"], ["Arial", "Arial"], ["Consolas", "Consolas"]];
  let ui = {}, save = () => {}, root = null, timer = null;

  function commit(now) {
    clearTimeout(timer);
    if (now) save(ui);
    else timer = setTimeout(() => save(ui), 250);
  }
  function setKey(k, v, now) {
    if (v === null || v === undefined || v === "") delete ui[k];
    else ui[k] = v;
    preview();
    commit(now);
  }

  function preview() {
    const box = root && root.querySelector(".th-preview");
    if (!box) return;
    const v = BRRR.themeValues(ui);
    const dark = document.documentElement.dataset.theme === "dark";
    const frame = v.frame || (dark ? "#1d1f23" : "#e6eaef");
    const toolbar = v.toolbar || (dark ? "#2c2f35" : "#ffffff");
    const accent = v.accent || (dark ? "#2ec5b1" : "#10a493");
    const ft = v.frameText || color.onColor(frame), tt = v.toolbarText || color.onColor(toolbar);
    const r = ui.radius != null && ui.radius !== "" ? +ui.radius : 10;
    const style = ui.tabStyle || "rounded";
    const tabs = box.querySelector(".pv-tabs");
    tabs.style.background = ui.frameImage ? `url("${ui.frameImage}") center/cover, ${frame}` : frame;
    tabs.style.alignItems = style === "pill" ? "center" : "flex-end";
    box.querySelectorAll(".pv-tab").forEach((el, i) => {
      const act = i === 0;
      el.style.color = act ? (style === "underline" ? ft : tt) : color.alpha(ft, 0.7);
      el.style.background = act && style !== "underline" ? toolbar : "transparent";
      el.style.borderRadius = style === "pill" ? "14px" : style === "rounded" ? `${r}px ${r}px 0 0` : "0";
      el.style.boxShadow = act && style === "underline" ? `inset 0 -3px 0 ${accent}` : "none";
      el.style.height = style === "pill" ? "24px" : "28px";
      el.style.fontFamily = ui.font ? `"${ui.font}"` : "";
    });
    const tool = box.querySelector(".pv-tool");
    tool.style.background = toolbar;
    tool.style.color = color.alpha(tt, 0.7);
    const omni = box.querySelector(".pv-omni");
    const darkT = color.lum(toolbar) < 0.42;
    omni.style.background = ui.omnibox === "outline" ? "transparent" : darkT ? color.mix(toolbar, "#000000", 0.28) : color.mix(toolbar, "#000000", 0.06);
    omni.style.border = ui.omnibox === "outline" ? `1px solid ${color.mix(toolbar, tt, 0.2)}` : "1px solid transparent";
    omni.style.borderRadius = ui.omnibox === "square" ? `${Math.max(3, r * 0.7)}px` : "14px";
    omni.style.color = color.alpha(tt, 0.75);
    omni.style.fontFamily = ui.font ? `"${ui.font}"` : "";
    box.querySelector(".pv-btn").style.background = accent;
    box.querySelector(".pv-btn").style.color = color.lum(accent) < 0.42 ? "#fff" : "#111";
    box.querySelector(".pv-btn2").style.color = accent;
    box.querySelector(".pv-btn2").style.border = `1.5px solid ${accent}`;
    root.querySelectorAll(".th-card").forEach((c) => c.classList.toggle("on", c.dataset.key === (ui.preset || "default") && !ui.frame && !ui.toolbar && !ui.accent));
  }

  function row(label, ...nodes) {
    const r = document.createElement("div");
    r.className = "th-row";
    const l = document.createElement("div");
    l.className = "lbl";
    l.textContent = t(label);
    r.append(l, ...nodes);
    return r;
  }
  function seg(key, opts, def) {
    const s = document.createElement("div");
    s.className = "seg";
    opts.forEach(([v, lk]) => {
      const b = document.createElement("button");
      b.textContent = t(lk);
      if ((ui[key] || def) === v) b.className = "on";
      b.onclick = () => { s.querySelectorAll("button").forEach((x) => x.classList.toggle("on", x === b)); setKey(key, v === def ? null : v, true); };
      s.append(b);
    });
    return s;
  }
  function range(key, min, max, def, unit) {
    const wrap = document.createElement("div");
    wrap.className = "row";
    const i = document.createElement("input");
    i.type = "range"; i.min = min; i.max = max; i.step = key === "fontSize" ? 0.5 : 1;
    i.value = ui[key] != null ? ui[key] : def;
    const v = document.createElement("span");
    v.className = "val";
    v.textContent = i.value + unit;
    i.oninput = () => { v.textContent = i.value + unit; setKey(key, +i.value === def ? null : +i.value); };
    wrap.append(i, v);
    return wrap;
  }
  function colorRow(key, label, autoFn) {
    const wrap = document.createElement("div");
    wrap.className = "row";
    const i = document.createElement("input");
    i.type = "color";
    const cur = BRRR.themeValues(ui)[key];
    i.value = cur || autoFn();
    i.oninput = () => setKey(key, i.value);
    i.onchange = () => commit(true);
    const auto = document.createElement("button");
    auto.className = "btn sm";
    auto.textContent = t("th_auto");
    auto.onclick = () => { delete ui[key]; i.value = BRRR.themeValues(ui)[key] || autoFn(); preview(); commit(true); };
    wrap.append(i, auto);
    return row(label, wrap);
  }

  function build(card, current, onSave) {
    ui = Object.assign({}, current || {});
    save = onSave;
    root = card;
    card.innerHTML = "";
    const wrap = document.createElement("div");
    wrap.className = "th-wrap";
    card.append(wrap);

    // preview
    const pv = document.createElement("div");
    pv.className = "th-preview";
    pv.innerHTML = `<div class="pv-tabs"><div class="pv-tab"><i></i><span>RUB</span></div><div class="pv-tab"><i></i><span>YouTube</span></div><div class="pv-tab"><i></i><span>NAVER</span></div></div>
      <div class="pv-tool"><span class="pv-dot"></span><span class="pv-dot"></span><div class="pv-omni">rub://newtab</div><span class="pv-dot"></span><span class="pv-dot"></span></div>
      <div class="pv-body"><span class="pv-btn">RUB</span><span class="pv-btn pv-btn2">${t("th_preview")}</span></div>`;
    wrap.append(pv);

    // presets
    const pl = document.createElement("div");
    pl.className = "lbl";
    pl.dataset.thFollow = "presets";
    pl.style.fontWeight = "700";
    pl.textContent = t("th_presets");
    wrap.append(pl);
    const grid = document.createElement("div");
    grid.className = "th-presets";
    grid.dataset.thGroup = "presets";
    THEMES.forEach((th) => {
      const dark = document.documentElement.dataset.theme === "dark";
      const f = th.frame || (dark ? "#1d1f23" : "#e6eaef"), tb = th.toolbar || (dark ? "#2c2f35" : "#ffffff"), ac = th.accent || (dark ? "#2ec5b1" : "#10a493");
      const c = document.createElement("button");
      c.className = "th-card";
      c.dataset.key = th.key;
      c.innerHTML = `<div class="sw"><div class="f" style="background:${f}"></div><div class="t" style="background:${tb}"><i style="background:${ac}"></i><i style="background:${color.alpha(color.onColor(tb), 0.25)}"></i></div></div><div class="nm"></div>`;
      c.querySelector(".nm").textContent = BRRR.themeName(th);
      c.onclick = () => {
        ui.preset = th.key;
        delete ui.frame; delete ui.toolbar; delete ui.accent; delete ui.frameText; delete ui.toolbarText;
        build(card, ui, onSave);
        commit(true);
      };
      grid.append(c);
    });
    wrap.append(grid);
    const sep = () => { const s = document.createElement("div"); s.className = "th-sep"; return s; };
    wrap.append(sep());

    // colors
    const dark = document.documentElement.dataset.theme === "dark";
    const accWrap = document.createElement("div");
    accWrap.className = "row";
    const acc = document.createElement("input");
    acc.type = "color";
    acc.value = BRRR.themeValues(ui).accent || (dark ? "#2ec5b1" : "#10a493");
    acc.oninput = () => setKey("accent", acc.value);
    acc.onchange = () => commit(true);
    const sw = document.createElement("div");
    sw.className = "th-sw";
    ACCENTS.forEach((a) => {
      const b = document.createElement("button");
      b.style.background = a;
      if (ui.accent === a) b.className = "on";
      b.onclick = () => { acc.value = a; sw.querySelectorAll("button").forEach((x) => x.classList.toggle("on", x === b)); setKey("accent", a, true); };
      sw.append(b);
    });
    const sys = document.createElement("button");
    sys.className = "btn sm";
    sys.innerHTML = `${ic("monitor", 13)}<span></span>`;
    sys.querySelector("span").textContent = t("th_system_accent");
    sys.onclick = async () => { const r = await BRRR.call("accent_color"); if (r && r.color) { acc.value = r.color; setKey("accent", r.color, true); } };
    accWrap.append(acc, sw, sys);
    wrap.append(row("th_accent", accWrap));
    wrap.append(colorRow("frame", "th_frame", () => (dark ? "#1d1f23" : "#e6eaef")));
    wrap.append(colorRow("toolbar", "th_toolbar", () => (dark ? "#2c2f35" : "#ffffff")));
    wrap.append(sep());

    // shapes & layout
    wrap.append(row("th_tab_style", seg("tabStyle", [["rounded", "th_rounded"], ["pill", "th_pill"], ["square", "th_square"], ["underline", "th_underline"]], "rounded")));
    wrap.append(row("th_radius", range("radius", 0, 18, 10, "px")));
    wrap.append(row("th_density", seg("density", [["compact", "th_compact"], ["normal", "th_normal"], ["comfortable", "th_comfortable"]], "normal")));
    wrap.append(row("th_omnibox", seg("omnibox", [["filled", "th_filled"], ["outline", "th_outline"], ["square", "th_square"]], "filled")));
    wrap.append(row("th_tab_width", range("tabMax", 120, 320, 232, "px")));
    const home = document.createElement("label");
    home.className = "switch";
    home.innerHTML = '<input type="checkbox"><span></span>';
    home.querySelector("input").checked = ui.showHome !== false;
    home.querySelector("input").onchange = (e) => setKey("showHome", e.target.checked ? null : false, true);
    wrap.append(row("th_home", home));
    wrap.append(sep());

    // font
    const fs = document.createElement("select");
    fs.className = "input";
    FONTS.forEach(([v, l]) => {
      const o = document.createElement("option");
      o.value = v;
      o.textContent = v ? l : t(l);
      o.style.fontFamily = v ? `"${v}"` : "";
      if ((ui.font || "") === v) o.selected = true;
      fs.append(o);
    });
    fs.onchange = () => setKey("font", fs.value || null, true);
    const fontRow = row("th_font", fs);
    fontRow.dataset.kw = "폰트 글꼴 font";
    wrap.append(fontRow);
    const fsRow = row("th_font_size", range("fontSize", 11, 15, 12.5, "px"));
    fsRow.dataset.kw = "폰트 글꼴 글자 크기 font size";
    wrap.append(fsRow);
    wrap.append(sep());

    // frame image
    const imgWrap = document.createElement("div");
    imgWrap.className = "row";
    const pick = document.createElement("button");
    pick.className = "btn sm";
    pick.innerHTML = `${ic("image", 13)}<span></span>`;
    pick.querySelector("span").textContent = t("th_pick");
    pick.onclick = async () => { const r = await BRRR.call("pick_theme_image"); if (r && r.ok) setKey("frameImage", r.url, true); };
    const clr = document.createElement("button");
    clr.className = "btn sm ghost";
    clr.textContent = t("th_clear");
    clr.onclick = () => setKey("frameImage", null, true);
    imgWrap.append(pick, clr);
    wrap.append(row("th_frame_img", imgWrap));

    // Chrome Web Store theme
    const cws = document.createElement("div");
    cws.className = "row";
    cws.style.flex = "1";
    const ci = document.createElement("input");
    ci.className = "input";
    ci.style.flex = "1";
    ci.placeholder = "https://chromewebstore.google.com/detail/...";
    const ntp = document.createElement("label");
    ntp.className = "row";
    ntp.style.cssText = "gap:6px;font-size:12px;white-space:nowrap";
    ntp.innerHTML = '<input type="checkbox" checked><span></span>';
    ntp.querySelector("span").textContent = t("th_chrome_ntp");
    const go = document.createElement("button");
    go.className = "btn sm primary";
    go.textContent = t("th_apply");
    const st = document.createElement("div");
    st.className = "status";
    go.onclick = async () => {
      if (!ci.value.trim()) return;
      st.className = "status";
      st.textContent = t("loading");
      const r = await BRRR.call("theme_import", { value: ci.value.trim() });
      if (!r || !r.ok) { st.className = "status err"; st.textContent = (r && r.error) || "error"; return; }
      const th = r.theme;
      ui = Object.assign({}, ui, { preset: "default" });
      ["frame", "toolbar", "frameText", "toolbarText", "frameImage", "toolbarImage"].forEach((k) => { if (th[k]) ui[k] = th[k]; else delete ui[k]; });
      if (th.accent) ui.accent = th.accent;
      save(ui);
      if (r.ntp && ntp.querySelector("input").checked) {
        const s = BRRR.settings || {};
        const nt = Object.assign({}, s.newtab || {}, { bg: "custom", bgImage: r.ntp });
        if (nt.v) BRRR.send("set_settings", { patch: { newtab: nt } });
      }
      st.className = "status ok";
      st.textContent = `${t("th_applied")}: ${th.name}`;
      build(card, ui, onSave);
    };
    cws.append(ci, ntp, go);
    const cwsRow = row("th_chrome", cws);
    cwsRow.dataset.thGroup = "cws";
    cwsRow.dataset.kw = "크롬 chrome 웹스토어 web store theme 테마";
    wrap.append(cwsRow);
    const cd = document.createElement("div");
    cd.className = "note";
    cd.dataset.thFollow = "cws";
    cd.style.cssText = "font-size:12px;color:var(--text-3);margin:-8px 0 0 162px";
    cd.textContent = t("th_chrome_d");
    st.dataset.thFollow = "cws";
    wrap.append(cd, st);
    wrap.append(sep());

    // code & reset
    const codeRow = document.createElement("div");
    codeRow.className = "row";
    const copy = document.createElement("button");
    copy.className = "btn sm";
    copy.innerHTML = `${ic("copy", 13)}<span></span>`;
    copy.querySelector("span").textContent = t("th_copy_code");
    copy.onclick = async () => {
      const code = "RUB-THEME:" + btoa(unescape(encodeURIComponent(JSON.stringify(ui))));
      await BRRR.call("copy_text", { text: code });
      BRRR.flash(t("copied"));
    };
    const paste = document.createElement("button");
    paste.className = "btn sm";
    paste.innerHTML = `${ic("upload", 13)}<span></span>`;
    paste.querySelector("span").textContent = t("th_paste_code");
    paste.onclick = () => {
      const code = prompt(t("th_paste_ph"));
      if (!code) return;
      try {
        const obj = JSON.parse(decodeURIComponent(escape(atob(code.trim().replace(/^(RUB|BRRR)-THEME:/, "")))));
        if (typeof obj !== "object" || Array.isArray(obj)) throw 0;
        ui = obj;
        save(ui);
        build(card, ui, onSave);
      } catch (e) { BRRR.flash(t("th_invalid")); }
    };
    const reset = document.createElement("button");
    reset.className = "btn sm danger";
    reset.textContent = t("th_reset");
    reset.onclick = () => { ui = {}; save(ui); build(card, ui, onSave); };
    codeRow.append(copy, paste, reset);
    wrap.append(row("th_code", codeRow));
    preview();
  }

  return { build };
})();
