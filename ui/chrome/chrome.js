(function () {
  const { ic, t, esc } = BRRR;
  const $ = (id) => document.getElementById(id);
  const S = { tabs: [], active: 0, state: {}, editing: false };
  const tabsEl = $("tabs"), addr = $("addr"), omni = $("omnibox");
  const KIND = new URLSearchParams(location.search).get("kind") || "normal";
  const OS = new URLSearchParams(location.search).get("os") || "windows";
  document.body.classList.add("kind-" + KIND, "os-" + OS);
  const applyLook = (st) => BRRR.applySettings({ language: st.lang, theme: st.theme, ui: st.ui }, { chrome: true, kind: KIND });
  function renderBadge() {
    const b = $("wbadge");
    if (KIND === "incognito") b.innerHTML = `${ic("incognito", 15)}<span>${esc(t("win_incognito"))}</span>`;
    else if (KIND === "mobile") b.innerHTML = `${ic("phone", 14)}<span>${esc(t("win_mobile"))}</span>`;
  }

  // static icons
  $("newtab").innerHTML = ic("plus", 17);
  $("back").innerHTML = ic("back", 18);
  $("fwd").innerHTML = ic("forward", 18);
  $("home").innerHTML = ic("home", 18);
  $("ext").innerHTML = ic("puzzle", 18);
  $("media").insertAdjacentHTML("afterbegin", ic("video", 18));
  $("capture").innerHTML = ic("camera", 18);
  $("menu").innerHTML = ic("more", 18);
  $("dl").innerHTML = `<svg class="ring hidden" viewBox="0 0 26 26"><circle class="bg" cx="13" cy="13" r="11"/><circle class="fg" cx="13" cy="13" r="11" stroke-dasharray="69.1" stroke-dashoffset="69.1"/></svg>${ic("download", 17)}`;
  document.querySelector('[data-win="min"]').innerHTML = ic("winMin", 16);
  document.querySelector('[data-win="close"]').innerHTML = ic("winClose", 16);

  const rectOf = (el) => {
    const r = el.getBoundingClientRect();
    return { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
  };
  const popup = (kind, el, align, extra) => BRRR.send("popup", Object.assign({ kind, rect: rectOf(el), align: align || "right" }, extra || {}));

  function setMax(m) {
    document.body.classList.toggle("max", !!m);
    const b = document.querySelector('[data-win="max"]');
    b.innerHTML = ic(m ? "winRestore" : "winMax", 16);
    b.dataset.tip = m ? "restore" : "maximize";
    b.title = t(b.dataset.tip);
  }

  // ------------------------------------------------------------ tabs
  function tabIcon(tab) {
    if (tab.loading && !tab.sleeping) return '<div class="spinner"></div>';
    if (tab.internal) return '<div class="logo-mini"><img src="/shared/rub16.png" alt=""></div>';
    if (tab.favicon) return `<img src="${esc(tab.favicon)}" alt="">`;
    return ic("globe", 15);
  }

  function tabEl(id) {
    let el = tabsEl.querySelector(`.tab[data-id="${id}"]`);
    if (!el) {
      el = document.createElement("div");
      el.className = "tab";
      el.dataset.id = id;
      el.innerHTML = `<span class="tab-sep"></span><span class="tab-icon"></span><span class="tab-title"></span><button class="tab-audio hidden"></button><button class="tab-close">${ic("x", 13)}</button>`;
      el.querySelector(".tab-close").title = t("close");
      bindTab(el, id);
    }
    return el;
  }

  function updateTab(tab) {
    const el = tabEl(tab.id);
    el.classList.toggle("active", tab.id === S.active);
    el.classList.toggle("sleeping", !!tab.sleeping);
    const title = tab.newtab ? t("new_tab") : tab.title || tab.url || t("new_tab");
    const tt = el.querySelector(".tab-title");
    if (tt.textContent !== title) tt.textContent = title;
    el.title = tab.newtab ? title : `${title}\n${tab.url}`;
    const iconHtml = tabIcon(tab);
    const ie = el.querySelector(".tab-icon");
    if (ie.dataset.h !== iconHtml) {
      ie.dataset.h = iconHtml;
      ie.innerHTML = iconHtml;
      const img = ie.querySelector("img");
      if (img) img.onerror = () => { ie.innerHTML = ic("globe", 15); };
    }
    const au = el.querySelector(".tab-audio");
    au.classList.toggle("hidden", !(tab.audio || tab.muted));
    au.innerHTML = ic(tab.muted ? "mute" : "volume", 13);
    au.title = t(tab.muted ? "t_unmute" : "t_mute");
  }

  function renderTabs() {
    const ids = new Set(S.tabs.map((x) => x.id));
    tabsEl.querySelectorAll(".tab").forEach((el) => { if (!ids.has(+el.dataset.id)) el.remove(); });
    S.tabs.forEach((tab, i) => {
      const el = tabEl(tab.id);
      if (tabsEl.children[i] !== el) tabsEl.insertBefore(el, tabsEl.children[i] || null);
      updateTab(tab);
    });
    sizeTabs();
  }

  function sizeTabs() {
    const els = tabsEl.querySelectorAll(".tab");
    els.forEach((el) => el.classList.toggle("narrow", el.getBoundingClientRect().width < 70));
  }

  function bindTab(el, id) {
    let drag = null;
    el.addEventListener("pointerdown", (e) => {
      if (e.button !== 0 || e.target.closest("button")) return;
      drag = { x: e.clientX, moved: false, startLeft: el.offsetLeft };
      el.setPointerCapture(e.pointerId);
      if (id !== S.active) BRRR.send("activate_tab", { id });
    });
    el.addEventListener("pointermove", (e) => {
      if (!drag) return;
      const dx = e.clientX - drag.x;
      if (!drag.moved && Math.abs(dx) < 6) return;
      drag.moved = true;
      el.classList.add("dragging");
      el.style.transform = `translateX(${dx}px)`;
    });
    const end = (e) => {
      if (!drag) return;
      if (drag.moved) {
        const others = [...tabsEl.querySelectorAll(".tab")].filter((x) => x !== el);
        const cx = el.getBoundingClientRect().left + el.offsetWidth / 2;
        let idx = others.findIndex((o) => cx < o.getBoundingClientRect().left + o.offsetWidth / 2);
        if (idx < 0) idx = others.length;
        el.classList.remove("dragging");
        el.style.transform = "";
        BRRR.send("move_tab", { id, index: idx });
      }
      drag = null;
    };
    el.addEventListener("pointerup", end);
    el.addEventListener("pointercancel", end);
    el.addEventListener("auxclick", (e) => { if (e.button === 1) { e.preventDefault(); BRRR.send("close_tab", { id }); } });
    el.addEventListener("mousedown", (e) => { if (e.button === 1) e.preventDefault(); });
    el.addEventListener("contextmenu", (e) => { e.preventDefault(); BRRR.send("tab_menu", { id, x: e.clientX, y: e.clientY }); });
    el.querySelector(".tab-close").addEventListener("click", (e) => { e.stopPropagation(); BRRR.send("close_tab", { id }); });
    el.querySelector(".tab-audio").addEventListener("click", (e) => { e.stopPropagation(); BRRR.send("mute_tab", { id }); });
  }

  // ------------------------------------------------------------ toolbar state
  function activeTab() { return S.tabs.find((x) => x.id === S.active); }

  function renderNav() {
    const tab = activeTab();
    if (!tab) return;
    $("back").disabled = !tab.back;
    $("fwd").disabled = !tab.fwd;
    const rl = $("reload");
    rl.innerHTML = ic(tab.loading ? "x" : "reload", 18);
    rl.dataset.tip = tab.loading ? "stop" : "reload";
    rl.title = t(rl.dataset.tip);
    if (!S.editing) addr.value = tab.url || "";
    const si = $("siteicon");
    si.className = "siteicon" + (tab.secure ? " secure" : "");
    si.innerHTML = tab.internal ? '<div class="logo-mini"><img src="/shared/rub16.png" alt=""></div>' : tab.raw && tab.raw.startsWith("file:") ? ic("file", 15) : ic(tab.secure ? "lock" : tab.newtab ? "search" : "globe", 15);
    const key = $("keybtn");
    key.classList.toggle("hidden", !(tab.pw > 0 || tab.pwPending));
    key.classList.toggle("pending", !!tab.pwPending);
    key.innerHTML = ic("key", 16);
    const star = $("star");
    star.classList.toggle("on", !!tab.bookmarked);
    star.innerHTML = ic(tab.bookmarked ? "starFill" : "star", 16);
    star.classList.toggle("hidden", !!tab.newtab);
    const z = $("zoomchip");
    z.classList.toggle("hidden", Math.abs((tab.zoom || 1) - 1) < 0.01);
    z.textContent = Math.round((tab.zoom || 1) * 100) + "%";
    const mb = $("mediabadge");
    mb.classList.toggle("hidden", !tab.media);
    mb.textContent = tab.media > 9 ? "9+" : tab.media || "";
    $("media").classList.toggle("has", !!tab.media);
    const sb = $("storebtn");
    sb.classList.toggle("hidden", !tab.store);
    sb.innerHTML = `${ic("puzzle", 15)}<span>${esc(t("add_to_brrr"))}</span>`;
  }

  function renderDl(d) {
    if (!d) return;
    S.state.downloads = d;
    const b = $("dl"), ring = b.querySelector(".ring"), fg = ring.querySelector(".fg");
    const active = d.active > 0;
    b.classList.toggle("active", active);
    ring.classList.toggle("hidden", !active);
    ring.classList.toggle("indet", active && d.progress < 0);
    const p = d.progress < 0 ? 0.25 : d.progress;
    fg.setAttribute("stroke-dashoffset", String(69.1 * (1 - p)));
    b.title = active ? `${t("downloads")} · ${d.progress >= 0 ? Math.round(d.progress * 100) + "%" : t("st_progress")}` : t("downloads");
  }

  function renderPinned() {
    const box = $("pinned");
    box.innerHTML = "";
    (S.state.pinnedExt || []).forEach((e) => {
      const b = document.createElement("button");
      b.className = "tb";
      b.title = e.name;
      b.innerHTML = e.icon ? `<img src="/api/ext-icon?dir=${encodeURIComponent(e.dir)}&file=${encodeURIComponent(e.icon)}" alt="">` : ic("puzzle", 17);
      const img = b.querySelector("img");
      if (img) img.onerror = () => { b.innerHTML = ic("puzzle", 17); };
      b.onclick = () => BRRR.send("ext_open", { id: e.id, rect: rectOf(b) });
      box.appendChild(b);
    });
  }

  // ------------------------------------------------------------ bookmark bar
  function bmIcon(n) {
    if (n.type === "folder") return `<span class="fi">${ic("folder", 15)}</span>`;
    const src = BRRR.favicon(n.url);
    return src ? `<img src="${src}" alt="">` : ic("globe", 14);
  }

  function renderBar() {
    const bar = $("bmbar");
    bar.classList.toggle("hidden", !S.state.showBookmarkBar);
    if (!S.state.showBookmarkBar) return;
    const items = S.state.bar || [];
    bar.innerHTML = "";
    if (!items.length) {
      bar.innerHTML = `<span class="bm-empty"></span><button class="bm-link"></button>`;
      bar.querySelector(".bm-empty").textContent = t("bm_empty");
      const l = bar.querySelector(".bm-link");
      l.textContent = t("import");
      l.onclick = () => BRRR.send("open_page", { name: "bookmarks" });
      return;
    }
    items.forEach((n) => {
      const b = document.createElement("button");
      b.className = "bm-item";
      b.dataset.id = n.id;
      b.title = n.type === "folder" ? n.title : `${n.title}\n${n.url}`;
      b.innerHTML = `${bmIcon(n)}<span class="t"></span>`;
      b.querySelector(".t").textContent = n.title || BRRR.host(n.url);
      if (!n.title && n.type !== "folder") b.querySelector(".t").textContent = n.url;
      const img = b.querySelector("img");
      if (img) img.onerror = () => img.replaceWith(document.createRange().createContextualFragment(ic("globe", 14)));
      b.addEventListener("click", (e) => {
        if (n.type === "folder") popup("bm_folder", b, "left", { id: n.id });
        else BRRR.send("bm_open", { id: n.id, newtab: e.ctrlKey || e.metaKey, background: e.ctrlKey && !e.shiftKey });
      });
      b.addEventListener("auxclick", (e) => { if (e.button === 1 && n.type !== "folder") BRRR.send("bm_open", { id: n.id, newtab: true, background: true }); });
      bar.appendChild(b);
    });
    fitBar();
  }

  function fitBar() {
    const bar = $("bmbar");
    const old = bar.querySelector(".bm-overflow");
    if (old) old.remove();
    const items = [...bar.querySelectorAll(".bm-item")];
    items.forEach((i) => (i.style.display = ""));
    const max = bar.clientWidth - 46;
    const hidden = [];
    items.forEach((i) => {
      if (i.offsetLeft + i.offsetWidth > max) { i.style.display = "none"; hidden.push(+i.dataset.id); }
    });
    if (hidden.length) {
      const o = document.createElement("button");
      o.className = "bm-item bm-overflow";
      o.innerHTML = ic("chevR", 14) + ic("chevR", 14).replace('class="ic ', 'style="margin-left:-11px" class="ic ');
      o.title = t("more");
      o.onclick = () => popup("bm_overflow", o, "right", { ids: hidden });
      bar.appendChild(o);
    }
  }

  // ------------------------------------------------------------ address bar
  addr.addEventListener("focus", () => {
    omni.classList.add("focus");
    setTimeout(() => addr.select(), 0);
  });
  addr.addEventListener("blur", () => {
    omni.classList.remove("focus");
    S.editing = false;
    const tab = activeTab();
    if (tab) addr.value = tab.url || "";
    setTimeout(() => BRRR.send("omni_close"), 160);
  });
  addr.addEventListener("input", () => {
    S.editing = true;
    BRRR.send("omni_input", { text: addr.value, rect: rectOf(omni) });
  });
  addr.addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      BRRR.send("omni_key", { dir: e.key === "ArrowDown" ? "down" : "up" });
    } else if (e.key === "Enter") {
      e.preventDefault();
      const v = addr.value.trim();
      if (!v) return;
      BRRR.send("omni_close");
      BRRR.send("navigate", { text: v, newtab: e.altKey });
      S.editing = false;
      addr.blur();
    } else if (e.key === "Escape") {
      const tab = activeTab();
      addr.value = (tab && tab.url) || "";
      S.editing = false;
      BRRR.send("omni_close");
      BRRR.send("focus_content");
    }
  });

  // ------------------------------------------------------------ buttons
  $("newtab").onclick = () => BRRR.send("new_tab");
  $("back").onclick = () => BRRR.send("back");
  $("fwd").onclick = () => BRRR.send("forward");
  $("reload").onclick = () => { const tab = activeTab(); BRRR.send(tab && tab.loading ? "stop" : "reload"); };
  $("home").onclick = () => BRRR.send("home");
  $("star").onclick = () => popup("star", $("star"), "right");
  $("keybtn").onclick = () => { const tab = activeTab(); popup(tab && tab.pwPending ? "pw_save" : "pw_site", $("keybtn"), "right"); };
  $("ext").onclick = () => popup("extensions", $("ext"), "right");
  $("media").onclick = () => popup("media", $("media"), "right");
  $("capture").onclick = () => popup("capture", $("capture"), "right");
  $("dl").onclick = () => popup("downloads", $("dl"), "right");
  $("menu").onclick = () => popup("menu", $("menu"), "right");
  $("storebtn").onclick = () => BRRR.send("ext_install_current");
  $("zoomchip").onclick = () => BRRR.send("action", { name: "zoom_reset" });

  document.querySelectorAll("[data-win]").forEach((b) => (b.onclick = () => BRRR.send("win", { action: b.dataset.win })));
  const tabbar = $("tabbar");
  tabbar.addEventListener("mousedown", (e) => {
    if (e.button !== 0) return;
    if (e.target !== tabbar && !e.target.classList.contains("drag-fill") && e.target !== tabsEl) return;
    if (e.detail === 2) BRRR.send("win", { action: "max" });
    else BRRR.send("win", { action: "drag" });
  });
  tabbar.addEventListener("dblclick", (e) => {
    if (e.target === tabbar || e.target.classList.contains("drag-fill") || e.target === tabsEl) e.preventDefault();
  });
  $("edge-n").onmousedown = () => BRRR.send("win", { action: "resize", dir: "n" });
  $("edge-nw").onmousedown = () => BRRR.send("win", { action: "resize", dir: "nw" });
  $("edge-ne").onmousedown = () => BRRR.send("win", { action: "resize", dir: "ne" });
  document.addEventListener("contextmenu", (e) => { if (!e.target.closest("input")) e.preventDefault(); });

  window.addEventListener("resize", () => { sizeTabs(); fitBar(); });

  // ------------------------------------------------------------ messages
  BRRR.on("state", (st) => {
    S.state = Object.assign(S.state, st);
    applyLook(st);
    renderBadge();
    setMax(st.maximized);
    renderBar();
    renderPinned();
    renderDl(st.downloads);
    renderTabs();
    renderNav();
  });
  BRRR.on("tabs", (d) => { S.tabs = d.tabs; S.active = d.active; renderTabs(); renderNav(); });
  BRRR.on("tab", (tab) => {
    const i = S.tabs.findIndex((x) => x.id === tab.id);
    if (i >= 0) S.tabs[i] = tab;
    updateTab(tab);
    if (tab.id === S.active) renderNav();
  });
  BRRR.on("bar", (bar) => { S.state.bar = bar; renderBar(); });
  BRRR.on("downloads", renderDl);
  BRRR.on("pinned_ext", (p) => { S.state.pinnedExt = p; renderPinned(); });
  BRRR.on("win", (w) => setMax(w.maximized));
  BRRR.on("focus_address", () => { addr.focus(); addr.select(); });
  BRRR.on("open_star", () => popup("star", $("star"), "right"));
  BRRR.on("pw_prompt", () => setTimeout(() => { const k = $("keybtn"); if (!k.classList.contains("hidden")) popup("pw_save", k, "right"); }, 60));
  BRRR.on("settings", () => {});
  BRRR.on("omni_sel", (v) => { addr.value = v; });
  BRRR.on("omni_done", () => { S.editing = false; });

  BRRR.applyI18n();
  BRRR.uiOpts = { chrome: true, kind: KIND };
  BRRR.applyUi({}, { chrome: true, kind: KIND });
  setMax(false);
  BRRR.send("ui_ready");
})();
