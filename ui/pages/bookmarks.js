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
      nv.dataset.id = String(n.id);
      nv.style.setProperty("--d", d);
      if (n.id > 2) nv.draggable = true;
      nv.innerHTML = `<span class="tw">${kids.length ? ic(open.has(n.id) ? "chevD" : "chevR", 12) : ""}</span><span style="color:#e0a43a;display:flex">${ic("folder", 16)}</span><span class="ellipsis"></span><span class="cnt"></span>`;
      nv.querySelector(".ellipsis").textContent = folderName(n);
      nv.querySelector(".cnt").textContent = (n.children || []).length || "";
      nv.onclick = (e) => {
        if (e.target.closest(".tw") && kids.length) { open.has(n.id) ? open.delete(n.id) : open.add(n.id); renderTree(); return; }
        cur = n.id; q = ""; $("q").value = ""; open.add(n.id); render();
      };
      if (n.id > 2) {
        nv.addEventListener("dragstart", (e) => {
          e.dataTransfer.effectAllowed = "move";
          e.dataTransfer.setData("text/brrr-bm", String(n.id));
          e.dataTransfer.setData("text/plain", n.title || "");
          nv.classList.add("dragging");
          BRRR.send("bm_drag_start", { id: n.id });
        });
        nv.addEventListener("dragend", () => {
          nv.classList.remove("dragging");
          BRRR.send("bm_drag_end");
        });
      }
      nv.addEventListener("dragover", (e) => {
        if (e.dataTransfer.types.includes("text/brrr-bm") || BRRR.hasDropUrl(e.dataTransfer)) {
          e.preventDefault();
          e.dataTransfer.dropEffect = e.dataTransfer.types.includes("text/brrr-bm") ? "move" : "copy";
          nv.classList.add("drop");
        }
      });
      nv.addEventListener("dragleave", (e) => {
        if (!e.relatedTarget || !nv.contains(e.relatedTarget)) nv.classList.remove("drop");
      });
      nv.addEventListener("drop", async (e) => {
        e.preventDefault();
        e.stopPropagation();
        nv.classList.remove("drop");
        if (e.dataTransfer.types.includes("text/brrr-bm")) {
          const id = +e.dataTransfer.getData("text/brrr-bm");
          if (id && id !== n.id) await BRRR.call("bm_move", { id, parent: n.id, index: 100000 });
        } else {
          const bm = BRRR.extractDropBookmark(e.dataTransfer);
          if (bm) await BRRR.call("bm_add", { kind: "url", parent: n.id, title: bm.title, url: bm.url });
        }
      });
      nv.addEventListener("contextmenu", (e) => {
        e.preventDefault();
        if (n.id <= 2) return;
        const items = [];
        if (!(tree.bar.children || []).some((c) => c.id === n.id)) {
          items.push({ icon: "bookmark", label: t("b_move_to_bar"), fn: () => BRRR.call("bm_move", { id: n.id, parent: 1, index: 100000 }) });
        }
        items.push(
          { icon: "edit", label: t("b_edit"), fn: () => editNode(n) },
          { icon: "trash", label: t("remove"), danger: true, fn: () => removeNode(n) },
        );
        menu(e.clientX, e.clientY, items);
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
      img.draggable = false;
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
    r.addEventListener("dragstart", (e) => {
      e.dataTransfer.effectAllowed = "copyMove";
      e.dataTransfer.setData("text/brrr-bm", String(n.id));
      if (!isF && n.url) {
        e.dataTransfer.setData("text/uri-list", n.url);
        e.dataTransfer.setData("text/plain", n.url);
      } else {
        e.dataTransfer.setData("text/plain", n.title || "");
      }
      BRRR.send("bm_drag_start", { id: n.id });
    });
    r.addEventListener("dragend", () => BRRR.send("bm_drag_end"));
    if (!q) {
      const dropIntoFolder = (e) => {
        if (!isF) return false;
        const rect = r.getBoundingClientRect();
        const rel = (e.clientY - rect.top) / Math.max(1, rect.height);
        return rel >= 0.25 && rel <= 0.75;
      };
      r.addEventListener("dragover", (e) => {
        if (e.dataTransfer.types.includes("text/brrr-bm") || BRRR.hasDropUrl(e.dataTransfer)) {
          e.preventDefault();
          const into = dropIntoFolder(e);
          r.classList.toggle("drop-folder", into);
          r.classList.toggle("drop-before", !into);
        }
      });
      r.addEventListener("dragleave", (e) => {
        if (!e.relatedTarget || !r.contains(e.relatedTarget)) r.classList.remove("drop-before", "drop-folder");
      });
      r.addEventListener("drop", async (e) => {
        e.preventDefault();
        e.stopPropagation();
        const into = dropIntoFolder(e);
        r.classList.remove("drop-before", "drop-folder");
        if (e.dataTransfer.types.includes("text/brrr-bm")) {
          const id = +e.dataTransfer.getData("text/brrr-bm");
          if (!id || id === n.id) return;
          if (into) await BRRR.call("bm_move", { id, parent: n.id, index: 100000 });
          else await BRRR.call("bm_move", { id, parent: cur, index: i });
        } else {
          const bm = BRRR.extractDropBookmark(e.dataTransfer);
          if (bm) {
            if (into) await BRRR.call("bm_add", { kind: "url", parent: n.id, title: bm.title, url: bm.url });
            else await BRRR.call("bm_add", { kind: "url", parent: cur, index: i, title: bm.title, url: bm.url });
          }
        }
      });
    }
    r.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      const items = [];
      if (!isF) items.push({ icon: "external", label: t("b_open_newtab"), fn: () => BRRR.send("open_url", { url: n.url, newtab: true }) });
      else items.push({ icon: "external", label: t("open_all"), fn: () => BRRR.send("bm_open_all", { id: n.id }) });
      if (cur !== 1) items.push({ icon: "bookmark", label: t("b_move_to_bar"), fn: () => BRRR.call("bm_move", { id: n.id, parent: 1, index: 100000 }) });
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
  function confirmImportDialog(info) {
    return new Promise((resolve) => {
      const back = document.createElement("div");
      back.className = "modal-back";
      back.innerHTML = `<div class="modal" style="width:min(460px,calc(100vw - 40px))"><header></header><div class="body" style="line-height:1.55;color:var(--text-2)"></div><footer><button class="btn" data-m="cancel"></button><button class="btn" data-m="append"></button><button class="btn primary" data-m="replace"></button></footer></div>`;
      back.querySelector("header").textContent = t("b_import_exists_title");
      back.querySelector(".body").textContent = t("b_import_exists_msg", { existing: info.existingTotal || info.existingBar || 0, count: info.count || 0 });
      back.querySelector('[data-m="cancel"]').textContent = t("cancel");
      back.querySelector('[data-m="append"]').textContent = t("b_import_append");
      back.querySelector('[data-m="replace"]').textContent = t("b_import_replace");
      const done = (mode) => { back.remove(); resolve(mode); };
      back.querySelectorAll("footer button").forEach((b) => (b.onclick = () => done(b.dataset.m)));
      back.addEventListener("mousedown", (e) => { if (e.target === back) done("cancel"); });
      document.addEventListener("keydown", function onKey(e) {
        if (!back.isConnected) { document.removeEventListener("keydown", onKey); return; }
        if (e.key === "Escape") { document.removeEventListener("keydown", onKey); done("cancel"); }
      });
      document.body.append(back);
    });
  }

  $("import").onclick = (e) => {
    const r = e.currentTarget.getBoundingClientRect();
    const imp = async (browser) => {
      let res = await BRRR.call("bm_import", { browser });
      if (res && res.confirm) {
        const mode = await confirmImportDialog(res);
        res = await BRRR.call("bm_import_apply", { mode });
      }
      if (res && res.ok) {
        cur = 1; q = ""; $("q").value = "";
        render();
        BRRR.flash(`${res.count}${t("b_imported")}`);
      } else if (!res || res.error !== "cancel") {
        BRRR.flash(t(res?.error === "save" ? "b_import_save_fail" : "b_import_fail"));
      }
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
