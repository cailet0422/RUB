(function () {
  const { ic, t } = BRRR;
  const $ = (id) => document.getElementById(id);
  const CATS = ["doc", "image", "video", "audio", "archive", "program", "other"];
  const LABEL_COLORS = ["#e5484d", "#f76b15", "#f5a524", "#30a46c", "#12a594", "#0090ff", "#3e63dd", "#8e4ec6", "#d6409f", "#8a929e"];
  let items = [], labels = [], view = "all", q = "", sort = "new", sel = new Set(), downloadDir = "";

  $("logo").innerHTML = ic("download", 16);
  $("sic").innerHTML = ic("search", 15);

  const labelColor = (name) => (labels.find((l) => l.name === name) || {}).color || "#8a929e";
  const isActive = (i) => i.state === "progress" || i.state === "paused";

  function filtered() {
    let v = items.slice();
    if (view === "active") v = v.filter(isActive);
    else if (view === "starred") v = v.filter((i) => i.starred);
    else if (view.startsWith("cat:")) v = v.filter((i) => i.category === view.slice(4));
    else if (view.startsWith("src:")) { const s = view.slice(4); v = v.filter((i) => (s === "video" ? ["video", "hls", "ytdlp"].includes(i.source) : i.source === s)); }
    else if (view.startsWith("label:")) { const l = view.slice(6); v = v.filter((i) => (i.labels || []).includes(l)); }
    if (q) {
      const ql = q.toLowerCase();
      v = v.filter((i) => (i.filename || "").toLowerCase().includes(ql) || (i.url || "").toLowerCase().includes(ql) || (i.page || "").toLowerCase().includes(ql) || (i.labels || []).some((l) => l.toLowerCase().includes(ql)));
    }
    const by = {
      new: (a, b) => (b.started || 0) - (a.started || 0),
      old: (a, b) => (a.started || 0) - (b.started || 0),
      name: (a, b) => (a.filename || "").localeCompare(b.filename || ""),
      size: (a, b) => (b.total || 0) - (a.total || 0),
    }[sort];
    return v.sort(by);
  }

  function menu(x, y, entries) {
    document.querySelectorAll(".dropmenu").forEach((m) => m.remove());
    const m = document.createElement("div");
    m.className = "dropmenu";
    entries.forEach((it) => {
      if (it === "-") { const s = document.createElement("div"); s.className = "sep"; m.append(s); return; }
      const d = document.createElement("div");
      d.className = "mi" + (it.danger ? " danger" : "");
      d.innerHTML = (it.dot ? `<span class="dot" style="background:${it.dot}"></span>` : ic(it.icon || "check", 15)) + `<span></span>` + (it.checked ? `<span class="chk">${ic("check", 14)}</span>` : "");
      d.querySelector("span:not(.dot):not(.chk)").textContent = it.label;
      d.onclick = (e) => { e.stopPropagation(); if (!it.keep) m.remove(); it.fn(d); };
      m.append(d);
    });
    document.body.append(m);
    m.style.left = Math.max(8, Math.min(x, innerWidth - m.offsetWidth - 8)) + "px";
    m.style.top = Math.max(8, Math.min(y, innerHeight - m.offsetHeight - 8)) + "px";
    setTimeout(() => document.addEventListener("mousedown", function h(e) { if (!m.contains(e.target)) { m.remove(); document.removeEventListener("mousedown", h); } }), 0);
    return m;
  }

  function prompt2(title, value, onOk) {
    const back = document.createElement("div");
    back.className = "modal-back";
    back.innerHTML = `<div class="modal" style="width:min(420px,calc(100vw - 40px))"><header></header><div class="body"><input class="input" style="width:100%"><div class="row" style="margin-top:12px;gap:6px" id="colors"></div></div><footer><button class="btn"></button><button class="btn primary"></button></footer></div>`;
    back.querySelector("header").textContent = title;
    const inp = back.querySelector("input");
    inp.value = value.name || "";
    let color = value.color || LABEL_COLORS[(labels.length * 3) % LABEL_COLORS.length];
    const cw = back.querySelector("#colors");
    LABEL_COLORS.forEach((c) => {
      const b = document.createElement("button");
      b.style.cssText = `width:24px;height:24px;border-radius:12px;border:2px solid ${c === color ? "var(--text)" : "transparent"};background:${c};padding:0`;
      b.onclick = () => { color = c; cw.querySelectorAll("button").forEach((x) => (x.style.borderColor = "transparent")); b.style.borderColor = "var(--text)"; };
      cw.append(b);
    });
    const [c, o] = back.querySelectorAll("footer button");
    c.textContent = t("cancel");
    o.textContent = t("save");
    const close = () => back.remove();
    c.onclick = close;
    o.onclick = () => { const n = inp.value.trim(); if (n) { onOk(n, color); close(); } };
    inp.addEventListener("keydown", (e) => { if (e.key === "Enter") o.click(); if (e.key === "Escape") close(); });
    document.body.append(back);
    setTimeout(() => inp.focus(), 20);
  }

  // ------------------------------------------------------------ sidebar
  function renderNav() {
    const nav = $("nav");
    nav.innerHTML = "";
    const count = (f) => items.filter(f).length;
    const nv = (key, icon, label, n, extra) => {
      const d = document.createElement("div");
      d.className = "nv" + (view === key ? " on" : "");
      d.innerHTML = (extra && extra.dot ? `<span class="dot" style="background:${extra.dot}"></span>` : ic(icon, 16)) + `<span class="ellipsis"></span><span class="cnt"></span>`;
      d.querySelector(".ellipsis").textContent = label;
      d.querySelector(".cnt").textContent = n || "";
      d.onclick = () => { view = key; sel.clear(); render(); };
      if (extra && extra.ctx) d.addEventListener("contextmenu", (e) => { e.preventDefault(); extra.ctx(e); });
      if (extra && extra.drop) {
        d.addEventListener("dragover", (e) => { if (e.dataTransfer.types.includes("text/brrr-dl")) { e.preventDefault(); d.style.outline = "2px dashed var(--accent)"; } });
        d.addEventListener("dragleave", () => (d.style.outline = ""));
        d.addEventListener("drop", (e) => { e.preventDefault(); d.style.outline = ""; extra.drop(e.dataTransfer.getData("text/brrr-dl").split(",").map(Number)); });
      }
      nav.append(d);
      return d;
    };
    const grp = (k) => { const g = document.createElement("div"); g.className = "grp"; g.textContent = t(k); nav.append(g); return g; };
    nv("all", "grid", t("d_all"), items.length);
    nv("active", "download", t("d_active"), count(isActive));
    nv("starred", "star", t("d_starred"), count((i) => i.starred));
    grp("d_categories");
    CATS.forEach((c) => nv("cat:" + c, BRRR.fileIcon(c), t("c_" + c), count((i) => i.category === c)));
    grp("d_sources");
    nv("src:capture", "camera", t("d_src_capture"), count((i) => i.source === "capture"));
    nv("src:video", "video", t("d_src_video"), count((i) => ["video", "hls", "ytdlp"].includes(i.source)));
    const g = grp("d_labels");
    const addB = document.createElement("button");
    addB.className = "icon-btn";
    addB.style.cssText = "width:22px;height:22px;float:right;margin-top:-4px";
    addB.innerHTML = ic("plus", 13);
    addB.title = t("d_add_label");
    addB.onclick = () => prompt2(t("d_add_label"), {}, (name, color) => { if (!labels.some((l) => l.name === name)) { labels.push({ name, color }); BRRR.call("dl_labels", { labels }); render(); } });
    g.append(addB);
    labels.forEach((l) => nv("label:" + l.name, "tag", l.name, count((i) => (i.labels || []).includes(l.name)), {
      dot: l.color,
      drop: (ids) => BRRR.call("dl_bulk", { ids, action: "label_add", label: l.name }),
      ctx: (e) => menu(e.clientX, e.clientY, [
        { icon: "edit", label: t("d_label_rename"), fn: () => prompt2(t("d_label_rename"), l, (name, color) => {
          const old = l.name;
          l.color = color;
          if (name !== old) { BRRR.call("dl_label_rename", { old, new: name }); if (view === "label:" + old) view = "label:" + name; l.name = name; }
          BRRR.call("dl_labels", { labels });
        }) },
        { icon: "trash", label: t("d_label_delete"), danger: true, fn: () => { BRRR.call("dl_label_delete", { name: l.name }); if (view === "label:" + l.name) view = "all"; } },
      ]),
    }));
  }

  // ------------------------------------------------------------ rows
  function sub(i) {
    const parts = [];
    if (isActive(i)) {
      if (i.state === "paused") parts.push(t("st_paused"));
      if (i.source === "hls" || i.source === "ytdlp") {
        parts.push(i.total > 0 ? Math.round((i.received / i.total) * 100) + "%" : t("st_progress"));
      } else {
        if (i.total > 0) parts.push(Math.min(100, Math.round((i.received / i.total) * 100)) + "%");
        parts.push(BRRR.fmtBytes(i.received) + (i.total > 0 ? " / " + BRRR.fmtBytes(i.total) : ""));
        if (i.state === "progress") {
          const sp = BRRR.fmtSpeed(i.speed);
          if (sp) parts.push(sp);
          const eta = BRRR.fmtEta(i.eta);
          if (eta) parts.push(eta);
        }
      }
    } else {
      if (i.state !== "done") parts.push(t("st_" + i.state));
      if (i.total > 0 && i.state === "done") parts.push(BRRR.fmtBytes(i.total));
      const h = [i.page, i.url].map(BRRR.host).find((x) => x && x !== "rub.app");
      if (h) parts.push(h);
      parts.push(BRRR.fmtDate(i.finished || i.started));
    }
    return parts.filter(Boolean).join(" · ");
  }

  function rowEl(i) {
    const r = document.createElement("div");
    r.className = "r" + (sel.has(i.id) ? " sel" : "");
    r.dataset.id = i.id;
    r.draggable = true;
    r.innerHTML = `<input type="checkbox"><div class="ico"></div><div class="main"><div class="ttl"></div><div class="sub"></div></div><div class="labels"></div><div class="acts"></div>`;
    const cb = r.querySelector("input");
    cb.checked = sel.has(i.id);
    cb.onclick = (e) => { e.stopPropagation(); cb.checked ? sel.add(i.id) : sel.delete(i.id); r.classList.toggle("sel", cb.checked); renderBulk(); };
    const ico = r.querySelector(".ico");
    if (i.category === "image" && i.state === "done") {
      const img = document.createElement("img");
      img.className = "thumb";
      img.loading = "lazy";
      img.src = "/api/file?path=" + encodeURIComponent(i.path);
      img.onerror = () => { ico.innerHTML = ic("image", 18); r.classList.add("missing"); };
      ico.append(img);
    } else ico.innerHTML = ic(BRRR.fileIcon(i.category), 18);
    r.querySelector(".ttl").textContent = i.filename || i.url;
    r.querySelector(".ttl").title = i.path;
    r.querySelector(".sub").textContent = sub(i);
    if (isActive(i)) {
      const pct = i.total > 0 ? i.received / i.total : -1;
      const pb = document.createElement("div");
      pb.className = "progress" + (pct < 0 ? " indet" : "");
      pb.innerHTML = "<i></i>";
      pb.querySelector("i").style.width = Math.max(0, pct) * 100 + "%";
      pb.style.marginTop = "6px";
      r.querySelector(".main").append(pb);
    }
    const lb = r.querySelector(".labels");
    (i.labels || []).forEach((l) => {
      const c = document.createElement("span");
      c.className = "chip";
      c.innerHTML = `<span class="dot" style="background:${labelColor(l)}"></span><span></span>`;
      c.lastChild.textContent = l;
      lb.append(c);
    });
    const acts = r.querySelector(".acts");
    const btn = (icon, tip, fn, cls) => {
      const b = document.createElement("button");
      b.className = "icon-btn " + (cls || "");
      b.innerHTML = ic(icon, 15);
      b.title = tip;
      b.onclick = (e) => { e.stopPropagation(); fn(e); };
      acts.append(b);
      return b;
    };
    const act = (a) => () => BRRR.call("dl_action", { id: i.id, action: a }).then((res) => { if (res && res.error === "missing") BRRR.flash(t("d_missing")); });
    if (isActive(i)) {
      if (i.source === "web") btn(i.state === "paused" ? "play" : "pause", t(i.state === "paused" ? "dl_resume" : "dl_pause"), act(i.state === "paused" ? "resume" : "pause"));
      btn("x", t("dl_cancel"), act("cancel"));
    } else {
      const star = btn(i.starred ? "starFill" : "star", t("d_star"), act("star"));
      if (i.starred) { star.style.color = "#f5a524"; r.querySelector(".acts").style.opacity = 1; }
      btn("tag", t("d_set_label"), (e) => labelMenu([i.id], e.clientX, e.clientY, i.labels || []));
      if (/\.(docx|pptx|xlsx|hwpx|hwp|txt|md|csv|json)$/i.test(i.filename || "")) btn("doc", t("dl_viewer"), act("viewer"));
      btn("folder", t("dl_folder"), act("folder"));
      btn("more", t("more"), (e) => menu(e.clientX, e.clientY, [
        { icon: "external", label: t("dl_open"), fn: act("open") },
        { icon: "copy", label: t("d_copy_path"), fn: () => { act("copy_path")(); BRRR.flash(t("copied")); } },
        ...(i.state === "failed" && i.source === "web" ? [{ icon: "reload", label: t("dl_retry"), fn: act("retry") }] : []),
        "-",
        { icon: "x", label: t("d_remove"), fn: act("remove") },
        { icon: "trash", label: t("d_delete"), danger: true, fn: act("delete") },
      ]));
    }
    r.onclick = () => { if (i.state === "done") act("open")(); };
    r.addEventListener("dragstart", (e) => {
      const ids = sel.has(i.id) ? [...sel] : [i.id];
      e.dataTransfer.setData("text/brrr-dl", ids.join(","));
    });
    r.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      if (!sel.has(i.id)) { sel.clear(); sel.add(i.id); render(); }
      labelMenu([...sel], e.clientX, e.clientY, i.labels || []);
    });
    return r;
  }

  function labelMenu(ids, x, y, current) {
    const entries = labels.map((l) => ({
      dot: l.color, label: l.name, checked: ids.length === 1 && current.includes(l.name), keep: false,
      fn: () => {
        const has = ids.length === 1 && current.includes(l.name);
        BRRR.call("dl_bulk", { ids, action: has ? "label_remove" : "label_add", label: l.name });
      },
    }));
    entries.push("-", { icon: "plus", label: t("d_add_label"), fn: () => prompt2(t("d_add_label"), {}, (name, color) => {
      if (!labels.some((l) => l.name === name)) labels.push({ name, color });
      BRRR.call("dl_labels", { labels }).then(() => BRRR.call("dl_bulk", { ids, action: "label_add", label: name }));
    }) });
    menu(x, y, entries);
  }

  function renderBulk() {
    const b = $("bulk");
    if (!sel.size) { b.classList.add("hidden"); return; }
    b.classList.remove("hidden");
    b.innerHTML = `<b></b><span class="spacer"></span>`;
    b.querySelector("b").textContent = `${sel.size}${t("d_selected")}`;
    const btn = (icon, label, fn) => {
      const x = document.createElement("button");
      x.className = "btn sm";
      x.innerHTML = `${ic(icon, 14)}<span></span>`;
      x.querySelector("span").textContent = label;
      x.onclick = fn;
      b.append(x);
    };
    const ids = () => [...sel];
    btn("check", t("d_select_all"), () => { filtered().forEach((i) => sel.add(i.id)); render(); });
    btn("tag", t("d_set_label"), (e) => labelMenu(ids(), e.clientX, e.clientY + 20, []));
    btn("folderMove", t("d_organize"), (e) => menu(e.clientX, e.clientY + 20, [
      { icon: "grid", label: t("d_org_cat"), fn: async () => { const r = await BRRR.call("dl_bulk", { ids: ids(), action: "organize", label: "" }); BRRR.flash(`${r.moved}${t("d_moved")}`); } },
      { icon: "tag", label: t("d_org_label"), fn: async () => { const r = await BRRR.call("dl_bulk", { ids: ids(), action: "organize", label: "label" }); BRRR.flash(`${r.moved}${t("d_moved")}`); } },
    ]));
    btn("x", t("d_remove"), () => { BRRR.call("dl_bulk", { ids: ids(), action: "remove" }); sel.clear(); });
    btn("trash", t("d_delete"), () => { if (confirm(`${sel.size}${t("d_selected")} → ${t("d_delete")}?`)) { BRRR.call("dl_bulk", { ids: ids(), action: "delete" }); sel.clear(); } });
    const x = document.createElement("button");
    x.className = "icon-btn";
    x.style.color = "inherit";
    x.innerHTML = ic("x", 15);
    x.onclick = () => { sel.clear(); render(); };
    b.append(x);
  }

  function title() {
    if (view === "all") return t("d_title");
    if (view === "active") return t("d_active");
    if (view === "starred") return t("d_starred");
    if (view.startsWith("cat:")) return t("c_" + view.slice(4));
    if (view === "src:capture") return t("d_src_capture");
    if (view === "src:video") return t("d_src_video");
    return view.slice(6);
  }

  function render() {
    renderNav();
    $("title").textContent = title();
    const list = $("list");
    list.innerHTML = "";
    const v = filtered();
    if (!v.length) {
      list.innerHTML = `<div class="empty">${ic("download", 42)}<div></div></div>`;
      list.querySelector(".empty div").textContent = t("d_empty");
    } else {
      // group by day
      let last = "";
      let rows = null;
      v.slice(0, 600).forEach((i) => {
        const day = sort === "new" || sort === "old" ? new Date(i.started || 0).toDateString() : "";
        if (day !== last || !rows) {
          last = day;
          if (day) {
            const g = document.createElement("div");
            g.className = "grp-title";
            const d = new Date(i.started || 0), now = new Date();
            const y = new Date(now); y.setDate(now.getDate() - 1);
            g.textContent = d.toDateString() === now.toDateString() ? t("h_today") : d.toDateString() === y.toDateString() ? t("h_yesterday") : d.toLocaleDateString(BRRR.lang === "en" ? "en-US" : BRRR.lang === "ja" ? "ja-JP" : "ko-KR", { year: "numeric", month: "long", day: "numeric", weekday: "short" });
            list.append(g);
          }
          rows = document.createElement("div");
          rows.className = "rows";
          list.append(rows);
        }
        rows.append(rowEl(i));
      });
    }
    renderBulk();
  }

  function patchProgress(arr) {
    let needRender = false;
    arr.forEach((p) => {
      const i = items.find((x) => x.id === p.id);
      if (i) {
        if (i.state !== p.state) needRender = true;
        Object.assign(i, p);
      } else {
        items.push(p);
        needRender = true;
      }
      const r = document.querySelector(`.r[data-id="${p.id}"]`);
      if (r) {
        r.querySelector(".sub").textContent = sub(p);
        const bar = r.querySelector(".progress i");
        if (bar) {
          if (p.total > 0) {
            bar.parentElement.classList.remove("indet");
            bar.style.width = Math.min(100, (p.received / p.total) * 100) + "%";
          } else {
            bar.parentElement.classList.add("indet");
          }
        }
      } else {
        needRender = true;
      }
    });
    if (needRender) render();
  }

  async function load() {
    const d = await BRRR.call("get_downloads");
    items = d.items || [];
    labels = d.labels || [];
    if (sel.size) {
      const visibleIds = new Set(items.map(i => i.id));
      for (const id of sel) {
        if (!visibleIds.has(id)) sel.delete(id);
      }
    }
    render();
  }

  // ------------------------------------------------------------ toolbar
  const sortSel = $("sort");
  [["new", "d_sort_new"], ["old", "d_sort_old"], ["name", "d_sort_name"], ["size", "d_sort_size"]].forEach(([v, k]) => {
    const o = document.createElement("option");
    o.value = v;
    o.textContent = t(k);
    sortSel.append(o);
  });
  sortSel.onchange = () => { sort = sortSel.value; render(); };
  $("q").addEventListener("input", () => { q = $("q").value.trim(); render(); });
  $("clearhistory").innerHTML = `${ic("x", 15)}<span></span>`;
  $("clearhistory").querySelector("span").textContent = t("dl_clear_history");
  $("clearhistory").title = t("dl_clear_history_tip");
  $("clearhistory").onclick = async () => { const r = await BRRR.call("dl_clear_history"); BRRR.flash(`${r.removed}${t("d_removed")}`); };
  $("cleanup").innerHTML = `${ic("trashSweep", 15)}<span></span>`;
  $("cleanup").querySelector("span").textContent = t("d_cleanup");
  $("cleanup").onclick = async () => { const r = await BRRR.call("dl_cleanup"); BRRR.flash(`${r.removed}${t("d_removed")}`); };
  $("openfolder").innerHTML = `${ic("folder", 15)}<span></span>`;
  $("openfolder").querySelector("span").textContent = t("dl_folder");
  $("openfolder").onclick = () => BRRR.send("show_in_folder", { path: downloadDir });

  let loading = false, reloadQueued = false;
  async function reloadSoon() {
    if (loading) { reloadQueued = true; return; }
    loading = true;
    try { await load(); } finally {
      loading = false;
      if (reloadQueued) { reloadQueued = false; reloadSoon(); }
    }
  }
  BRRR.on("downloads_changed", reloadSoon);
  BRRR.on("dl_progress", patchProgress);
  BRRR.on("settings", (s) => { BRRR.applySettings(s); document.title = t("d_title"); render(); });
  BRRR.call("get_state").then((st) => {
    BRRR.applySettings(st.settings);
    downloadDir = st.downloadDir;
    document.title = t("d_title");
    sortSel.querySelectorAll("option").forEach((o, i) => (o.textContent = t(["d_sort_new", "d_sort_old", "d_sort_name", "d_sort_size"][i])));
    load();
  });
})();
