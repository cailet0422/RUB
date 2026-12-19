(function () {
  const { ic, t, esc } = BRRR;
  // The password vault uses Windows DPAPI.
  const LINUX = new URLSearchParams(location.search).get("os") === "linux";
  const root = document.getElementById("root");
  let toastTimer = null;
  let sizeSeq = 0;

  const P = (window.P = {
    seq: 0, kind: "", data: null, omniIdx: -1, bmStack: [],
    show(msg) {
      const sameOmni = msg.kind === "omni" && P.kind === "omni";
      P.seq = msg.seq;
      P.kind = msg.kind;
      P.data = msg.data || {};
      if (!sameOmni) P.omniIdx = -1;
      if (msg.kind === "bm_folder" || msg.kind === "bm_overflow") P.bmStack = [P.data.node || { children: [] }];
      render();
    },
    hidden() {
      clearTimeout(toastTimer);
      P.kind = "";
      P.onKey = null;
      P.data = null;
      root.innerHTML = "";
    },
    settings(s) { BRRR.applySettings(s); },
    zoom(z) {
      const el = root.querySelector(".zoomval");
      if (el) el.textContent = Math.round(z * 100) + "%";
    },
    menuMemory(bytes) {
      const row = root.querySelector(".mem-line");
      if (P.kind !== "menu" || !row) return;
      row.querySelector(".lbl").textContent = menuMemoryText(bytes);
    },
    filterStatus(status) {
      if (P.kind !== "site_info") return;
      P.data.filterLists = status;
      const panel = root.querySelector(".filter-lists");
      if (panel) {
        paintFilterStatus(panel, status);
        resize();
      }
    },
    downloadsUpdate(d) {
      if (P.kind !== "downloads" || !d) return;
      const prevHist = !!(P.data && P.data.hasHistory);
      P.data = d;
      const recent = d.recent || [];
      const rows = [...root.querySelectorAll(".list > .item[data-id]")];
      const sameStructure = prevHist === !!d.hasHistory && rows.length === recent.length && recent.every((it, idx) =>
        String(it.id) === rows[idx].dataset.id && it.state === rows[idx].dataset.state
      );
      if (!sameStructure) {
        render();
        return;
      }
      recent.forEach((it, idx) => {
        const row = rows[idx];
        const meta = row.querySelector(".meta");
        if (meta) meta.textContent = dlMetaText(it);
        const pb = row.querySelector(".progress");
        if (pb) {
          const pct = it.total > 0 ? Math.min(1, Math.max(0, it.received / it.total)) : -1;
          pb.classList.toggle("indet", pct < 0);
          pb.querySelector("i").style.width = Math.max(0, pct) * 100 + "%";
        }
      });
    },
    findStats(active, total) {
      const el = root.querySelector(".find-count");
      const inp = root.querySelector(".find-input");
      if (P.kind !== "find" || !el) return;
      const hasQuery = inp && inp.value.length > 0;
      el.textContent = hasQuery ? `${total > 0 ? active : 0}/${total}` : "";
      el.classList.toggle("none", hasQuery && total === 0);
    },
    findFocus() {
      const inp = root.querySelector(".find-input");
      if (inp) { inp.focus(); inp.select(); }
    },
    omniMove(dir) {
      const items = omniItems();
      if (!items.length) return;
      if (dir === "down") P.omniIdx = Math.min(items.length - 1, P.omniIdx + 1);
      else P.omniIdx = Math.max(-1, P.omniIdx - 1);
      root.querySelectorAll(".omni .mi").forEach((el, i) => el.classList.toggle("sel", i === P.omniIdx));
      const it = items[P.omniIdx];
      BRRR.send("omni_sel", { value: it ? it.value : P.data.text, tabId: it ? (it.tabId || 0) : 0 });
    },
  });

  function sendSize() {
    if (!P.kind || !root.childElementCount) return;
    const r = root.getBoundingClientRect();
    const w = P.kind === "capture_region" ? r.width : Math.max(r.width, root.scrollWidth);
    const h = P.kind === "capture_region" ? r.height : Math.max(r.height, root.scrollHeight);
    if (w > 0 && h > 0) {
      BRRR.send("popup_size", { seq: P.seq, w: Math.ceil(w), h: Math.ceil(h) });
    }
  }
  function resize() {
    const mine = ++sizeSeq;
    sendSize();
    requestAnimationFrame(() => { if (mine === sizeSeq) sendSize(); });
  }
  function close() { BRRR.send("popup_close"); }
  function act(name) { BRRR.send("action", { name }); }

  function mi(icon, label, opts = {}) {
    const d = document.createElement(opts.click ? "button" : "div");
    if (opts.click) d.type = "button";
    if (opts.disabled) d.disabled = true;
    d.className = "mi" + (opts.cls ? " " + opts.cls : "");
    d.innerHTML = `${ic(icon, 16)}<span class="lbl"></span>${opts.sc ? `<span class="sc">${esc(opts.sc)}</span>` : ""}`;
    d.querySelector(".lbl").textContent = label;
    if (opts.click && !opts.disabled) d.addEventListener("click", opts.click);
    return d;
  }
  function sep() { const d = document.createElement("div"); d.className = "sep"; return d; }
  function el(html) { const d = document.createElement("div"); d.innerHTML = html.trim(); return d.firstElementChild; }

  const R = {};

  // All labels and values from the document are text. The browser verifies
  // the originating view and selection again before resolving the request.
  function controlText(ko, en, ja) {
    return BRRR.lang === "en" ? en : BRRR.lang === "ja" ? ja : ko;
  }

  function controlFocus(element) {
    if (!element) return;
    element.focus();
    element.scrollIntoView?.({ block: "nearest" });
  }

  function menuKeys(panel) {
    let typed = "", last = 0;
    const rows = [...panel.querySelectorAll("button:not(:disabled)")];
    controlFocus(panel.querySelector('[aria-selected="true"]:not(:disabled)') || rows[0]);
    panel.onkeydown = (e) => {
      if (!rows.length || e.ctrlKey || e.altKey || e.metaKey || e.isComposing) return;
      const i = rows.indexOf(document.activeElement), n = rows.length;
      let next;
      if (e.key === "ArrowDown") next = rows[(i + 1) % n];
      else if (e.key === "ArrowUp") next = rows[(i + n - 1) % n];
      else if (e.key === "Home") next = rows[0];
      else if (e.key === "End") next = rows[n - 1];
      else if (e.key.length === 1 && e.key !== " ") {
        const now = Date.now();
        typed = (now - last > 800 ? "" : typed) + e.key.toLowerCase();
        last = now;
        for (let offset = 1; offset <= n; offset++) {
          const row = rows[(i + offset) % n];
          if (row.querySelector(".lbl").textContent.trimStart().toLowerCase().startsWith(typed)) {
            next = row;
            break;
          }
        }
      } else return;
      e.preventDefault();
      controlFocus(next);
    };
  }

  function optionList(parent, d, selected, submit) {
    const list = el('<div class="control-list pad" role="listbox"></div>');
    list.setAttribute("aria-multiselectable", String(!!d.multiple));
    function add(o) {
      const button = mi("check", o.label, {
        disabled: o.is_disabled,
        click() {
          if (!d.multiple) return submit(o.id);
          if (selected.has(o.id)) selected.delete(o.id);
          else selected.add(o.id);
          button.setAttribute("aria-selected", String(selected.has(o.id)));
        },
      });
      button.setAttribute("role", "option");
      button.setAttribute("aria-selected", String(selected.has(o.id)));
      list.append(button);
    }
    for (const group of d.options) {
      if (group.Option) add(group.Option);
      else if (group.Optgroup) {
        const heading = el('<div class="control-group"></div>');
        heading.textContent = group.Optgroup.label;
        list.append(heading);
        group.Optgroup.options.forEach(add);
      }
    }
    parent.append(list);
    menuKeys(list);
  }

  function pageMenu(items, submit) {
    const list = el('<div class="control-list pad" role="menu"></div>');
    const labels = {
      OpenLinkInNewWebView: ["external", controlText("새 탭에서 링크 열기", "Open link in new tab", "リンクを新しいタブで開く")],
      CopyLink: ["link", controlText("링크 주소 복사", "Copy link address", "リンクのアドレスをコピー")],
      OpenImageInNewView: ["image", controlText("새 탭에서 이미지 열기", "Open image in new tab", "画像を新しいタブで開く")],
      CopyImageLink: ["copy", controlText("이미지 주소 복사", "Copy image address", "画像のアドレスをコピー")],
      Cut: ["edit", t("ctx_cut"), "Ctrl+X"],
      Copy: ["copy", t("ctx_copy"), "Ctrl+C"],
      Paste: ["doc", t("ctx_paste"), "Ctrl+V"],
      SelectAll: ["check", t("ctx_select_all"), "Ctrl+A"],
      GoBack: ["back", t("back"), "Alt+←"],
      GoForward: ["forward", t("forward"), "Alt+→"],
      Reload: ["reload", t("reload"), "Ctrl+R"],
    };
    items.forEach((item, i) => {
      if (!item) return list.append(sep());
      const [icon, label, sc] = labels[item.action];
      const button = mi(icon, label, { sc, disabled: !item.enabled, click: () => submit({ item: i }) });
      button.setAttribute("role", "menuitem");
      list.append(button);
    });
    root.append(list);
    menuKeys(list);
  }

  function colorPicker(d, ok) {
    const head = el('<div class="head">' + ic("palette", 16) + '<span></span></div>');
    head.lastElementChild.textContent = controlText("색상 선택", "Choose color", "色を選択");
    const box = el('<div class="form"><div class="control-swatch"><span></span><input class="input" maxlength="7" aria-label="Hex"></div></div>');
    const hex = box.querySelector("input"), swatch = box.querySelector("span");
    hex.value = d.color || "#000000";
    const sliders = ["R", "G", "B"].map((key) => {
      const row = el('<label class="control-channel"><span></span><input type="range" min="0" max="255" step="1"><output></output></label>');
      row.firstElementChild.textContent = key;
      box.append(row);
      const slider = row.querySelector("input");
      slider.oninput = () => {
        hex.value = "#" + sliders.map(s => Number(s.value).toString(16).padStart(2, "0")).join("");
        sync();
      };
      return slider;
    });
    function sync() {
      ok.disabled = !/^#[0-9a-f]{6}$/i.test(hex.value);
      hex.setAttribute("aria-invalid", String(ok.disabled));
      if (ok.disabled) return;
      swatch.style.backgroundColor = hex.value;
      sliders.forEach((slider, i) => {
        slider.value = parseInt(hex.value.slice(1 + i * 2, 3 + i * 2), 16);
        slider.nextElementSibling.textContent = slider.value;
      });
    }
    hex.oninput = sync;
    sync();
    root.append(head, box);
    return hex;
  }

  R.engine_control = (d) => {
    const seq = P.seq;
    const submit = (data) => BRRR.send("engine_control", { seq, accept: true, ...data });
    const btns = el('<div class="btns"><button class="btn"></button><button class="btn primary"></button></div>');
    const [cancel, ok] = btns.children;
    cancel.textContent = t("cancel");
    cancel.onclick = () => BRRR.send("engine_control", { seq, accept: false });
    ok.textContent = t("ok");
    if (d.type === "menu") {
      root.style.width = "268px";
      return pageMenu(d.items, submit);
    }
    if (d.type === "select") {
      root.style.width = Math.max(236, Math.min(480, d.width)) + "px";
      const selected = new Set(d.selected);
      optionList(root, d, selected, id => submit({ selected: [id] }));
      if (d.multiple) {
        ok.onclick = () => submit({ selected: [...selected] });
        root.append(btns);
      }
      return;
    }
    let input;
    if (d.type === "color") {
      root.style.width = "296px";
      input = colorPicker(d, ok);
      ok.onclick = () => submit({ color: input.value });
    } else {
      root.style.width = "390px";
      const head = el('<div class="head">' + ic("globe", 16) + '<span></span><bdi></bdi></div>');
      head.querySelector("span").textContent = controlText("웹페이지 메시지", "Page message", "ウェブページからのメッセージ");
      head.querySelector("bdi").textContent = d.site || "";
      const box = el('<div class="form"><div class="control-message" dir="auto"></div></div>');
      box.firstElementChild.textContent = d.message;
      if (d.type === "prompt") {
        input = el('<input class="input" type="text">');
        input.value = d.value;
        box.append(input);
      }
      if (d.type === "alert") cancel.remove();
      ok.onclick = () => submit({ value: input ? input.value : "" });
      root.append(head, box);
    }
    root.append(btns);
    if (input) {
      input.onkeydown = (e) => {
        if (e.key === "Enter" && !e.isComposing) {
          e.preventDefault();
          ok.click();
        }
      };
      input.focus();
      input.select();
    } else ok.focus();
  };

  // A translation, media or bookmark popup already occupies the overlay.
  // Reuse its existing select model and show its options in the same panel.
  function inlineSelect(select) {
    const trigger = el('<button type="button" class="input inline-picker" aria-haspopup="listbox"><span></span>' + ic("chevD", 14) + '</button>');
    const sync = () => { trigger.firstElementChild.textContent = select.options[select.selectedIndex]?.text || ""; };
    sync();
    select.style.display = "none";
    select.after(trigger);
    trigger.onclick = () => {
      const box = el('<div class="inline-options"></div>');
      const back = mi("back", t("back"), { click: () => finish() });
      box.append(back);
      const scroll = root.scrollTop;
      root.classList.add("choosing");
      root.append(box);
      const options = Array.from(select.options, (o, id) =>
        ({ Option: { id, label: o.text, is_disabled: o.disabled } }));
      optionList(box, { options }, new Set([select.selectedIndex]), finish);
      resize();
      function finish(id) {
        box.remove();
        root.classList.remove("choosing");
        if (id != null && id !== select.selectedIndex) {
          select.selectedIndex = id;
          sync();
          select.dispatchEvent(new Event("change", { bubbles: true }));
        }
        root.scrollTop = scroll;
        trigger.focus();
        resize();
      }
    };
  }


  function menuMemoryText(bytes) {
    if (!bytes) return t("m_mem_loading");
    const amount = bytes >= 1024 ** 3 ? (bytes / 1024 ** 3).toFixed(2) + " GB" : Math.round(bytes / 1024 ** 2) + " MB";
    return t("m_mem").replace("{v}", amount);
  }

  function siteProtection(d) {
    if (!d.adblock) return null;
    const row = el(`<div class="mrow">${ic("shield", 16)}<span class="lbl"></span><label class="switch"><input type="checkbox"><span></span></label></div>`);
    const label = t("m_adblock_site");
    row.querySelector(".lbl").textContent = label;
    row.title = d.adblock.site;
    const input = row.querySelector("input");
    input.checked = d.adblock.on;
    input.setAttribute("aria-label", `${label} (${d.adblock.site})`);
    input.onchange = () => act("toggle_site_adblock");
    return row;
  }

  // ------------------------------------------------------------ main menu
  // The settings page may change channels while a toast or menu is open.
  // Only authorize an action for the exact release shown to the user.
  async function updateAction(button, command, version, channel) {
    if (button.disabled) return;
    button.disabled = true;
    const seq = P.seq;
    const u = await BRRR.call("update_status");
    if (seq !== P.seq || !button.isConnected) return;
    const required = { update_page: "manual", update_restart: "ready", update_download: "available" }[command];
    if (u && !u.installing && u.state === required && u.latest === version && (!channel || u.channel === channel)) {
      BRRR.send(command);
    }
    close();
  }

  R.menu = (d) => {
    const box = el('<div class="pad"></div>');
    if (d.kind === "webapp") {
      box.append(...[
        mi("window", t("m_webapp_browser"), { click: () => act("web_app_open_in_browser") }),
        d.back && mi("back", t("back"), { click: () => BRRR.send("back") }),
        d.forward && mi("forward", t("forward"), { click: () => BRRR.send("forward") }),
        mi("reload", t("reload"), { click: () => BRRR.send("reload") }),
        d.translate && mi("translate", t("m_translate"), { click: () => act("translate_page") }),
        siteProtection(d),
        d.webApp?.installed && sep(),
        d.webApp?.installed && mi("copy", t("m_webapp_shortcuts"), { click: () => act("install_web_app") }),
        d.webApp?.installed && mi("trash", t("m_webapp_remove"), { click: () => act("remove_web_app") }),
      ].filter(Boolean));
      root.append(box);
      return;
    }
    if (d.update && d.kind !== "incognito") {
      const up = mi("download", t("up_restart_menu", { v: d.update }), {
        click: () => updateAction(up, "update_restart", d.update),
      });
      up.style.color = "var(--accent-2)";
      box.append(up, sep());
    }
    // RUB + web engine memory in one number; opens the task manager.
    box.append(mi("activity", menuMemoryText(d.mem), { cls: "mem-line", click: () => act("task_manager") }), sep());
    box.append(...[
      mi("plus", t("m_new_tab"), { sc: "Ctrl+T", click: () => act("new_tab") }),
      mi("window", t("m_new_window"), { sc: "Ctrl+N", click: () => act("new_window") }),
      mi("incognito", t("m_new_incognito"), { sc: "Ctrl+Shift+N", click: () => act("new_incognito") }),
      mi("phone", t("m_new_mobile"), { click: () => act("new_mobile") }),
      mi("history", t("m_reopen"), { sc: "Ctrl+Shift+T", click: () => act("reopen_tab") }),
      mi("search", t("m_search_tabs"), { sc: "Ctrl+Shift+A", click: () => act("search_tabs") }),
      sep(),
      mi("bookmark", t("m_bookmarks"), { sc: "Ctrl+Shift+O", click: () => act("bookmarks") }),
      !LINUX && mi("key", t("m_passwords"), { click: () => act("passwords") }),
      mi("history", t("m_history"), { sc: "Ctrl+H", click: () => act("history") }),
      mi("download", t("m_downloads"), { sc: "Ctrl+J", click: () => act("downloads") }),
      mi("puzzle", t("m_extensions"), { click: () => act("extensions") }),
      d.webApp && !d.webApp.installed && mi("window", t("m_webapp_install"), { click: () => act("install_web_app") }),
      d.webApp?.installed && mi("window", t("m_webapp_open"), { click: () => act("open_web_app") }),
      d.webApp?.installed && mi("copy", t("m_webapp_shortcuts"), { click: () => act("install_web_app") }),
      d.webApp?.installed && mi("trash", t("m_webapp_remove"), { click: () => act("remove_web_app") }),
      mi("doc", t("m_open_file"), { sc: "Ctrl+O", click: () => act("open_file") }),
      sep()
    ].filter(Boolean));
    const z = el(`<div class="mrow">${ic("search", 16)}<span class="lbl"></span><div class="zoomctl"><button data-z="zoom_out">${ic("minus", 14)}</button><span class="zoomval"></span><button data-z="zoom_in">${ic("plus", 14)}</button></div><button class="icon-btn" data-z="fullscreen" title="F11">${ic("fullscreen", 15)}</button></div>`);
    z.querySelector(".lbl").textContent = t("m_zoom");
    z.querySelector(".zoomval").textContent = Math.round((d.zoom || 1) * 100) + "%";
    z.querySelectorAll("[data-z]").forEach((b) => (b.onclick = () => act(b.dataset.z)));
    box.append(z);
    const dark = el(`<div class="mrow">${ic("moon", 16)}<span class="lbl"></span><label class="switch"><input type="checkbox"><span></span></label></div>`);
    dark.querySelector(".lbl").textContent = t("m_dark");
    const dc = dark.querySelector("input");
    dc.setAttribute("aria-label", t("m_dark"));
    dc.checked = !!d.dark;
    dc.onchange = () => act("toggle_dark");
    const bar = el(`<div class="mrow">${ic("bookmark", 16)}<span class="lbl"></span><label class="switch"><input type="checkbox"><span></span></label></div>`);
    bar.querySelector(".lbl").textContent = t("m_bm_bar");
    const bc = bar.querySelector("input");
    bc.setAttribute("aria-label", t("m_bm_bar"));
    bc.checked = !!d.bmBar;
    bc.onchange = () => act("toggle_bm_bar");
    const themeRow = mi("brush", t("m_theme"), { click: () => act("themes") });
    box.append(...[dark, bar, siteProtection(d), themeRow, sep(),
      mi("search", t("m_find"), { sc: "Ctrl+F", click: () => act("find") }),
      mi("translate", t("m_translate"), { click: () => act("translate") }),
      mi("camera", t("m_capture"), { sc: "Ctrl+Shift+S", click: () => act("capture_region") }),
      mi("printer", t("m_print"), { sc: "Ctrl+P", click: () => act("print") }),
      mi("download", t("m_save_page"), { sc: "Ctrl+S", click: () => act("save_page") }),
      mi("code", t("m_view_source"), { sc: "Ctrl+U", click: () => act("view_source") }),
      mi("code", t("m_devtools"), { sc: "F12", click: () => act("devtools") }),
      mi("activity", t("m_task"), { sc: "Shift+Esc", click: () => act("task_manager") }),
      mi("trashSweep", t("m_clear_data"), { sc: "Ctrl+Shift+Del", click: () => act("open_clear_data") }),
      sep(),
      mi("settings", t("m_settings"), { click: () => act("settings") }),
      mi("info", t("m_about"), { click: () => act("about") }),
      mi("power", t("m_quit"), { click: () => act("quit") })
    ].filter(Boolean));
    root.append(box);
    root.scrollTop = 0;
  };

  // ------------------------------------------------------------ find in page
  R.find = (d) => {
    let cs = !!d.caseSensitive;
    const bar = el(`<div class="find-bar"><input class="find-input" spellcheck="false" autocomplete="off"><span class="find-count"></span><button class="icon-btn find-case" type="button">Aa</button><span class="find-sep"></span><button class="icon-btn" data-d="prev" type="button">${ic("chevL", 15)}</button><button class="icon-btn" data-d="next" type="button">${ic("chevR", 15)}</button><button class="icon-btn" data-d="close" type="button">${ic("x", 14)}</button></div>`);
    const inp = bar.querySelector(".find-input");
    const caseBtn = bar.querySelector(".find-case");
    inp.placeholder = t("find_ph");
    inp.value = d.query || "";
    caseBtn.title = t("find_case");
    caseBtn.classList.toggle("on", cs);
    bar.querySelector('[data-d="prev"]').title = t("find_prev");
    bar.querySelector('[data-d="next"]').title = t("find_next");
    bar.querySelector('[data-d="close"]').title = t("close");
    const runQuery = () => BRRR.send("find_query", { query: inp.value, caseSensitive: cs });
    inp.addEventListener("input", runQuery);
    inp.addEventListener("keydown", (e) => {
      if (e.isComposing) return;
      if (e.key === "Enter") {
        e.preventDefault();
        BRRR.send(e.shiftKey ? "find_prev" : "find_next");
      } else if (e.key === "Escape") {
        e.preventDefault();
        BRRR.send("find_close");
      }
    });
    caseBtn.onclick = () => { cs = !cs; caseBtn.classList.toggle("on", cs); runQuery(); inp.focus(); };
    bar.querySelector('[data-d="prev"]').onclick = () => { BRRR.send("find_prev"); inp.focus(); };
    bar.querySelector('[data-d="next"]').onclick = () => { BRRR.send("find_next"); inp.focus(); };
    bar.querySelector('[data-d="close"]').onclick = () => BRRR.send("find_close");
    root.append(bar);
    setTimeout(() => { inp.focus(); inp.select(); }, 20);
  };

  // ------------------------------------------------------------ site info
  function paintFilterStatus(panel, status) {
    const state = status.state === "idle" ? (status.pinned ? "rolled_back" : status.bundled ? "bundled" : "cached") : status.state;
    const message = panel.querySelector("[role=status]");
    message.textContent = t("filters_" + state);
    const versions = ["EasyList " + status.easyList, "EasyPrivacy " + status.easyPrivacy];
    if (status.lastChecked) {
      const date = new Date(status.lastChecked * 1000).toLocaleString(BRRR.lang);
      versions.push(t("filters_last_check", { date }));
    }
    panel.title = versions.join("\n");
    message.title = status.error || panel.title;
    panel.querySelector("[data-filter=update]").disabled = !!status.busy;
    panel.querySelector("[data-filter=rollback]").disabled = status.busy || !status.canRollback;
  }

  function filterPanel(status) {
    const panel = el('<section class="filter-lists"><strong></strong><div role="status" aria-live="polite"></div><div class="filter-actions"><button type="button" data-filter="update"></button><button type="button" data-filter="rollback"></button></div></section>');
    panel.querySelector("strong").textContent = t("filters_title");
    for (const button of panel.querySelectorAll("button")) {
      const action = button.dataset.filter;
      button.textContent = t("filters_" + action);
      button.onclick = () => BRRR.send("adblock_lists_" + action);
    }
    paintFilterStatus(panel, status);
    return panel;
  }

  R.site_info = (d) => {
    const icon = d.internal ? "info" : d.file ? "file" : d.secure ? "lock" : "globe";
    const status = d.internal ? t("site_internal") : d.file ? t("site_file") : d.secure ? t("site_secure") : t("site_insecure");
    const cls = d.secure ? "ok" : d.web ? "warn" : "";
    const head = el(`<div class="site-head"><div class="sico ${cls}">${ic(icon, 16)}</div><div class="stx"><div class="shost"></div><div class="sstat"></div></div></div>`);
    head.querySelector(".shost").textContent = d.host || d.url || "RUB";
    head.querySelector(".sstat").textContent = status;
    root.append(head);

    const box = el('<div class="pad" style="padding-top:0"></div>');
    if (d.web && d.host) {
      box.append(sep());
      const ad = el(`<div class="mrow">${ic("shield", 16)}<div class="lbl" style="line-height:1.25"><div></div><small style="color:var(--text-3);font-size:11px"></small></div><label class="switch"><input type="checkbox"><span></span></label></div>`);
      ad.querySelector(".lbl div").textContent = t("site_adblock");
      ad.querySelector(".lbl small").textContent = !d.adBlocking
        ? t("site_adblock_off")
        : d.siteAllowed
          ? t("site_adblock_paused")
          : t("site_ads_blocked", { n: d.adsBlocked || 0 });
      const sw = ad.querySelector("input");
      sw.checked = !!(d.adBlocking && !d.siteAllowed);
      sw.disabled = !d.adBlocking;
      sw.onchange = () => BRRR.send("site_adblock_toggle", { host: d.host });
      box.append(ad);
      if (!d.adBlocking) {
        box.append(mi("settings", t("m_settings"), { click: () => { BRRR.send("open_page", { name: "settings#privacy" }); close(); } }));
      } else if (!d.siteAllowed) {
        box.append(mi("crop", t("site_adblock_pick"), { click: () => BRRR.send("site_adblock_pick") }));
      }
      if (d.customRules > 0) {
        box.append(mi("trash", t("site_adblock_clear", { n: d.customRules }), { cls: "danger", click: () => BRRR.send("site_adblock_clear_rules", { host: d.host }) }));
      }
      if (d.filterLists) box.append(sep(), filterPanel(d.filterLists));
    }
    box.append(sep());
    const z = el(`<div class="mrow">${ic("search", 16)}<span class="lbl"></span><div class="zoomctl"><button data-z="zoom_out">${ic("minus", 14)}</button><span class="zoomval" style="cursor:pointer"></span><button data-z="zoom_in">${ic("plus", 14)}</button></div></div>`);
    z.querySelector(".lbl").textContent = t("m_zoom");
    const zv = z.querySelector(".zoomval");
    zv.textContent = Math.round((d.zoom || 1) * 100) + "%";
    zv.onclick = () => act("zoom_reset");
    z.querySelectorAll("[data-z]").forEach((b) => (b.onclick = () => act(b.dataset.z)));
    box.append(z, sep());
    box.append(mi(d.muted ? "volume" : "mute", t(d.muted ? "t_unmute" : "t_mute"), { click: () => act("mute") }));
    if (d.url) {
      box.append(mi("copy", t("t_copy_url"), { click: () => { BRRR.send("copy_text", { text: d.url }); close(); } }));
    }
    if (d.web) {
      box.append(mi("code", t("m_view_source"), { sc: "Ctrl+U", click: () => act("view_source") }));
    }
    box.append(mi("trashSweep", t("m_clear_data"), { click: () => act("open_clear_data") }));
    root.append(box);
  };

  // ------------------------------------------------------------ translate
  const TR_LANGS = [
    ["ko", "한국어"], ["en", "English"], ["ja", "日本語"],
    ["zh-CN", "中文 (简体)"], ["zh-TW", "中文 (繁體)"],
    ["es", "Español"], ["fr", "Français"], ["de", "Deutsch"],
    ["ru", "Русский"], ["vi", "Tiếng Việt"], ["th", "ไทย"],
    ["id", "Bahasa Indonesia"], ["pt", "Português"], ["it", "Italiano"],
  ];
  const TR_ENGINES = [
    ["google", "tr_eng_google"],
    ["bing", "tr_eng_bing"],
    ["deepl", "tr_eng_deepl"],
    ["papago", "tr_eng_papago"],
  ];

  R.translate = (d) => {
    const head = el(`<div class="head">${ic("translate", 16)}<span></span><span class="spacer"></span></div>`);
    head.children[1].textContent = t("tr_title");
    if (d.state === "done") {
      const b = el('<span class="badge accent"></span>');
      b.textContent = t("tr_done");
      head.append(b);
    } else if (d.state === "translating") {
      const b = el('<span class="badge"></span>');
      b.textContent = t("tr_busy");
      head.append(b);
    }
    root.append(head);

    const grid = el('<div class="tr-grid"></div>');
    const rLang = el('<div class="tr-row"><label></label><select class="input"></select></div>');
    rLang.querySelector("label").textContent = t("tr_target");
    const selLang = rLang.querySelector("select");
    TR_LANGS.forEach(([code, name]) => {
      const o = document.createElement("option");
      o.value = code;
      o.textContent = name;
      if (code === (d.target || "ko")) o.selected = true;
      selLang.append(o);
    });
    const rEng = el('<div class="tr-row"><label></label><select class="input"></select></div>');
    rEng.querySelector("label").textContent = t("tr_engine");
    const selEng = rEng.querySelector("select");
    TR_ENGINES.forEach(([code, lbl]) => {
      const o = document.createElement("option");
      o.value = code;
      o.textContent = t(lbl);
      if (code === (d.engine || "google")) o.selected = true;
      selEng.append(o);
    });
    grid.append(rLang, rEng);
    root.append(grid);

    const msgBox = el('<div class="tr-msg hidden"><span></span><button type="button" class="btn sm"></button></div>');
    const msgSpan = msgBox.querySelector("span");
    const msgBtn = msgBox.querySelector("button");
    msgBtn.textContent = t("tr_open_settings");
    msgBtn.onclick = () => act("translate_settings");
    root.append(msgBox);

    const btns = el('<div class="btns" style="padding-bottom:6px"></div>');
    const btnRestore = el('<button type="button" class="btn"></button>');
    btnRestore.textContent = t("tr_original");
    btnRestore.onclick = () => BRRR.send("translate_restore", { tab: d.tab });
    const btnGo = el('<button type="button" class="btn primary"></button>');
    btnGo.onclick = () => BRRR.send("translate_run", { tab: d.tab, engine: selEng.value, target: selLang.value });
    if (d.state === "done" || d.state === "translating") btns.append(btnRestore);
    btns.append(btnGo);
    root.append(btns);

    function syncMsg() {
      const eng = selEng.value;
      const missingKey = (eng === "deepl" && !d.hasDeepl) || (eng === "papago" && !d.hasPapago);
      btnGo.textContent = d.state === "translating" ? t("tr_busy") : d.state === "done" ? t("tr_again") : t("tr_go");
      btnGo.disabled = d.state === "translating" || missingKey;
      if (missingKey) {
        msgBox.className = "tr-msg";
        msgSpan.textContent = t(eng === "deepl" ? "tr_need_deepl" : "tr_need_papago");
        msgBtn.classList.remove("hidden");
      } else if (d.state === "error" && d.error) {
        msgBox.className = "tr-msg err";
        msgSpan.textContent = d.error;
        msgBtn.classList.toggle("hidden", eng !== "deepl" && eng !== "papago");
      } else {
        msgBox.className = "tr-msg hidden";
      }
      resize();
    }
    selEng.onchange = syncMsg;
    selLang.onchange = syncMsg;

    if (d.host) {
      const chk = el('<div class="chk-list" style="padding-top:0;padding-bottom:2px"><label class="chk-row"><input type="checkbox"><span></span></label></div>');
      const cb = chk.querySelector("input");
      cb.checked = !!d.always;
      cb.onchange = () => BRRR.send("translate_always_toggle", { host: d.host });
      chk.querySelector("span").textContent = t("tr_always", { host: d.host });
      root.append(chk);
    }

    const foot = el('<div class="tr-foot"><span class="spacer"></span><button type="button" class="btn sm ghost"></button></div>');
    const setBtn = foot.querySelector("button");
    setBtn.innerHTML = `${ic("settings", 13)}<span></span>`;
    setBtn.querySelector("span").textContent = t("tr_settings");
    setBtn.onclick = () => act("translate_settings");
    root.append(foot);

    syncMsg();
  };

  // ------------------------------------------------------------ nav history
  R.nav_history = (d) => {
    const box = el('<div class="control-list pad"></div>');
    (d.items || []).forEach((it) => {
      const row = mi("globe", it.title || it.url, { click: () => BRRR.send("nav_history_go", { id: it.id }) });
      const src = BRRR.favicon(it.url);
      if (src) {
        const img = document.createElement("img");
        img.src = src; img.width = 16; img.height = 16; img.style.borderRadius = "3px";
        img.onerror = () => img.replaceWith(el(ic("globe", 16)));
        row.querySelector(".ic").replaceWith(img);
      }
      row.title = it.url;
      box.append(row);
    });
    root.append(box);
    menuKeys(box);
  };

  // ------------------------------------------------------------ clear browsing data
  R.clear_data = () => {
    const head = el(`<div class="head">${ic("trashSweep", 16)}<span></span></div>`);
    head.children[1].textContent = t("cd_title");
    const list = el('<div class="chk-list"></div>');
    const checks = {};
    [["history", "cd_history", true], ["closed", "cd_closed", true], ["cookies", "cd_cookies", true], ["zoom", "cd_zoom", false]].forEach(([k, lbl, def]) => {
      const r = el('<label class="chk-row"><input type="checkbox"><span></span></label>');
      const c = r.querySelector("input");
      c.checked = def;
      checks[k] = c;
      r.querySelector("span").textContent = t(lbl);
      list.append(r);
    });
    const btns = el('<div class="btns"><button class="btn" data-a="c"></button><button class="btn danger" data-a="ok"></button></div>');
    btns.querySelector('[data-a="c"]').textContent = t("cancel");
    btns.querySelector('[data-a="ok"]').textContent = t("cd_clear");
    btns.querySelector('[data-a="c"]').onclick = close;
    btns.querySelector('[data-a="ok"]').onclick = () => BRRR.send("clear_browsing_data", {
      history: checks.history.checked,
      closed: checks.closed.checked,
      cookies: checks.cookies.checked,
      zoom: checks.zoom.checked,
    });
    root.append(head, list, btns);
  };

  // ------------------------------------------------------------ tab bar & bookmark bar context menus
  R.addr_menu = (d) => {
    const aa = (action) => () => BRRR.send("addr_action", { action, sel: d.sel || "", value: d.value || "" });
    const box = el('<div class="pad"></div>');
    box.append(
      mi("crop", t("ctx_cut"), { sc: "Ctrl+X", disabled: !d.hasSel, click: aa("cut") }),
      mi("copy", t("ctx_copy"), { sc: "Ctrl+C", disabled: !d.hasSel && !d.hasValue, click: aa("copy") }),
      mi("file", t("ctx_paste"), { sc: "Ctrl+V", disabled: !d.hasClip, click: aa("paste") }),
      mi(d.clipIsUrl ? "external" : "search", t(d.clipIsUrl ? "ctx_paste_go" : "ctx_paste_search"), { disabled: !d.hasClip, click: aa("paste_go") }),
      mi("trash", t("ctx_delete"), { disabled: !d.hasSel, click: aa("delete") }),
      sep(),
      mi("check", t("ctx_select_all"), { sc: "Ctrl+A", disabled: !d.hasValue, click: aa("select_all") })
    );
    root.append(box);
  };

  R.tabbar_menu = (d) => {
    const box = el('<div class="pad"></div>');
    box.append(mi("plus", t("m_new_tab"), { sc: "Ctrl+T", click: () => act("new_tab") }));
    if (d.closed) box.append(mi("history", t("m_reopen"), { sc: "Ctrl+Shift+T", click: () => act("reopen_tab") }));
    box.append(
      mi("search", t("m_search_tabs"), { sc: "Ctrl+Shift+A", click: () => act("search_tabs") }),
      sep(),
      mi("bookmark", t("t_bookmark_all"), { sc: "Ctrl+Shift+D", click: () => act("bookmark_all_tabs") }),
      mi("activity", t("m_task"), { sc: "Shift+Esc", click: () => act("task_manager") })
    );
    root.append(box);
  };

  R.bm_menu = (d) => {
    const box = el('<div class="pad"></div>');
    const n = d.node;
    if (n) {
      if (n.type === "folder") {
        box.append(mi("external", t("open_all"), { click: () => BRRR.send("bm_open_all", { id: n.id }) }));
      } else {
        box.append(
          mi("external", t("b_open_newtab"), { click: () => BRRR.send("bm_open", { id: n.id, newtab: true, background: false }) }),
          mi("window", t("bm_open_new_win"), { click: () => BRRR.send("bm_open", { id: n.id, window: "new" }) }),
          mi("incognito", t("bm_open_incognito"), { click: () => BRRR.send("bm_open", { id: n.id, window: "incognito" }) }),
          mi("copy", t("t_copy_url"), { click: () => { BRRR.send("copy_text", { text: n.url }); close(); } })
        );
      }
      box.append(
        sep(),
        mi("edit", t("b_edit"), { click: () => BRRR.send("popup", { kind: "star", id: n.id, rect: { left: 24, top: 80, right: 24, bottom: 80 }, align: "left" }) }),
        mi("trash", t("remove"), { cls: "danger", click: () => BRRR.send("bm_remove", { id: n.id }) }),
        sep()
      );
    }
    if (d.hasPage) box.append(mi("star", t("bm_add_page"), { click: () => act("bookmark_page") }));
    box.append(
      mi("bookmark", t("m_bookmarks"), { sc: "Ctrl+Shift+O", click: () => act("bookmarks") }),
      mi("x", t("bm_hide_bar"), { click: () => act("toggle_bm_bar") })
    );
    root.append(box);
  };

  R.search_tabs = (d) => {
    const box = el('<div class="tab-search"><input class="input" type="search" role="combobox" aria-expanded="true" aria-controls="tab-search-results"><div id="tab-search-results" class="tab-search-results" role="listbox"></div><div class="tab-search-empty"></div></div>');
    const input = box.querySelector("input"), list = box.querySelector(".tab-search-results");
    const empty = box.querySelector(".tab-search-empty");
    input.placeholder = t("m_search_tabs");
    input.setAttribute("aria-label", input.placeholder);
    empty.textContent = t("tabs_no_results");
    let matches = [], selected = 0;
    const displayTitle = (tab) => tab.newtab ? t("new_tab") : tab.title || tab.url;
    function select(index) {
      selected = index;
      const row = list.children[index];
      if (!row) { input.removeAttribute("aria-activedescendant"); return; }
      input.setAttribute("aria-activedescendant", row.id);
      [...list.children].forEach((item) => item.setAttribute("aria-selected", String(item === row)));
      row.scrollIntoView({ block: "nearest" });
    }
    function renderMatches() {
      const words = input.value.trim().toLocaleLowerCase().split(/\s+/);
      matches = d.tabs.filter((tab) => {
        const text = (displayTitle(tab) + " " + tab.url).toLocaleLowerCase();
        return words.every((word) => text.includes(word));
      });
      list.replaceChildren(...matches.map((tab) => {
        const row = el('<div class="mi" role="option"><span></span><small></small></div>');
        row.id = "tab-match-" + tab.id;
        row.firstElementChild.textContent = displayTitle(tab);
        row.lastElementChild.textContent = tab.newtab ? "" : tab.url;
        row.onclick = () => BRRR.send("search_tab_pick", { id: tab.id });
        return row;
      }));
      empty.hidden = matches.length > 0;
      select(0);
      resize();
    }
    input.oninput = renderMatches;
    input.onkeydown = (e) => {
      if (e.isComposing) return;
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        select(Math.max(0, Math.min(matches.length - 1, selected + (e.key === "ArrowDown" ? 1 : -1))));
      } else if (e.key === "Enter" && matches[selected]) {
        e.preventDefault();
        BRRR.send("search_tab_pick", { id: matches[selected].id });
      }
    };
    root.append(box);
    renderMatches();
    input.focus();
  };

  // ------------------------------------------------------------ tab menu
  R.tab_menu = (d) => {
    const ta = (a, extra) => () => BRRR.send("tab_action", Object.assign({ id: d.id, action: a }, extra || {}));
    const box = el('<div class="pad"></div>');
    box.append(
      mi("plus", t("t_new"), { click: ta("new") }),
      mi("reload", t("t_reload"), { click: ta("reload") }),
      mi("copy", t("t_dup"), { click: ta("duplicate") }),
      mi("pin", t(d.pinned ? "t_unpin" : "t_pin"), { click: ta("pin") }),
      mi(d.muted ? "volume" : "mute", t(d.muted ? "t_unmute" : "t_mute"), { click: ta("mute") }),
      mi("link", t("t_copy_url"), { click: ta("copy_url") }),
      mi("star", t("t_bookmark"), { click: ta("bookmark") })
    );
    if (d.canSleep) box.append(mi("moon", t("t_sleep"), { click: ta("sleep") }));
    box.append(sep());
    if (d.count > 1) box.append(mi("window", t("t_move_window"), { click: ta("move_new_window") }));
    (d.otherWins || []).slice(0, 5).forEach((w) => {
      const lbl = `${t("t_move_to_win")}: ${(w.title || "RUB").slice(0, 18)} (${w.count})`;
      box.append(mi("external", lbl, { click: ta("move_to_window", { target: w.id }) }));
    });
    if (d.count > 1 || (d.otherWins && d.otherWins.length)) box.append(sep());
    box.append(mi("x", t("t_close"), { sc: "Ctrl+W", click: ta("close") }));
    if (d.hasOthers) box.append(mi("x", t("t_close_others"), { click: ta("close_others") }));
    if (d.hasLeft) box.append(mi("chevL", t("t_close_left"), { click: ta("close_left") }));
    if (d.hasRight) box.append(mi("chevR", t("t_close_right"), { click: ta("close_right") }));
    if (d.closed) box.append(sep(), mi("history", t("m_reopen"), { sc: "Ctrl+Shift+T", click: ta("reopen") }));
    root.append(box);
  };

  // ------------------------------------------------------------ capture
  R.capture = () => {
    const box = el('<div class="pad"></div>');
    const opt = (icon, k, mode, sc) => {
      const c = el(`<div class="cap"><div class="bx">${ic(icon, 19)}</div><div class="tx"><div class="tt"></div><div class="dd"></div></div>${sc ? `<span class="sc">${sc}</span>` : ""}</div>`);
      c.querySelector(".tt").textContent = t(k);
      c.querySelector(".dd").textContent = t(k + "_d");
      c.onclick = () => BRRR.send("capture", { mode });
      return c;
    };
    box.append(opt("crop", "cap_region", "region", "Ctrl+Shift+S"), opt("monitor", "cap_visible", "visible"), opt("page", "cap_full", "full"), sep(), mi("folder", t("cap_folder"), { click: () => act("capture_folder") }));
    root.append(box);
  };

  // ------------------------------------------------------------ media
  function mediaName(m) {
    if (m.kind === "page") return m.title || m.url;
    try {
      const u = new URL(m.url);
      let n = decodeURIComponent(u.pathname.split("/").filter(Boolean).pop() || u.hostname);
      if (m.kind === "hls" || n.length < 3 || /^(index|master|playlist|manifest|video|chunklist)/i.test(n)) n = m.title || n;
      return n;
    } catch (e) { return m.title || m.url; }
  }
  R.media = (d) => {
    const items = d.items || [];
    const hasPageVideo = items.some((m) => m.kind === "page");
    const head = el(`<div class="head">${ic("video", 16)}<span></span><span class="badge accent"></span></div>`);
    head.children[1].textContent = t("media_title");
    head.children[2].textContent = String(items.length);
    root.append(head);
    const list = el('<div class="list"></div>');
    if (!items.length) {
      const e = el(`<div class="emptyp">${ic("video", 30)}<b></b><span></span></div>`);
      e.querySelector("b").textContent = t("media_empty");
      e.querySelector("span").textContent = t("media_empty_d");
      list.append(e);
    }
    items.forEach((m) => {
      const it = el(`<div class="item"><div class="fic">${ic(m.kind === "audio" ? "music" : "video", 18)}</div><div class="tx"><div class="nm"></div><div class="meta"></div></div><div class="acts"></div></div>`);
      it.querySelector(".nm").textContent = mediaName(m);
      it.querySelector(".nm").title = m.url;
      const meta = it.querySelector(".meta");
      const badge = (txt, cls) => { const b = document.createElement("span"); b.className = "badge " + (cls || ""); b.textContent = txt; meta.append(b); };
      if (m.kind === "page") badge((m.mime || "VIDEO").toUpperCase(), "accent");
      else if (m.kind === "hls") badge("HLS", "accent");
      else if (m.kind === "dash") badge("DASH");
      else badge((m.mime.split("/")[1] || m.kind).split(";")[0].toUpperCase().slice(0, 6));
      const bits = [];
      if (m.size > 0) bits.push(BRRR.fmtBytes(m.size));
      if (m.duration > 0) bits.push(BRRR.fmtDuration(m.duration));
      if (m.master && m.variants.length) bits.push(`${m.variants.length} ${t("media_quality")}`);
      if (m.segments) bits.push(`${m.segments} ${t("media_segments")}`);
      if (bits.length) { const s = document.createElement("span"); s.textContent = bits.join(" · "); meta.append(s); }
      const drm = /SAMPLE-AES/i.test(m.encrypted || "");
      if (drm) badge(t("media_drm"));
      const acts = it.querySelector(".acts");
      let sel = null;
      if (m.kind === "page") {
        sel = document.createElement("select");
        [
          ["", t("media_q_best")],
          ["1080", "1080p"],
          ["720", "720p"],
          ["480", "480p"],
          ["audio", d.ffmpeg ? t("media_q_mp3") : t("media_q_audio")],
        ].forEach(([val, lbl]) => {
          const o = document.createElement("option");
          o.value = val;
          o.textContent = lbl;
          sel.append(o);
        });
        acts.append(sel);
      } else if (m.master && m.variants.length > 1) {
        sel = document.createElement("select");
        m.variants.forEach((v) => {
          const o = document.createElement("option");
          o.value = v.url;
          o.textContent = (v.resolution ? v.resolution.split("x")[1] + "p" : "") + (v.bandwidth ? ` ${Math.round(v.bandwidth / 1000)}k` : "");
          sel.append(o);
        });
        acts.append(sel);
      }
      const btn = el(`<button class="btn sm primary">${ic("download", 14)}<span></span></button>`);
      btn.querySelector("span").textContent = t("media_dl");
      btn.disabled = drm;
      btn.onclick = () => BRRR.send("media_download", { tab: d.tab, id: m.id, variant: sel ? sel.value : "" });
      acts.append(btn);
      list.append(it);
    });
    root.append(list);
    const foot = el('<div class="foot"></div>');
    if (d.web && !hasPageVideo) {
      const b = el(`<button class="btn sm">${ic("sparkle", 14)}<span></span></button>`);
      b.querySelector("span").textContent = t("media_ytdlp");
      b.onclick = () => BRRR.send("media_ytdlp", { tab: d.tab });
      foot.append(b);
    }
    if (d.web && !d.ytdlp) {
      const n = el('<div class="note"></div>');
      n.textContent = t("media_ytdlp_auto");
      foot.append(n);
    }
    const n2 = el('<div class="note"></div>');
    n2.textContent = t("media_note");
    foot.append(n2);
    root.append(foot);
  };

  // ------------------------------------------------------------ downloads
  function dlMetaText(it) {
    if (it.state === "progress" || it.state === "paused") {
      const parts = [];
      if (it.state === "paused") parts.push(t("st_paused"));
      if (it.source === "hls" || it.source === "ytdlp") {
        parts.push(it.total > 0 ? Math.round((it.received / it.total) * 100) + "%" : t("st_progress"));
      } else {
        if (it.total > 0) parts.push(Math.min(100, Math.round((it.received / it.total) * 100)) + "%");
        parts.push(`${BRRR.fmtBytes(it.received)}${it.total > 0 ? " / " + BRRR.fmtBytes(it.total) : ""}`);
        if (it.state === "progress") {
          const sp = BRRR.fmtSpeed(it.speed);
          if (sp) parts.push(sp);
          const eta = BRRR.fmtEta(it.eta);
          if (eta) parts.push(eta);
        }
      }
      return parts.filter(Boolean).join(" · ");
    }
    return it.state === "done"
      ? [BRRR.fmtBytes(it.total), [it.page, it.url].map(BRRR.host).find((x) => x && x !== "rub.app")].filter(Boolean).join(" · ")
      : t("st_" + it.state) + (it.error && it.state === "failed" ? " · " + it.error.slice(0, 40) : "");
  }

  function dlRow(it) {
    const row = el(`<div class="item" data-id="${it.id}" data-state="${esc(it.state || "")}"><div class="fic">${ic(BRRR.fileIcon(it.category), 18)}</div><div class="tx"><div class="nm"></div><div class="meta"></div></div><div class="acts"></div></div>`);
    row.querySelector(".nm").textContent = it.filename || it.url;
    const meta = row.querySelector(".meta");
    const acts = row.querySelector(".acts");
    const btn = (icon, tip, fn) => { const b = el(`<button class="icon-btn">${ic(icon, 15)}</button>`); b.title = t(tip); b.onclick = (e) => { e.stopPropagation(); fn(); }; acts.append(b); };
    const dla = (a) => () => BRRR.send("dl_action", { id: it.id, action: a });
    meta.textContent = dlMetaText(it);
    if (it.state === "progress" || it.state === "paused") {
      const pct = it.total > 0 ? Math.min(1, Math.max(0, it.received / it.total)) : -1;
      const pb = el(`<div class="progress${pct < 0 ? " indet" : ""}"><i></i></div>`);
      pb.querySelector("i").style.width = Math.max(0, pct) * 100 + "%";
      row.querySelector(".tx").append(pb);
      if (it.source === "web") btn(it.state === "paused" ? "play" : "pause", it.state === "paused" ? "dl_resume" : "dl_pause", dla(it.state === "paused" ? "resume" : "pause"));
      btn("x", "dl_cancel", dla("cancel"));
    } else {
      if (it.state === "done") {
        if (/\.(docx|pptx|xlsx|hwpx|hwp|txt|md|csv)$/i.test(it.filename)) btn("doc", "dl_viewer", dla("viewer"));
        btn("folder", "dl_folder", dla("folder"));
        row.onclick = dla("open");
      } else if (it.state === "failed" && it.source === "web") {
        btn("reload", "dl_retry", dla("retry"));
      }
      btn("x", "d_remove", dla("remove"));
    }
    return row;
  }
  R.downloads = (d) => {
    const head = el(`<div class="head">${ic("download", 16)}<span></span><span class="spacer"></span><span class="link" data-a="clear"></span><span class="link" data-a="all"></span></div>`);
    head.children[1].textContent = t("dl_title");
    const clr = head.querySelector('[data-a="clear"]');
    clr.textContent = t("dl_clear_history");
    clr.title = t("dl_clear_history_tip");
    clr.hidden = !d.hasHistory;
    clr.onclick = () => BRRR.send("dl_clear_history");
    const link = head.querySelector('[data-a="all"]');
    link.textContent = t("dl_all");
    link.onclick = () => BRRR.send("open_page", { name: "downloads" });
    root.append(head);
    const list = el('<div class="list"></div>');
    if (!d.recent || !d.recent.length) {
      const e = el(`<div class="emptyp">${ic("download", 28)}<b></b></div>`);
      e.querySelector("b").textContent = t("dl_empty");
      list.append(e);
    }
    (d.recent || []).forEach((it) => list.append(dlRow(it)));
    root.append(list);
  };

  // ------------------------------------------------------------ extensions
  function extIcon(e, size) {
    return e.icon && e.dir ? `<img src="/api/ext-icon?dir=${encodeURIComponent(e.dir)}&file=${encodeURIComponent(e.icon)}" alt="" width="${size}" height="${size}">` : ic("puzzle", size);
  }
  R.ext_review = (d) => {
    const seq = P.seq;
    const lang = controlText;
    const features = d.features || {};
    const clean = text => String(text || "").replace(/[\u0000-\u001f\u007f\u202a-\u202e\u2066-\u2069]/g, " ").slice(0, 128);
    root.style.width = "420px";
    const head = el('<div class="head">' + ic("puzzle", 16) + '<span></span></div>');
    head.querySelector("span").textContent = lang("확장앱 권한 확인", "Review extension access", "拡張機能の権限を確認");
    const form = el('<div class="form"></div>');
    form.style.cssText = "padding:4px 16px 12px;display:flex;flex-direction:column;gap:10px;overflow-wrap:anywhere";
    const text = (value, style, tag = "div") => {
      const part = document.createElement(tag);
      if (style) part.style.cssText = style;
      part.textContent = value;
      form.append(part);
    };
    text(clean(d.name), "font-size:15px;font-weight:700", "bdi");
    const source = d.source === "chrome" ? "Chrome Web Store" : d.source === "firefox" ? "Firefox" : t("e_local_src");
    text([source, clean(d.storeId), clean(d.version)].filter(Boolean).join(" · "), "color:var(--text-2)");
    text("RUB ID " + d.id, "font-family:monospace;font-size:12px");
    text(lang("서명을 확인하지 않았습니다. 신뢰하는 패키지만 허용하세요.",
      "Signature unverified. Allow only packages you trust.",
      "署名は未確認です。信頼するパッケージだけを許可してください。"), "font-weight:600;color:var(--danger)");
    if (features.newtab) text(lang("새 탭의 첫 화면을 바꿉니다.", "Replaces the new tab page.", "新しいタブの画面を置き換えます。"));
    if (features.storage) text(lang("확장 화면에서 설정을 기기에 저장합니다.", "Can save settings on this device from extension pages.", "拡張機能の設定をこの端末に保存できます。"));
    if (features.sites?.length) {
      text(lang("다음 사이트의 내용을 읽고 변경할 수 있습니다.", "Can read and change pages on these sites", "次のサイトの内容を読み取り、変更できます。"), "font-weight:600");
      text(features.sites.join("\n"), "max-height:140px;overflow-y:auto;white-space:pre-wrap;font-family:monospace;user-select:text");
    }
    if (features.limited) text(lang("백그라운드 작업, 브라우저 제어, 전체 사이트 접근은 허용하지 않습니다.",
      "Background tasks, browser control and access to all sites are unavailable.",
      "バックグラウンド処理、ブラウザの制御、全サイトへのアクセスは許可されません。"), "color:var(--text-2)");
    const buttons = el('<div class="btns"><button class="btn"></button><button class="btn primary"></button></div>');
    const [cancel, allow] = buttons.children;
    cancel.textContent = t("cancel");
    allow.textContent = lang("확장앱 허용", "Allow extension", "拡張機能を許可");
    const answer = (event, accept) => {
      if (!event.isTrusted) return;
      const keyboard = event.type === "keydown" && document.activeElement === allow;
      cancel.disabled = allow.disabled = true;
      BRRR.send("ext_review", { seq, nonce: d.nonce, accept, keyboard });
    };
    for (const button of [cancel, allow]) {
      button.onclick = event => answer(event, button === allow);
      button.onfocus = () => { button.style.outline = "2px solid var(--accent)"; };
      button.onblur = () => { button.style.outline = ""; };
      button.style.outlineOffset = "2px";
      button.onkeydown = event => {
        if (!event.isTrusted || event.isComposing || event.ctrlKey || event.altKey || event.metaKey) return;
        if (event.key === "Tab") {
          event.preventDefault();
          controlFocus(button === cancel ? allow : cancel);
        } else if (event.key === "Enter" || event.key === " ") {
          event.preventDefault();
          if (!event.repeat) answer(event, button === allow);
        }
      };
    }
    root.append(head, form, buttons);
    cancel.focus();
  };

  R.extensions = (d) => {
    const head = el(`<div class="head">${ic("puzzle", 16)}<span></span></div>`);
    head.children[1].textContent = t("ext_title");
    root.append(head);
    if (d.store) {
      const b = el(`<div class="banner"><div class="note"></div><button class="btn sm primary">${ic("plus", 14)}<span></span></button></div>`);
      b.querySelector(".note").textContent = t(d.store === "chrome" ? "ext_store_chrome" : "ext_store_firefox");
      b.querySelector("span").textContent = t("add_to_brrr");
      b.querySelector("button").onclick = () => BRRR.send("ext_install_current");
      root.append(b);
    }
    const list = el('<div class="list"></div>');
    const items = (d.items || []).filter((e) => e.enabled !== false);
    if (!items.length) {
      const e = el(`<div class="emptyp">${ic("puzzle", 28)}<b></b></div>`);
      e.querySelector("b").textContent = t("ext_empty");
      list.append(e);
    }
    items.forEach((e) => {
      const row = el(`<div class="item"><div class="fic">${extIcon(e, 20)}</div><div class="tx"><div class="nm"></div><div class="meta"></div></div><div class="acts"></div></div>`);
      row.querySelector(".nm").textContent = e.name || e.id;
      row.querySelector(".meta").textContent = e.version ? "v" + e.version : "";
      const img = row.querySelector("img");
      if (img) img.onerror = () => { row.querySelector(".fic").innerHTML = ic("puzzle", 18); };
      const pin = el(`<button class="icon-btn">${ic("pin", 15)}</button>`);
      pin.title = t(e.pinned ? "ext_unpin" : "ext_pin");
      if (e.pinned) pin.style.color = "var(--accent)";
      pin.onclick = (ev) => { ev.stopPropagation(); BRRR.send("ext_pin", { id: e.id }); };
      row.querySelector(".acts").append(pin);
      row.onclick = () => BRRR.send("ext_open", { id: e.id });
      list.append(row);
    });
    root.append(list);
    const box = el('<div class="pad"></div>');
    box.append(sep(), mi("settings", t("ext_manage"), { click: () => BRRR.send("open_page", { name: "extensions" }) }));
    root.append(box);
  };

  // ------------------------------------------------------------ bookmark star
  R.star = (d) => {
    if (d.none) { close(); return; }
    const head = el(`<div class="head">${ic(d.isFolder ? "folder" : "starFill", 16)}<span></span></div>`);
    head.querySelector(".ic").style.color = "#f5a524";
    head.children[1].textContent = t(d.created ? "star_added" : "star_edit");
    const form = el(`<div class="form"><label><span></span><input class="input" id="bn"></label>${d.isFolder ? "" : '<label><span></span><input class="input" id="bu"></label>'}<label><span></span><select class="input" id="bf"></select></label></div>`);
    const labels = form.querySelectorAll("label > span");
    labels[0].textContent = t("name");
    if (!d.isFolder) {
      labels[1].textContent = t("url");
      labels[2].textContent = t("folder");
    } else {
      labels[1].textContent = t("folder");
    }
    const inp = form.querySelector("#bn");
    const urlInp = form.querySelector("#bu");
    inp.value = d.title || "";
    if (urlInp) urlInp.value = d.url || "";
    const selF = form.querySelector("#bf");
    (d.folders || []).forEach((f) => {
      if (d.isFolder && f.id === d.id) return;
      const o = document.createElement("option");
      o.value = f.id;
      o.textContent = "  ".repeat(f.depth) + (f.id === 1 ? t("b_bar") : f.id === 2 ? t("b_other") : f.title);
      if (f.id === d.parent) o.selected = true;
      selF.append(o);
    });
    const btns = el(`<div class="btns"><button class="btn danger"></button><button class="btn primary"></button></div>`);
    btns.children[0].textContent = t("remove");
    btns.children[1].textContent = t("done");
    const save = () => {
      const payload = { id: d.id, title: inp.value, parent: +selF.value };
      if (urlInp) payload.url = urlInp.value.trim();
      BRRR.send("bm_save", payload);
    };
    btns.children[0].onclick = () => BRRR.send("bm_remove", { id: d.id });
    btns.children[1].onclick = save;
    inp.addEventListener("keydown", (e) => { if (e.key === "Enter") save(); });
    if (urlInp) urlInp.addEventListener("keydown", (e) => { if (e.key === "Enter") save(); });
    root.append(head, form, btns);
    setTimeout(() => { inp.focus(); inp.select(); }, 30);
  };

  // ------------------------------------------------------------ bookmark folder
  R.bm_folder = () => {
    const node = P.bmStack[P.bmStack.length - 1];
    if (P.bmStack.length > 1 || node.title) {
      const head = el(`<div class="head"></div>`);
      if (P.bmStack.length > 1) {
        const b = el(`<button class="icon-btn">${ic("chevL", 15)}</button>`);
        b.onclick = () => { P.bmStack.pop(); render(); };
        head.append(b);
      } else head.insertAdjacentHTML("beforeend", ic("folder", 16));
      const s = document.createElement("span");
      s.className = "ellipsis";
      s.textContent = node.id === 1 ? t("b_bar") : node.id === 2 ? t("b_other") : node.title;
      head.append(s);
      root.append(head);
    }
    const box = el('<div class="pad list"></div>');
    const kids = node.children || [];
    if (!kids.length) {
      const e = el('<div class="emptyp"></div>');
      e.textContent = t("empty_folder");
      box.append(e);
    }
    kids.forEach((n) => {
      let row;
      if (n.type === "folder") {
        row = mi("folder", n.title, { click: () => { P.bmStack.push(n); render(); } });
        row.querySelector(".ic").style.color = "#e0a43a";
        row.insertAdjacentHTML("beforeend", ic("chevR", 14));
      } else {
        row = mi("globe", n.title || n.url, { click: (e) => BRRR.send("bm_open", { id: n.id, newtab: e.ctrlKey, background: e.ctrlKey }) });
        const src = BRRR.favicon(n.url);
        if (src) {
          const img = document.createElement("img");
          img.src = src;
          img.width = 16; img.height = 16;
          img.style.borderRadius = "3px";
          img.onerror = () => img.replaceWith(el(ic("globe", 16)));
          row.querySelector(".ic").replaceWith(img);
        }
        row.title = n.url;
        row.addEventListener("auxclick", (e) => { if (e.button === 1) BRRR.send("bm_open", { id: n.id, newtab: true, background: true }); });
      }
      box.append(row);
    });
    root.append(box);
    if (node.id && kids.some((k) => k.type === "url")) {
      const f = el('<div class="pad" style="padding-top:0"></div>');
      f.append(sep(), mi("external", t("open_all"), { click: () => BRRR.send("bm_open_all", { id: node.id }) }));
      root.append(f);
    }
  };
  R.bm_overflow = R.bm_folder;

  // ------------------------------------------------------------ passwords
  R.pw_save = (d) => {
    if (!d.origin) { close(); return; }
    const head = el(`<div class="head">${ic("key", 16)}<span></span></div>`);
    head.children[1].textContent = t(d.update ? "pw_update_q" : "pw_save_q");
    const host = el('<div class="note" style="padding:0 14px 6px"></div>');
    host.textContent = d.host;
    const form = el(`<div class="form"><label><span></span><input class="input" id="pu" autocomplete="off"></label><label><span></span><div class="row"><input class="input" id="pp" type="password" autocomplete="off" style="flex:1"><button class="icon-btn" id="peye">${ic("eye", 15)}</button></div></label></div>`);
    const sp = form.querySelectorAll("label > span");
    sp[0].textContent = t("pw_username");
    sp[1].textContent = t("pw_password");
    const pu = form.querySelector("#pu"), pp = form.querySelector("#pp");
    pu.value = d.user || "";
    pp.value = d.pass || "";
    form.querySelector("#peye").onclick = () => { pp.type = pp.type === "password" ? "text" : "password"; form.querySelector("#peye").innerHTML = ic(pp.type === "password" ? "eye" : "eyeOff", 15); };
    const btns = el(`<div class="btns"><button class="btn ghost" data-a="never"></button><span class="spacer"></span><button class="btn" data-a="later"></button><button class="btn primary" data-a="save"></button></div>`);
    btns.querySelector('[data-a="never"]').textContent = t("pw_never");
    btns.querySelector('[data-a="later"]').textContent = t("pw_not_now");
    btns.querySelector('[data-a="save"]').textContent = t(d.update ? "pw_update" : "save");
    btns.querySelector('[data-a="never"]').onclick = () => BRRR.send("pw_popup_never");
    btns.querySelector('[data-a="later"]').onclick = () => BRRR.send("pw_popup_dismiss");
    btns.querySelector('[data-a="save"]').onclick = () => BRRR.send("pw_popup_save", { user: pu.value.trim(), pass: pp.value });
    btns.style.alignItems = "center";
    root.append(head, host, form, btns);
  };
  R.pw_site = (d) => {
    const head = el(`<div class="head">${ic("key", 16)}<span></span></div>`);
    head.children[1].textContent = d.host ? `${t("pw_title")} · ${d.host}` : t("pw_title");
    root.append(head);
    const box = el('<div class="pad list"></div>');
    if (!d.accounts || !d.accounts.length) {
      const e = el('<div class="emptyp"></div>');
      e.textContent = t("pw_none_site");
      box.append(e);
    }
    (d.accounts || []).forEach((a) => {
      const row = mi("key", a.username || t("pw_no_username"), { click: () => BRRR.send("pw_popup_fill", { id: a.id }) });
      if (!d.canFill) row.style.opacity = ".6";
      row.insertAdjacentHTML("beforeend", `<span class="sc">${esc(t("pw_fill"))}</span>`);
      box.append(row);
    });
    root.append(box);
    const f = el('<div class="pad" style="padding-top:0"></div>');
    f.append(sep(), mi("settings", t("pw_manage"), { click: () => BRRR.send("open_page", { name: "passwords" }) }));
    root.append(f);
  };

  // ------------------------------------------------------------ omnibox
  function omniItems() {
    const d = P.data || {};
    const out = [];
    (d.items || []).forEach((i) => out.push({
      kind: i.type,
      tabId: i.tabId || 0,
      main: i.type === "search" || i.type === "url" ? i.text : i.text || i.url,
      sub: i.type === "search" ? `${t("o_search")}` : i.url,
      value: i.type === "search" ? i.text : i.url,
    }));
    (d.suggest || []).forEach((s) => out.push({ kind: "suggest", tabId: 0, main: s, sub: "", value: s }));
    return out;
  }
  R.omni = (d) => {
    root.style.width = (d.width || 480) + "px";
    const box = el('<div class="omni"></div>');
    omniItems().forEach((it, i) => {
      const icon = { search: "search", url: "globe", bookmark: "star", history: "history", suggest: "search", tab: "window" }[it.kind] || "globe";
      const row = mi(icon, "", {});
      const lbl = row.querySelector(".lbl");
      lbl.innerHTML = `<span class="main"></span><span class="sub"></span>`;
      lbl.querySelector(".main").textContent = it.main;
      lbl.querySelector(".sub").textContent = it.kind === "search" ? "— " + t("o_search") : it.kind === "url" ? "— " + t("o_go") : it.sub ? "— " + it.sub : "";
      if (it.kind === "tab") {
        const b = document.createElement("span");
        b.className = "omni-tab-badge";
        b.textContent = t("o_switch_tab");
        row.append(b);
      }
      if (i === P.omniIdx) row.classList.add("sel");
      row.addEventListener("mousedown", (e) => { e.preventDefault(); BRRR.send("omni_pick", { value: it.value, tabId: it.tabId || 0 }); });
      box.append(row);
    });
    root.append(box);
  };

  // ------------------------------------------------------------ toast
  R.toast = (d) => {
    const k = d.kind;
    let icon = "info", title = t("info"), desc = d.name || "", bad = false, actions = [];
    if (k === "dl_start") { icon = "download"; title = t("dl_start"); }
    else if (k === "dl_done") { icon = "check"; title = t("dl_done"); actions = [["dl_open", "open"], ["dl_folder", "folder"]]; }
    else if (k === "dl_failed") { icon = "x"; bad = true; title = t("dl_failed"); desc = (d.name || "") + (d.error ? " · " + d.error : ""); actions = [["dl_all", "downloads"]]; }
    else if (k === "update") {
      icon = "download";
      const switching = d.channel && d.buildChannel && d.channel !== d.buildChannel;
      title = t(d.ready ? "up_ready" : switching ? "up_target" : "up_available");
      desc = "RUB v" + d.version + (d.channel ? " · " + t("up_" + d.channel) : "");
      const restart = switching ? "up_restart_" + d.channel : "up_restart_long";
      const download = switching ? "up_download_" + d.channel : "up_download";
      actions = d.manual ? [["up_page", "cmd:update_page"]] : d.ready ? [[restart, "cmd:update_restart"]] : [[download, "cmd:update_download"]];
    }
    else if (k === "default_browser") { icon = "globe"; title = t("db_ask"); desc = t("db_ask_d"); actions = [["db_set", "cmd:default_set"], ["db_never", "cmd:default_dismiss"]]; }
    else if (k === "capture") { icon = "camera"; title = t(d.path ? "cap_saved" : "cap_copied"); desc = d.path ? (d.copied ? t("cap_copied") : d.path) : ""; if (d.path) actions = [["dl_open", "open"], ["dl_folder", "folder"]]; }
    else if (k === "info") {
      title = t(d.text || "info");
      if (d.text === "ext_failed" || d.text === "save_page_failed") bad = true;
      if (d.error) desc = d.error === "already" ? t("ext_already") : d.error;
      if (d.text === "ext_installing") icon = "puzzle";
      if (d.text === "ext_installed") icon = "check";
      if (d.text === "pw_saved") icon = "key";
    }
    const box = el(`<div class="toast"><div class="ti${bad ? " bad" : ""}">${ic(icon, 16)}</div><div class="tx"><div class="tt"></div><div class="ds"></div><div class="acts"></div></div><button class="icon-btn">${ic("x", 14)}</button></div>`);
    box.querySelector(".tt").textContent = title;
    const ds = box.querySelector(".ds");
    ds.textContent = desc;
    ds.title = desc;
    if (!desc) ds.remove();
    const acts = box.querySelector(".acts");
    actions.forEach(([lbl, a]) => {
      const b = el('<button class="btn sm"></button>');
      b.textContent = t(lbl);
      b.onclick = () => {
        if (k === "update") updateAction(b, a.slice(4), d.version, d.channel);
        else if (a.startsWith("cmd:")) BRRR.send(a.slice(4));
        else BRRR.send("toast_action", { action: a, path: d.path || "", id: d.id || 0 });
      };
      if (a === actions[0][1] && a.startsWith("cmd:")) b.classList.add("primary");
      acts.append(b);
    });
    if (!actions.length) acts.remove();
    box.querySelector(".icon-btn").onclick = close;
    root.append(box);
    clearTimeout(toastTimer);
    let hover = false;
    root.onmouseenter = () => (hover = true);
    root.onmouseleave = () => { hover = false; arm(); };
    const life = k === "update" || k === "default_browser" ? 14000 : k === "dl_start" || d.text === "ext_installing" ? 2600 : 5000;
    const arm = () => { clearTimeout(toastTimer); toastTimer = setTimeout(() => { if (!hover && P.kind === "toast") close(); }, life); };
    arm();
  };

  // ------------------------------------------------------------ capture region
  R.capture_region = (d) => {
    // Keep drag handlers on a disposable element. The popup root is reused
    // for subsequent captures and unrelated browser menus.
    const stage = el('<div class="capture-stage"></div>');
    root.append(stage);
    stage.innerHTML = `<img class="shot" src="/api/capture?t=${d.t}" alt=""><div class="mask"></div><div class="hint"></div>`;
    stage.querySelector(".hint").textContent = t("cap_hint") + " · Ctrl+C " + t("cap_copy");
    let sel = null, start = null, box = null, bar = null, sizeEl = null;
    const W = () => stage.clientWidth, H = () => stage.clientHeight;
    function draw() {
      if (!sel) return;
      stage.querySelector(".mask").style.display = "none";
      if (!box) { box = document.createElement("div"); box.className = "sel"; stage.append(box); sizeEl = document.createElement("div"); sizeEl.className = "size"; stage.append(sizeEl); }
      Object.assign(box.style, { left: sel.x + "px", top: sel.y + "px", width: sel.w + "px", height: sel.h + "px" });
      Object.assign(sizeEl.style, { left: sel.x + "px", top: Math.max(22, sel.y) + "px" });
      sizeEl.textContent = `${Math.round(sel.w * devicePixelRatio)} × ${Math.round(sel.h * devicePixelRatio)}`;
    }
    function showBar() {
      if (bar) bar.remove();
      bar = el(`<div class="bar"><button class="btn sm" data-a="cancel"></button><button class="btn sm" data-a="copy">${ic("copy", 14)}<span></span></button><button class="btn sm primary" data-a="save">${ic("download", 14)}<span></span></button></div>`);
      bar.querySelector('[data-a="cancel"]').textContent = t("cap_cancel");
      bar.querySelector('[data-a="copy"] span').textContent = t("cap_copy");
      bar.querySelector('[data-a="save"] span').textContent = t("cap_save");
      bar.addEventListener("pointerdown", (e) => e.stopPropagation());
      bar.querySelectorAll("button").forEach((b) => (b.onclick = () => finish(b.dataset.a)));
      stage.append(bar);
      const bw = bar.offsetWidth, bh = bar.offsetHeight;
      let x = sel.x + sel.w - bw, y = sel.y + sel.h + 8;
      if (y + bh > H() - 6) y = Math.max(6, sel.y + sel.h - bh - 8);
      x = Math.max(6, Math.min(W() - bw - 6, x));
      Object.assign(bar.style, { left: x + "px", top: y + "px" });
    }
    let finished = false;
    function finish(a) {
      if (finished || !stage.isConnected) return;
      finished = true;
      if (a === "cancel" || !sel) { BRRR.send("capture_cancel"); return; }
      BRRR.send("capture_region_done", { x: sel.x / W(), y: sel.y / H(), w: sel.w / W(), h: sel.h / H(), copy: a === "copy" });
    }
    stage.addEventListener("pointerdown", (e) => {
      if (e.button !== 0) return;
      start = { x: e.clientX, y: e.clientY };
      if (bar) { bar.remove(); bar = null; }
      stage.setPointerCapture(e.pointerId);
      const hint = stage.querySelector(".hint");
      if (hint) hint.remove();
    });
    stage.addEventListener("pointermove", (e) => {
      if (!start) return;
      const x = Math.max(0, Math.min(e.clientX, W())), y = Math.max(0, Math.min(e.clientY, H()));
      sel = { x: Math.min(start.x, x), y: Math.min(start.y, y), w: Math.abs(x - start.x), h: Math.abs(y - start.y) };
      draw();
    });
    stage.addEventListener("pointerup", () => {
      if (!start) return;
      start = null;
      if (sel && sel.w > 4 && sel.h > 4) showBar();
    });
    stage.addEventListener("dblclick", () => { if (sel) finish("save"); });
    P.onKey = (e) => {
      if (e.isComposing || e.repeat) return;
      if (e.key === "Escape") return finish("cancel");
      if (start || !sel || sel.w <= 4 || sel.h <= 4) return;
      if (e.ctrlKey && !e.altKey && !e.shiftKey && (e.code === "KeyC" || e.key.toLowerCase() === "c")) {
        e.preventDefault();
        finish("copy");
      } else if (e.key === "Enter") {
        e.preventDefault();
        finish("save");
      }
    };
  };

  document.addEventListener("keydown", (e) => {
    if (P.kind === "capture_region" && P.onKey) return P.onKey(e);
    if (e.key === "Escape") close();
  });
  document.addEventListener("contextmenu", (e) => { if (!e.target.closest("input")) e.preventDefault(); });

  function render() {
    clearTimeout(toastTimer);
    P.onKey = null;
    root.onmouseenter = root.onmouseleave = null;
    root.innerHTML = "";
    root.scrollTop = 0;
    root.removeAttribute("style");
    root.className = "k-" + P.kind;
    const fn = R[P.kind];
    if (fn) fn(P.data || {});
    root.querySelectorAll("select").forEach(inlineSelect);
    if (root.childElementCount) resize();
  }

  BRRR.send("popup_ready");
})();
