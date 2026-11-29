(function () {
  const { ic, t } = BRRR;
  const $ = (id) => document.getElementById(id);
  let tree = { bar: { id: 1, children: [] }, other: { id: 2, children: [] } };
  let cur = 1, q = "", open = new Set([1, 2]);

  $("logo").innerHTML = ic("bookmark", 16);
  $("sic").innerHTML = ic("search", 15);

  const roots = () => [tree.bar, tree.other];
  function find(id, n) {
    for (const r of n ? [n] : roots()) {
      if (r.id === id) return r;
      for (const c of r.children || []) { const f = find(id, c); if (f) return f; }
    }
    return null;
  }
  const folderName = (n) => (n.id === 1 ? t("b_bar") : n.id === 2 ? t("b_other") : n.title);

  function menu(x, y, items) {
    document.querySelectorAll(".dropmenu").forEach((m) => m.remove());
    const m = document.createElement("div");
    m.className = "dropmenu";
    items.forEach((it) => {
      if (it === "-") { const s = document.createElement("div"); s.className = "sep"; m.append(s); return; }
      const d = document.createElement("div");
      d.className = "mi" + (it.danger ? " danger" : "");
      d.innerHTML = `${ic(it.icon, 15)}<span></span>`;
      d.querySelector("span").textContent = it.label;
      d.onclick = () => { m.remove(); it.fn(); };
      m.append(d);
    });
    document.body.append(m);
    m.style.left = Math.min(x, innerWidth - m.offsetWidth - 8) + "px";
    m.style.top = Math.min(y, innerHeight - m.offsetHeight - 8) + "px";
    setTimeout(() => document.addEventListener("mousedown", function h(e) { if (!m.contains(e.target)) { m.remove(); document.removeEventListener("mousedown", h); } }), 0);
  }

  function dialog(title, fields, onOk) {
    const back = document.createElement("div");
    back.className = "modal-back";
    back.innerHTML = `<div class="modal" style="width:min(460px,calc(100vw - 40px))"><header></header><div class="body" style="display:flex;flex-direction:column;gap:12px"></div><footer><button class="btn"></button><button class="btn primary"></button></footer></div>`;
    back.querySelector("header").textContent = title;
    const body = back.querySelector(".body");
    const inputs = fields.map((f) => {
      const l = document.createElement("label");
      l.style.cssText = "display:flex;flex-direction:column;gap:5px;font-size:12px;color:var(--text-2)";
      l.innerHTML = `<span></span><input class="input">`;
      l.querySelector("span").textContent = f.label;
      const i = l.querySelector("input");
      i.value = f.value || "";
      body.append(l);
      return i;
    });
    const [c, o] = back.querySelectorAll("footer button");
    c.textContent = t("cancel");
    o.textContent = t("save");
    const close = () => back.remove();
    c.onclick = close;
    o.onclick = () => { onOk(inputs.map((i) => i.value.trim())); close(); };
    inputs.forEach((i) => i.addEventListener("keydown", (e) => { if (e.key === "Enter") o.click(); if (e.key === "Escape") close(); }));
    back.addEventListener("mousedown", (e) => { if (e.target === back) close(); });
    document.body.append(back);
    setTimeout(() => inputs[0].focus(), 20);
  }

  // ------------------------------------------------------------ tree
  function renderTree() {
    const el = $("tree");
    el.innerHTML = "";
    const walk = (n, d) => {
      const kids = (n.children || []).filter((c) => c.type === "folder");
      const nv = document.createElement("div");
      nv.className = "nv" + (n.id === cur && !q ? " on" : "");
      nv.style.setProperty("--d", d);
      nv.innerHTML = `<span class="tw">${kids.length ? ic(open.has(n.id) ? "chevD" : "chevR", 12) : ""}</span><span style="color:#e0a43a;display:flex">${ic("folder", 16)}</span><span class="ellipsis"></span><span class="cnt"></span>`;
      nv.querySelector(".ellipsis").textContent = folderName(n);
      nv.querySelector(".cnt").textContent = (n.children || []).length || "";
      nv.onclick = (e) => {
        if (e.target.closest(".tw") && kids.length) { open.has(n.id) ? open.delete(n.id) : open.add(n.id); renderTree(); return; }
        cur = n.id; q = ""; $("q").value = ""; open.add(n.id); render();
      };
      nv.addEventListener("dragover", (e) => {
        if (e.dataTransfer.types.includes("text/brrr-bm") || BRRR.hasDropUrl(e.dataTransfer)) {
          e.preventDefault();
          nv.classList.add("drop");
        }
      });
      nv.addEventListener("dragleave", () => nv.classList.remove("drop"));
      nv.addEventListener("drop", async (e) => {
        e.preventDefault();
        nv.classList.remove("drop");
        if (e.dataTransfer.types.includes("text/brrr-bm")) {
          const id = +e.dataTransfer.getData("text/brrr-bm");
          await BRRR.call("bm_move", { id, parent: n.id, index: 100000 });
        } else {
          const bm = BRRR.extractDropBookmark(e.dataTransfer);
          if (bm) await BRRR.call("bm_add", { kind: "url", parent: n.id, title: bm.title, url: bm.url });
        }
      });
      nv.addEventListener("contextmenu", (e) => {
        e.preventDefault();
        if (n.id <= 2) return;
        menu(e.clientX, e.clientY, [
          { icon: "edit", label: t("b_edit"), fn: () => editNode(n) },
          { icon: "trash", label: t("remove"), danger: true, fn: () => removeNode(n) },
        ]);
      });
      el.append(nv);
      if (open.has(n.id)) kids.forEach((k) => walk(k, d + 1));
    };
    roots().forEach((r) => walk(r, 0));
  }

  // ------------------------------------------------------------ list
  function allUrls(n, out = [], path = []) {
    (n.children || []).forEach((c) => {
      if (c.type === "url") out.push(c);
      else allUrls(c, out, path.concat(c.title));
    });
    return out;
  }

  function renderList() {
    const list = $("list");
    list.innerHTML = "";
    let items;
    if (q) {
      const ql = q.toLowerCase();
      items = roots().flatMap((r) => allUrls(r)).filter((n) => (n.title || "").toLowerCase().includes(ql) || (n.url || "").toLowerCase().includes(ql));
      $("title").textContent = `${t("search")}: ${q}`;
    } else {
      const f = find(cur) || tree.bar;
      items = f.children || [];
      $("title").textContent = folderName(f);
    }
    if (!items.length) {
      list.innerHTML = `<div class="empty">${ic("bookmark", 40)}<div></div></div>`;
      list.querySelector(".empty div").textContent = t("b_empty");
      return;
    }
    const rows = document.createElement("div");
    rows.className = "rows";
    items.forEach((n, i) => rows.append(rowEl(n, i)));
    list.append(rows);
  }

  function rowEl(n, i) {
    const r = document.createElement("div");
    r.className = "r";
    r.draggable = true;
    const isF = n.type === "folder";
    r.innerHTML = `<div class="ico${isF ? " folder" : ""}">${isF ? ic("folder", 18) : ""}</div><div class="main"><div class="ttl"></div><div class="sub"></div></div><div class="acts"></div>`;
    if (!isF) {
      const img = document.createElement("img");
      img.src = BRRR.favicon(n.url);
      img.onerror = () => { r.querySelector(".ico").innerHTML = ic("globe", 17); };
      r.querySelector(".ico").append(img);
    }
    r.querySelector(".ttl").textContent = n.title || n.url;
    r.querySelector(".sub").textContent = isF ? `${(n.children || []).length}` : n.url;
    const acts = r.querySelector(".acts");
    const btn = (icon, tip, fn, danger) => {
      const b = document.createElement("button");
      b.className = "icon-btn" + (danger ? " danger" : "");
      b.innerHTML = ic(icon, 15);
      b.title = tip;
      b.onclick = (e) => { e.stopPropagation(); fn(); };
      acts.append(b);
    };
    if (!isF) btn("external", t("b_open_newtab"), () => BRRR.send("open_url", { url: n.url, newtab: true }));
    btn("edit", t("b_edit"), () => editNode(n));
    btn("trash", t("remove"), () => removeNode(n), true);
    r.onclick = (e) => {
      if (isF) { cur = n.id; open.add(n.id); q = ""; $("q").value = ""; render(); }
      else BRRR.send("open_url", { url: n.url, newtab: true, background: e.ctrlKey });
    };
    r.addEventListener("auxclick", (e) => { if (e.button === 1 && !isF) BRRR.send("open_url", { url: n.url, newtab: true, background: true }); });
    r.addEventListener("dragstart", (e) => e.dataTransfer.setData("text/brrr-bm", String(n.id)));
    if (!q) {
      r.addEventListener("dragover", (e) => {
        if (e.dataTransfer.types.includes("text/brrr-bm") || BRRR.hasDropUrl(e.dataTransfer)) {
          e.preventDefault();
          r.classList.add("drop-before");
        }
      });
      r.addEventListener("dragleave", () => r.classList.remove("drop-before"));
      r.addEventListener("drop", async (e) => {
        e.preventDefault();
        e.stopPropagation();
        r.classList.remove("drop-before");
        if (e.dataTransfer.types.includes("text/brrr-bm")) {
          const id = +e.dataTransfer.getData("text/brrr-bm");
          if (id === n.id) return;
          await BRRR.call("bm_move", { id, parent: cur, index: i });
        } else {
          const bm = BRRR.extractDropBookmark(e.dataTransfer);
          if (bm) await BRRR.call("bm_add", { kind: "url", parent: cur, index: i, title: bm.title, url: bm.url });
        }
      });
    }
    r.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      const items = [];
      if (!isF) items.push({ icon: "external", label: t("b_open_newtab"), fn: () => BRRR.send("open_url", { url: n.url, newtab: true }) });
      else items.push({ icon: "external", label: t("open_all"), fn: () => BRRR.send("bm_open_all", { id: n.id }) });
      items.push({ icon: "edit", label: t("b_edit"), fn: () => editNode(n) }, "-", { icon: "trash", label: t("remove"), danger: true, fn: () => removeNode(n) });
      menu(e.clientX, e.clientY, items);
    });
    return r;
  }

  function editNode(n) {
    const fields = n.type === "folder" ? [{ label: t("b_folder_name"), value: n.title }] : [{ label: t("name"), value: n.title }, { label: t("url"), value: n.url }];
    dialog(t("b_edit"), fields, ([title, url]) => BRRR.call("bm_update", n.type === "folder" ? { id: n.id, title } : { id: n.id, title, url }));
  }
  function removeNode(n) {
    if (n.type === "folder" && (n.children || []).length && !confirm(`${n.title}: ${t("b_delete_confirm")}`)) return;
    BRRR.call("bm_remove", { id: n.id });
  }

  function render() {
    renderTree();
    renderList();
  }

  $("newfolder").innerHTML = `${ic("folder", 15)}<span></span>`;
  $("newfolder").querySelector("span").textContent = t("b_new_folder");
  $("add").innerHTML = `${ic("plus", 15)}<span></span>`;
  $("add").querySelector("span").textContent = t("b_add");
  $("export").innerHTML = `${ic("download", 15)}<span></span>`;
  $("export").querySelector("span").textContent = t("b_export");
  $("import").innerHTML = `${ic("upload", 15)}<span></span>`;
  $("import").querySelector("span").textContent = t("b_import");

  $("newfolder").onclick = () => dialog(t("b_new_folder"), [{ label: t("b_folder_name"), value: "" }], ([title]) => { if (title) BRRR.call("bm_add", { parent: cur, kind: "folder", title }); });
  $("add").onclick = () => dialog(t("b_add"), [{ label: t("name") }, { label: t("url"), value: "https://" }], ([title, url]) => { if (url) BRRR.call("bm_add", { parent: cur, kind: "url", title: title || url, url }); });
  $("export").onclick = async () => {
    const res = await BRRR.call("bm_export");
    if (res && res.ok) BRRR.flash(t("b_exported"));
    else if (!res || res.error !== "cancel") BRRR.flash(t("b_export_fail"));
  };
  $("import").onclick = (e) => {
    const r = e.currentTarget.getBoundingClientRect();
    const imp = async (browser) => {
      const res = await BRRR.call("bm_import", { browser });
      if (res && res.ok) BRRR.flash(`${res.count}${t("b_imported")}`);
      else if (!res || res.error !== "cancel") BRRR.flash(t(res?.error === "save" ? "b_import_save_fail" : "b_import_fail"));
    };
    menu(r.left, r.bottom + 6, [
      { icon: "download", label: t("b_import_whale"), fn: () => imp("whale") },
      { icon: "download", label: t("b_import_chrome"), fn: () => imp("chrome") },
      { icon: "download", label: t("b_import_edge"), fn: () => imp("edge") },
      "-",
      { icon: "file", label: t("b_import_file"), fn: () => imp("file") },
    ]);
  };
  $("q").addEventListener("input", () => { q = $("q").value.trim(); render(); });
  $("list").addEventListener("dragover", (e) => {
    if (q || !BRRR.hasDropUrl(e.dataTransfer) || e.dataTransfer.types.includes("text/brrr-bm")) return;
    e.preventDefault();
  });
  $("list").addEventListener("drop", async (e) => {
    if (q || !BRRR.hasDropUrl(e.dataTransfer) || e.dataTransfer.types.includes("text/brrr-bm")) return;
    e.preventDefault();
    const bm = BRRR.extractDropBookmark(e.dataTransfer);
    if (bm) await BRRR.call("bm_add", { kind: "url", parent: cur, title: bm.title, url: bm.url });
  });

  BRRR.on("bookmarks", (b) => { tree = b; if (!find(cur)) cur = 1; render(); });
  BRRR.on("settings", () => { document.title = t("b_title"); render(); });
  BRRR.call("get_state").then((st) => {
    BRRR.applySettings(st.settings);
    document.title = t("b_title");
    return BRRR.call("get_bookmarks");
  }).then((b) => { tree = b; render(); });
})();
