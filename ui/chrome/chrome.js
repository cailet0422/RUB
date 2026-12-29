(function () {
  const { ic, t, esc } = BRRR;
  const $ = (id) => document.getElementById(id);
  const S = { tabs: [], active: 0, state: {}, editing: false };
  // Text typed in the address bar but not opened yet, by tab.
  const drafts = new Map();
  const tabsEl = $("tabs"), addr = $("addr"), omni = $("omnibox");
  const KIND = new URLSearchParams(location.search).get("kind") || "normal";
  const OS = new URLSearchParams(location.search).get("os") || "windows";
  document.body.classList.add("kind-" + KIND, "os-" + OS);
  const applyLook = (st) => BRRR.applySettings({ language: st.lang, theme: st.theme, ui: st.ui }, { chrome: true, kind: KIND });
  function renderBadge() {
    const b = $("wbadge");
    if (KIND === "incognito") b.innerHTML = `${ic("incognito", 15)}<span>${esc(t("win_incognito"))}</span>`;
    else if (KIND === "mobile") b.innerHTML = `${ic("phone", 14)}<span>${esc(t("win_mobile"))}</span>`;
    else if (KIND === "webapp") {
      const app = S.state.webApp;
      b.innerHTML = `<img src="${esc(app?.icon || "/shared/rub16.png")}" alt=""><span>${esc(app?.name || t("web_app_badge"))}</span>`;
    }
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
  $("appmenu").innerHTML = ic("more", 18);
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
    el.classList.toggle("pinned", !!tab.pinned);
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

  let lastScrolledActive = 0;
  function renderTabs() {
    const ids = new Set(S.tabs.map((x) => x.id));
    tabsEl.querySelectorAll(".tab").forEach((el) => { if (!ids.has(+el.dataset.id)) el.remove(); });
    S.tabs.forEach((tab, i) => {
      const el = tabEl(tab.id);
      if (tabsEl.children[i] !== el) tabsEl.insertBefore(el, tabsEl.children[i] || null);
      updateTab(tab);
    });
    sizeTabs();
    showActive();
  }

  function showActive() {
    if (S.active && S.active !== lastScrolledActive) {
      lastScrolledActive = S.active;
      const activeEl = tabsEl.querySelector(`.tab[data-id="${S.active}"]`);
      if (activeEl) activeEl.scrollIntoView({ block: "nearest", inline: "nearest" });
    }
  }

  function sizeTabs() {
    // Measure every tab before changing any, so the strip is laid out once.
    const els = [...tabsEl.querySelectorAll(".tab")];
    const narrow = els.map((el) => !el.classList.contains("pinned") && el.getBoundingClientRect().width < 70);
    els.forEach((el, i) => el.classList.toggle("narrow", narrow[i]));
  }

  const dropIndicator = $("tab-drop-indicator");
  function showDropIndicator(x, moving = 0) {
    if (x == null) {
      dropIndicator.classList.add("hidden");
      return;
    }
    const tabs = [...tabsEl.querySelectorAll(".tab")].filter((tab) => +tab.dataset.id !== moving);
    const barLeft = tabbar.getBoundingClientRect().left;
    let posX = tabsEl.getBoundingClientRect().left - barLeft + 4;
    if (tabs.length) {
      const idx = tabs.findIndex((tab) => {
        const r = tab.getBoundingClientRect();
        return x < r.left + r.width / 2;
      });
      if (idx < 0) posX = tabs[tabs.length - 1].getBoundingClientRect().right - barLeft;
      else posX = tabs[idx].getBoundingClientRect().left - barLeft;
    }
    dropIndicator.style.left = Math.max(4, Math.round(posX) - 1) + "px";
    dropIndicator.classList.remove("hidden");
  }

  BRRR.tabDropIndex = (x, moving = 0) => {
    const tabs = [...tabsEl.querySelectorAll(".tab")].filter((tab) => +tab.dataset.id !== moving);
    const index = tabs.findIndex((tab) => {
      const rect = tab.getBoundingClientRect();
      return x < rect.left + rect.width / 2;
    });
    return index < 0 ? tabs.length : index;
  };

  let dragSequence = 0;
  BRRR.on("tab_drag_clear", () => {
    showDropIndicator(null);
    window.dispatchEvent(new Event("rub-tab-drag-clear"));
  });
  BRRR.on("tab_drag_indicator", (d) => showDropIndicator(d && d.x != null ? d.x : null, 0));

  function bindTab(el, id) {
    let drag = null;
    const outside = (e) => {
      const rect = tabbar.getBoundingClientRect();
      return e.clientX < rect.left - 24 || e.clientX > rect.right + 24
        || e.clientY < rect.top - 24 || e.clientY > rect.bottom + 26;
    };
    const clear = () => {
      drag?.events.abort();
      drag = null;
      el.classList.remove("dragging", "tear-off");
      el.style.transform = "";
      showDropIndicator(null);
    };
    const move = (e) => {
      if (!drag || drag.pointer !== e.pointerId) return;
      if (!(e.buttons & 1)) { clear(); return; }
      const dx = e.clientX - drag.x;
      const dy = e.clientY - drag.y;
      if (!drag.moved && Math.hypot(dx, dy) < 6) return;
      drag.moved = true;
      el.classList.add("dragging");
      const out = outside(e);
      el.classList.toggle("tear-off", out);
      el.style.transform = `translate(${dx}px, ${dy}px)`;
      if (out) showDropIndicator(null);
      else showDropIndicator(e.clientX, id);
    };
    const finish = (e) => {
      if (!drag || drag.pointer !== e.pointerId) return;
      const rect = el.getBoundingClientRect();
      BRRR.send("tab_drag_end", {
        sequence: drag.sequence, x: e.clientX, y: e.clientY,
        index: BRRR.tabDropIndex(rect.left + rect.width / 2, id),
      });
      clear();
    };
    el.addEventListener("pointerdown", (e) => {
      if (e.button !== 0 || e.target.closest("button")) return;
      if (S.active !== id) BRRR.send("activate_tab", { id });
      clear();
      const events = new AbortController();
      const sequence = ++dragSequence;
      drag = { x: e.clientX, y: e.clientY, moved: false, pointer: e.pointerId, events, sequence };
      BRRR.send("tab_drag_start", { id, sequence, x: e.clientX, y: e.clientY });
      const options = { signal: events.signal };
      window.addEventListener("pointermove", move, options);
      window.addEventListener("pointerup", finish, options);
      window.addEventListener("pointercancel", clear, options);
      window.addEventListener("rub-tab-drag-clear", clear, options);
      try { el.setPointerCapture(e.pointerId); } catch {}
    });
    el.addEventListener("dragstart", (e) => e.preventDefault());
    el.addEventListener("auxclick", (e) => { if (e.button === 1) { e.preventDefault(); BRRR.send("close_tab", { id }); } });
    el.addEventListener("mousedown", (e) => { if (e.button === 1) e.preventDefault(); });
    el.addEventListener("contextmenu", (e) => { e.preventDefault(); e.stopPropagation(); BRRR.send("tab_menu", { id, x: e.clientX, y: e.clientY }); });
    el.querySelector(".tab-close").addEventListener("click", (e) => { e.stopPropagation(); BRRR.send("close_tab", { id }); });
    el.querySelector(".tab-audio").addEventListener("click", (e) => { e.stopPropagation(); BRRR.send("mute_tab", { id }); });
  }
  tabsEl.addEventListener("wheel", (e) => {
    if (tabsEl.scrollWidth > tabsEl.clientWidth && e.deltaY) {
      e.preventDefault();
      tabsEl.scrollLeft += e.deltaY;
    }
  }, { passive: false });

  // ------------------------------------------------------------ toolbar state
  function activeTab() { return S.tabs.find((x) => x.id === S.active); }

  function renderAdblock(tab) {
    const button = $("adblock");
    const site = tab?.adblockSite;
    button.classList.toggle("hidden", !site);
    if (!site) return;
    const enabled = S.state.adblockEnabled;
    const on = enabled && !tab.adblockAllowed;
    button.innerHTML = ic(on ? "shield" : "shieldOff", 17);
    const tooltip = enabled ? (on ? "adblock_toolbar_on" : "adblock_toolbar_off") : "adblock_toolbar_global_off";
    button.title = t(tooltip).replace("{site}", site);
    if (enabled) {
      button.setAttribute("aria-pressed", String(on));
      button.setAttribute("aria-label", `${t("m_adblock_site")} (${site})`);
    } else {
      button.removeAttribute("aria-pressed");
      button.setAttribute("aria-label", button.title);
    }
  }

  function keepDraft(id) {
    const tab = S.tabs.find((x) => x.id === id);
    if (tab && addr.value.trim() && addr.value !== tab.url) drafts.set(id, { text: addr.value, page: tab.raw });
    else drafts.delete(id);
  }
  // A draft lasts until its tab shows another page.
  function addressText(tab) {
    const draft = drafts.get(tab.id);
    if (draft && draft.page === tab.raw) return draft.text;
    drafts.delete(tab.id);
    return tab.url || "";
  }

  function renderNav() {
    const tab = activeTab();
    if (S.editing && S.editingTab !== S.active) {
      keepDraft(S.editingTab);
      S.editing = false;
    }
    for (const id of drafts.keys()) if (!S.tabs.some((x) => x.id === id)) drafts.delete(id);
    renderAdblock(tab);
    if (!tab) return;
    $("back").disabled = !tab.back;
    $("fwd").disabled = !tab.fwd;
    const rl = $("reload");
    rl.innerHTML = ic(tab.loading ? "x" : "reload", 18);
    rl.dataset.tip = tab.loading ? "stop" : "reload";
    rl.title = t(rl.dataset.tip);
    if (!S.editing) {
      const text = addressText(tab);
      if (addr.value !== text) addr.value = text;
    }
    const si = $("siteicon");
    const canDragUrl = !!(tab.raw && !tab.newtab && !tab.raw.startsWith("about:"));
    si.className = "siteicon" + (tab.secure ? " secure" : "") + (canDragUrl ? " draggable" : "");
    si.draggable = canDragUrl;
    si.title = t(canDragUrl ? "site_info_drag" : "site_info");
    si.innerHTML = tab.internal ? '<div class="logo-mini"><img src="/shared/rub16.png" draggable="false" alt=""></div>' : tab.raw && tab.raw.startsWith("file:") ? ic("file", 15) : ic(tab.secure ? "lock" : tab.newtab ? "search" : "globe", 15);
    const tr = $("trbtn");
    const showTr = !tab.internal && !tab.newtab && !!(tab.raw && /^https?:/.test(tab.raw));
    tr.classList.toggle("hidden", !showTr);
    tr.classList.toggle("on", tab.translate === "done");
    tr.classList.toggle("busy", tab.translate === "translating");
    tr.classList.toggle("err", tab.translate === "error");
    tr.innerHTML = ic("translate", 16);
    tr.title = t(tab.translate === "done" ? "tr_done" : tab.translate === "translating" ? "tr_busy" : "m_translate");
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
    if (active) {
      const parts = [t("downloads")];
      if (d.progress >= 0) parts.push(Math.round(d.progress * 100) + "%");
      else if (d.received > 0) parts.push(BRRR.fmtBytes(d.received));
      else parts.push(t("st_progress"));
      const sp = BRRR.fmtSpeed(d.speed);
      if (sp) parts.push(sp);
      b.title = parts.join(" · ");
    } else {
      b.title = t("downloads");
    }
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
  const bmDropInd = document.createElement("div");
  bmDropInd.id = "bm-drop-indicator";
  bmDropInd.className = "bm-drop-indicator hidden";

  function clearBmDrop() {
    const bar = $("bmbar");
    bar.classList.remove("drop-active");
    bar.querySelectorAll(".bm-item.drop-folder").forEach((el) => el.classList.remove("drop-folder"));
    bmDropInd.classList.add("hidden");
  }

  function bmDropTarget(clientX) {
    const bar = $("bmbar");
    const barRect = bar.getBoundingClientRect();
    const items = [...bar.querySelectorAll(".bm-item:not(.bm-overflow)")].filter((el) => el.style.display !== "none");
    for (const el of items) {
      if (el.dataset.type !== "folder") continue;
      const r = el.getBoundingClientRect();
      if (clientX >= r.left + r.width * 0.2 && clientX <= r.right - r.width * 0.2) {
        return { mode: "folder", folderId: +el.dataset.id, folderEl: el };
      }
    }
    if (!items.length) {
      return { mode: "insert", parent: 1, index: 0, x: 10 };
    }
    for (let i = 0; i < items.length; i++) {
      const r = items[i].getBoundingClientRect();
      if (clientX < r.left + r.width / 2) {
        return { mode: "insert", parent: 1, index: i, x: Math.max(4, r.left - barRect.left - 1) };
      }
    }
    const last = items[items.length - 1].getBoundingClientRect();
    return { mode: "insert", parent: 1, index: items.length, x: Math.min(barRect.width - 6, last.right - barRect.left + 1) };
  }

  function bmIcon(n) {
    if (n.type === "folder") return `<span class="fi">${ic("folder", 15)}</span>`;
    const src = BRRR.favicon(n.url);
    return src ? `<img src="${src}" draggable="false" alt="">` : ic("globe", 14);
  }

  function renderBar() {
    const bar = $("bmbar");
    clearBmDrop();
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
      bar.appendChild(bmDropInd);
      return;
    }
    items.forEach((n) => {
      const b = document.createElement("button");
      b.className = "bm-item";
      b.dataset.id = n.id;
      b.dataset.type = n.type;
      b.draggable = true;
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
      b.addEventListener("contextmenu", (e) => { e.preventDefault(); e.stopPropagation(); BRRR.send("bm_bar_menu", { id: n.id, x: e.clientX, y: e.clientY }); });
      b.addEventListener("dragstart", (e) => {
        e.dataTransfer.effectAllowed = "copyMove";
        e.dataTransfer.setData("text/brrr-bm", String(n.id));
        if (n.type === "url" && n.url) {
          e.dataTransfer.setData("text/uri-list", n.url);
          e.dataTransfer.setData("text/plain", n.url);
        }
        b.classList.add("dragging");
      });
      b.addEventListener("dragend", () => {
        b.classList.remove("dragging");
        clearBmDrop();
      });
      bar.appendChild(b);
    });
    bar.appendChild(bmDropInd);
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
  let addrJustFocused = false;
  addr.addEventListener("focus", () => {
    omni.classList.add("focus");
    if (drafts.has(S.active)) {
      // Continue the text left here; selecting it would let the next key erase it.
      if (!S.editing) addressInput();
      return;
    }
    addrJustFocused = true;
    setTimeout(() => addr.select(), 0);
  });
  addr.addEventListener("mouseup", (e) => {
    if (addrJustFocused) {
      addrJustFocused = false;
      e.preventDefault();
    }
  });
  addr.addEventListener("blur", () => {
    if (S.addrMenuOpen) return;
    omni.classList.remove("focus");
    addrJustFocused = false;
    BRRR.send("address_blur");
    if (S.editing) keepDraft(S.editingTab);
    S.editing = false;
    S.omniTabId = 0;
    S.omniSuggestion = null;
    const tab = activeTab();
    if (tab) addr.value = addressText(tab);
    setTimeout(() => { if (document.activeElement !== addr) BRRR.send("omni_close"); }, 160);
  });
  addr.addEventListener("contextmenu", (e) => {
    e.preventDefault();
    e.stopPropagation();
    if (document.activeElement !== addr) {
      addr.focus();
      addr.select();
    }
    const value = addr.value || "";
    const start = addr.selectionStart != null ? addr.selectionStart : 0;
    const end = addr.selectionEnd != null ? addr.selectionEnd : value.length;
    const sel = value.slice(start, end);
    S.addrCtx = { value, start, end };
    S.addrMenuOpen = true;
    BRRR.send("addr_menu", { x: e.clientX, y: e.clientY, value, sel });
  });
  function addressInput() {
    S.editing = true;
    S.editingTab = S.active;
    S.omniTabId = 0;
    S.omniSuggestion = null;
    BRRR.send("omni_input", { text: addr.value, rect: rectOf(omni) });
  }
  addr.addEventListener("input", addressInput);
  addr.addEventListener("keydown", (e) => {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      BRRR.send("omni_key", { dir: e.key === "ArrowDown" ? "down" : "up" });
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (S.omniTabId) {
        const tid = S.omniTabId;
        S.omniTabId = 0;
        S.editing = false;
        drafts.delete(S.active);
        BRRR.send("omni_pick", { value: "", tabId: tid });
        addr.blur();
        return;
      }
      let v = addr.value.trim();
      if (!v) return;
      if (e.ctrlKey && !e.altKey && !/[\s.:/]/.test(v)) v = `https://www.${v}.com/`;
      BRRR.send("omni_close");
      BRRR.send("navigate", { text: v, newtab: e.altKey, search: v === S.omniSuggestion });
      S.editing = false;
      drafts.delete(S.active);
      addr.blur();
    } else if (e.key === "Escape") {
      const tab = activeTab();
      addr.value = (tab && tab.url) || "";
      S.editing = false;
      drafts.delete(S.active);
      BRRR.send("omni_close");
      BRRR.send("focus_content");
    }
  });

  // ------------------------------------------------------------ buttons
  window.addEventListener("pointerdown", (e) => {
    if (e.isTrusted && !e.target.closest?.("#pinned > button")) BRRR.send("popup_owner_click");
  }, true);
  window.addEventListener("mouseup", (e) => {
    if (e.button === 3) { e.preventDefault(); BRRR.send("back"); }
    else if (e.button === 4) { e.preventDefault(); BRRR.send("forward"); }
  }, true);
  $("newtab").onclick = () => BRRR.send("new_tab");
  $("back").onclick = () => BRRR.send("back");
  $("back").addEventListener("contextmenu", (e) => { e.preventDefault(); if (!$("back").disabled) BRRR.send("nav_history", { dir: "back", rect: rectOf($("back")) }); });
  $("fwd").onclick = () => BRRR.send("forward");
  $("fwd").addEventListener("contextmenu", (e) => { e.preventDefault(); if (!$("fwd").disabled) BRRR.send("nav_history", { dir: "fwd", rect: rectOf($("fwd")) }); });
  $("reload").onclick = (e) => { const tab = activeTab(); BRRR.send(tab && tab.loading ? "stop" : "reload", { hard: e.shiftKey || e.ctrlKey }); };
  $("reload").addEventListener("auxclick", (e) => { if (e.button === 1) { e.preventDefault(); BRRR.send("reload", { duplicate: true }); } });
  $("home").onclick = (e) => BRRR.send("home", { newtab: e.ctrlKey || e.metaKey, background: e.ctrlKey && !e.shiftKey });
  $("home").addEventListener("auxclick", (e) => { if (e.button === 1) { e.preventDefault(); BRRR.send("home", { newtab: true, background: true }); } });
  $("siteicon").onclick = () => popup("site_info", $("siteicon"), "left");
  $("siteicon").addEventListener("dragstart", (e) => {
    const tab = activeTab();
    if (!tab || tab.newtab || !tab.raw || tab.raw.startsWith("about:")) {
      e.preventDefault();
      return;
    }
    const url = tab.raw;
    const display = tab.url || tab.raw;
    const title = (tab.title || BRRR.host(display) || display).trim();
    e.dataTransfer.effectAllowed = "copyLink";
    e.dataTransfer.setData("application/x-rub-url", JSON.stringify({ url, title }));
    e.dataTransfer.setData("text/uri-list", display);
    e.dataTransfer.setData("text/plain", display);
    BRRR.send("omni_close");
  });
  addr.addEventListener("dragstart", (e) => {
    addrJustFocused = false;
    BRRR.send("omni_close");
    const sel = addr.value.slice(addr.selectionStart || 0, addr.selectionEnd || 0).trim();
    const tab = activeTab();
    if (!sel) return;
    if (tab && !tab.newtab && (sel === (tab.url || "") || sel === (tab.raw || ""))) {
      const title = (tab.title || BRRR.host(sel) || sel).trim();
      e.dataTransfer.effectAllowed = "copyLink";
      e.dataTransfer.setData("application/x-rub-url", JSON.stringify({ url: tab.raw || sel, title }));
      e.dataTransfer.setData("text/uri-list", tab.url || sel);
    }
  });
  $("adblock").onclick = () => popup("site_info", $("adblock"), "right");
  $("star").onclick = () => popup("star", $("star"), "right");
  $("star").addEventListener("dragover", (e) => {
    if (!BRRR.hasDropUrl(e.dataTransfer)) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
    $("star").classList.add("drop-target");
  });
  $("star").addEventListener("dragleave", () => $("star").classList.remove("drop-target"));
  $("star").addEventListener("drop", (e) => {
    $("star").classList.remove("drop-target");
    if (!BRRR.hasDropUrl(e.dataTransfer)) return;
    e.preventDefault();
    e.stopPropagation();
    const bm = BRRR.extractDropBookmark(e.dataTransfer, activeTab());
    if (bm) BRRR.send("bm_add", { kind: "url", parent: 1, title: bm.title, url: bm.url });
  });
  $("trbtn").onclick = () => popup("translate", $("trbtn"), "right");
  $("keybtn").onclick = () => { const tab = activeTab(); popup(tab && tab.pwPending ? "pw_save" : "pw_site", $("keybtn"), "right"); };
  $("ext").onclick = () => popup("extensions", $("ext"), "right");
  $("media").onclick = () => popup("media", $("media"), "right");
  $("capture").onclick = () => popup("capture", $("capture"), "right");
  $("dl").onclick = () => popup("downloads", $("dl"), "right");
  $("menu").onclick = () => popup("menu", $("menu"), "right");
  $("appmenu").onclick = () => popup("menu", $("appmenu"), "right");
  $("storebtn").onclick = () => BRRR.send("ext_install_current");
  $("zoomchip").onclick = () => BRRR.send("action", { name: "zoom_reset" });
  const bmbar = $("bmbar");
  bmbar.addEventListener("contextmenu", (e) => {
    if (e.target.closest(".bm-item")) return;
    e.preventDefault();
    BRRR.send("bm_bar_menu", { id: 0, x: e.clientX, y: e.clientY });
  });
  bmbar.addEventListener("dragover", (e) => {
    const isBm = S.draggingBmId > 0 || (e.dataTransfer && e.dataTransfer.types.includes("text/brrr-bm"));
    const isUrl = BRRR.hasDropUrl(e.dataTransfer);
    if (!isBm && !isUrl) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = isBm ? "move" : "copy";
    const target = bmDropTarget(e.clientX);
    bmbar.querySelectorAll(".bm-item.drop-folder").forEach((el) => {
      if (el !== target.folderEl) el.classList.remove("drop-folder");
    });
    if (target.mode === "folder") {
      bmbar.classList.remove("drop-active");
      bmDropInd.classList.add("hidden");
      target.folderEl.classList.add("drop-folder");
    } else {
      bmbar.classList.toggle("drop-active", !(S.state.bar && S.state.bar.length));
      if (bmDropInd.parentElement !== bmbar) bmbar.appendChild(bmDropInd);
      bmDropInd.style.left = target.x + "px";
      bmDropInd.classList.remove("hidden");
    }
  });
  bmbar.addEventListener("dragleave", (e) => {
    if (!e.relatedTarget || !bmbar.contains(e.relatedTarget)) clearBmDrop();
  });
  bmbar.addEventListener("drop", (e) => {
    const isBm = S.draggingBmId > 0 || (e.dataTransfer && e.dataTransfer.types.includes("text/brrr-bm"));
    const isUrl = BRRR.hasDropUrl(e.dataTransfer);
    if (!isBm && !isUrl) return;
    e.preventDefault();
    e.stopPropagation();
    const target = bmDropTarget(e.clientX);
    clearBmDrop();
    if (isBm) {
      const id = +(e.dataTransfer.getData("text/brrr-bm") || S.draggingBmId || 0);
      S.draggingBmId = 0;
      if (!id) return;
      if (target.mode === "folder") {
        if (id !== target.folderId) BRRR.send("bm_move", { id, parent: target.folderId, index: 100000 });
      } else {
        BRRR.send("bm_move", { id, parent: 1, index: target.index });
      }
      return;
    }
    const bm = BRRR.extractDropBookmark(e.dataTransfer, activeTab());
    if (!bm) return;
    if (target.mode === "folder") {
      BRRR.send("bm_add", { kind: "url", parent: target.folderId, title: bm.title, url: bm.url });
    } else {
      BRRR.send("bm_add", { kind: "url", parent: 1, index: target.index, title: bm.title, url: bm.url });
    }
  });

  document.querySelectorAll("[data-win]").forEach((b) => (b.onclick = () => BRRR.send("win", { action: b.dataset.win })));
  const tabbar = $("tabbar");
  tabbar.addEventListener("mousedown", (e) => {
    if (e.button !== 0) return;
    if (e.target !== tabbar && !e.target.classList.contains("drag-fill") && e.target !== tabsEl &&
        !(KIND === "webapp" && e.target.closest("#wbadge"))) return;
    if (e.detail === 2) BRRR.send("win", { action: "max" });
    else BRRR.send("win", { action: "drag" });
  });
  tabbar.addEventListener("contextmenu", (e) => {
    if (e.target.closest(".tab") || e.target.closest("button")) return;
    e.preventDefault();
    BRRR.send("tabbar_menu", { x: e.clientX, y: e.clientY });
  });
  tabbar.addEventListener("dblclick", (e) => {
    if (e.target === tabbar || e.target.classList.contains("drag-fill") || e.target === tabsEl) e.preventDefault();
  });
  tabbar.addEventListener("dragover", (e) => {
    if (!BRRR.hasDropUrl(e.dataTransfer) || e.dataTransfer.types.includes("text/brrr-bm")) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
  });
  tabbar.addEventListener("drop", (e) => {
    if (!BRRR.hasDropUrl(e.dataTransfer) || e.dataTransfer.types.includes("text/brrr-bm")) return;
    e.preventDefault();
    e.stopPropagation();
    const bm = BRRR.extractDropBookmark(e.dataTransfer, activeTab());
    if (bm && bm.url) BRRR.send("navigate", { text: bm.url, newtab: true });
  });
  // Never let a missed URL drop navigate the chrome webview itself.
  window.addEventListener("dragover", (e) => {
    if (e.target === addr) return;
    e.preventDefault();
  });
  window.addEventListener("drop", (e) => {
    if (e.target === addr) return;
    e.preventDefault();
    clearBmDrop();
    $("star").classList.remove("drop-target");
  });
  window.addEventListener("dragend", () => {
    clearBmDrop();
    $("star").classList.remove("drop-target");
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
  BRRR.on("active", (d) => {
    S.active = d.active;
    d.tabs.forEach((tab) => {
      const i = S.tabs.findIndex((x) => x.id === tab.id);
      if (i >= 0) S.tabs[i] = tab;
      updateTab(tab);
    });
    showActive();
    renderNav();
  });
  BRRR.on("tab", (tab) => {
    const i = S.tabs.findIndex((x) => x.id === tab.id);
    if (i >= 0) S.tabs[i] = tab;
    updateTab(tab);
    if (tab.id === S.active) renderNav();
  });
  BRRR.on("bar", (bar) => { S.state.bar = bar; renderBar(); });
  BRRR.on("bm_drag", (d) => { S.draggingBmId = (d && d.id) || 0; });
  BRRR.on("downloads", renderDl);
  BRRR.on("pinned_ext", (p) => { S.state.pinnedExt = p; renderPinned(); });
  BRRR.on("win", (w) => setMax(w.maximized));
  BRRR.on("focus_address", () => { addr.focus(); addr.select(); });
  BRRR.on("open_menu", () => popup("menu", $(S.state.webApp ? "appmenu" : "menu"), "right"));
  BRRR.on("open_translate", () => { const b = $("trbtn"); if (!b.classList.contains("hidden")) popup("translate", b, "right"); });
  BRRR.on("open_star", (d) => popup("star", $("star"), "right", d && d.id ? { id: d.id } : {}));
  BRRR.on("pw_prompt", () => setTimeout(() => { const k = $("keybtn"); if (!k.classList.contains("hidden")) popup("pw_save", k, "right"); }, 60));
  BRRR.on("settings", () => {});
  BRRR.on("omni_sel", (d) => {
    S.omniSuggestion = d.search ? d.value : null;
    if (typeof d === "string") { addr.value = d; S.omniTabId = 0; }
    else { addr.value = d.value || ""; S.omniTabId = d.tabId || 0; }
  });
  BRRR.on("omni_done", () => { S.editing = false; drafts.delete(S.active); S.omniTabId = 0; S.addrMenuOpen = false; });
  BRRR.on("addr_edit", (d) => {
    if (!d) return;
    S.addrMenuOpen = false;
    if (d.action === "cancel") {
      setTimeout(() => {
        if (!S.addrMenuOpen && document.activeElement !== addr && !S.editing) {
          omni.classList.remove("focus");
          const tab = activeTab();
          if (tab) addr.value = addressText(tab);
        }
      }, 30);
      return;
    }
    const ctx = S.addrCtx || { value: addr.value || "", start: addr.selectionStart || 0, end: addr.selectionEnd || 0 };
    if (d.action === "focus") {
      addr.focus();
      addr.setSelectionRange(ctx.start, ctx.end);
      return;
    }
    if (d.action === "select_all") {
      addr.focus();
      addr.select();
      return;
    }
    if (d.action === "paste") {
      const txt = d.text || "";
      const next = ctx.value.slice(0, ctx.start) + txt + ctx.value.slice(ctx.end);
      addr.focus();
      addr.value = next;
      const pos = ctx.start + txt.length;
      addr.setSelectionRange(pos, pos);
      addressInput();
    } else if (d.action === "cut" || d.action === "delete") {
      const next = ctx.value.slice(0, ctx.start) + ctx.value.slice(ctx.end);
      addr.focus();
      addr.value = next;
      addr.setSelectionRange(ctx.start, ctx.start);
      addressInput();
    }
  });

  BRRR.applyI18n();
  BRRR.uiOpts = { chrome: true, kind: KIND };
  BRRR.applyUi({}, { chrome: true, kind: KIND });
  setMax(false);
  BRRR.send("ui_ready");
})();
