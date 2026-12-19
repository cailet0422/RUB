(function () {
  const { ic, t } = BRRR;
  const $ = (id) => document.getElementById(id);
  let data = { items: [], never: [] }, q = "", filter = "all";
  const revealed = new Map();

  $("logo").innerHTML = ic("key", 17);
  $("sic").innerHTML = ic("search", 15);

  const btnLabel = (id, icon, key) => { $(id).innerHTML = `${ic(icon, 15)}<span></span>`; $(id).querySelector("span").textContent = t(key); };

  function genPassword() {
    const sets = ["abcdefghijkmnopqrstuvwxyz", "ABCDEFGHJKLMNPQRSTUVWXYZ", "23456789", "!@#$%^&*-_=+?"];
    const all = sets.join("");
    const rnd = new Uint32Array(20);
    crypto.getRandomValues(rnd);
    let out = sets.map((s, i) => s[rnd[i] % s.length]);
    for (let i = 4; i < 18; i++) out.push(all[rnd[i] % all.length]);
    for (let i = out.length - 1; i > 0; i--) { const j = rnd[i % 20] % (i + 1); [out[i], out[j]] = [out[j], out[i]]; }
    return out.join("");
  }

  function dialog(title, item) {
    const back = document.createElement("div");
    back.className = "modal-back";
    back.innerHTML = `<div class="modal" style="width:min(480px,calc(100vw - 40px))"><header></header><div class="body" style="display:flex;flex-direction:column;gap:12px"></div><footer><span class="status" style="margin-right:auto"></span><button class="btn" data-a="c"></button><button class="btn primary" data-a="s"></button></footer></div>`;
    back.querySelector("header").textContent = title;
    const body = back.querySelector(".body");
    const field = (label, value, type) => {
      const l = document.createElement("label");
      l.style.cssText = "display:flex;flex-direction:column;gap:5px;font-size:12px;color:var(--text-2)";
      l.innerHTML = `<span></span><div class="row"><input class="input" style="flex:1"></div>`;
      l.querySelector("span").textContent = label;
      const i = l.querySelector("input");
      i.value = value || "";
      if (type) i.type = type;
      body.append(l);
      return i;
    };
    const url = field(t("url"), item ? item.origin : "https://");
    const user = field(t("pw_username"), item ? item.username : "");
    const pass = field(t("pw_password"), "", "password");
    if (item) pass.placeholder = t("pw_keep");
    const prow = pass.parentElement;
    const eye = document.createElement("button");
    eye.className = "icon-btn";
    eye.innerHTML = ic("eye", 15);
    eye.onclick = () => { pass.type = pass.type === "password" ? "text" : "password"; eye.innerHTML = ic(pass.type === "password" ? "eye" : "eyeOff", 15); };
    const gen = document.createElement("button");
    gen.className = "btn sm";
    gen.innerHTML = `${ic("wand", 14)}<span></span>`;
    gen.querySelector("span").textContent = t("pw_generate");
    gen.onclick = () => { pass.value = genPassword(); pass.type = "text"; eye.innerHTML = ic("eyeOff", 15); };
    prow.append(eye, gen);
    const note = field(t("pw_note"), item ? item.note : "");
    const [c, s] = back.querySelectorAll("footer .btn");
    c.textContent = t("cancel");
    s.textContent = t("save");
    const close = () => back.remove();
    c.onclick = close;
    s.onclick = async () => {
      const st = back.querySelector(".status");
      if (!item && !pass.value) { pass.focus(); return; }
      const res = item
        ? await BRRR.call("pw_update", { id: item.id, url: url.value.trim(), username: user.value.trim(), password: pass.value, note: note.value })
        : await BRRR.call("pw_add", { url: url.value.trim(), username: user.value.trim(), password: pass.value, note: note.value });
      if (res && res.ok) close();
      else { st.className = "status err"; st.textContent = t("pw_bad_url"); }
    };
    back.addEventListener("mousedown", (e) => { if (e.target === back) close(); });
    document.body.append(back);
    setTimeout(() => (item ? user : url).focus(), 20);
  }

  function stats() {
    const box = $("stats");
    const weak = data.items.filter((i) => i.weak).length;
    const reused = data.items.filter((i) => i.reused).length;
    box.innerHTML = "";
    const card = (key, n, icon, f, warn) => {
      const c = document.createElement("button");
      c.className = "pw-stat" + (filter === f ? " on" : "") + (warn && n ? " warn" : "");
      c.innerHTML = `${ic(icon, 18)}<div><b></b><span></span></div>`;
      c.querySelector("b").textContent = String(n);
      c.querySelector("span").textContent = t(key);
      c.onclick = () => { filter = filter === f ? "all" : f; render(); };
      box.append(c);
    };
    card("pw_total", data.items.length, "key", "all");
    card("pw_weak", weak, "shield", "weak", true);
    card("pw_reused", reused, "copy", "reused", true);
    const hello = document.createElement("div");
    hello.className = "pw-hello";
    hello.innerHTML = `${ic(data.hello ? "shield" : "info", 16)}<span></span>`;
    hello.querySelector("span").textContent = t(data.hello ? "pw_hello_on" : "pw_hello_off");
    box.append(hello);
  }

  function options() {
    const box = $("opts");
    box.innerHTML = "";
    const offer = document.createElement("div");
    offer.className = "set-row";
    offer.innerHTML = `<div class="lbl"><b></b></div><div class="ctl"><label class="switch"><input type="checkbox"><span></span></label></div>`;
    offer.querySelector("b").textContent = t("pw_offer");
    const checkbox = offer.querySelector("input");
    checkbox.setAttribute("aria-label", t("pw_offer"));
    checkbox.checked = !!data.offer;
    checkbox.onchange = () => BRRR.send("set_settings", { patch: { pw_offer_save: checkbox.checked } });
    // The stable channel's autofill preference must survive a round trip.
    // Servo only releases a password after an explicit account selection.
    const usage = document.createElement("div");
    usage.className = "set-row";
    usage.innerHTML = `<div class="lbl"><b></b><small></small></div>`;
    usage.querySelector("b").textContent = t("pw_manual_fill");
    usage.querySelector("small").textContent = t("pw_manual_hint");
    box.append(offer, usage);
  }

  function row(it) {
    const r = document.createElement("div");
    r.className = "r";
    r.innerHTML = `<div class="ico"></div><div class="main"><div class="ttl"></div><div class="sub"></div></div><div class="pw-dots"></div><div class="acts"></div>`;
    const img = document.createElement("img");
    img.src = `/api/favicon?domain=${encodeURIComponent(it.host)}`;
    img.onerror = () => { r.querySelector(".ico").innerHTML = ic("globe", 17); };
    r.querySelector(".ico").append(img);
    r.querySelector(".ttl").textContent = it.username || t("pw_no_username");
    const sub = r.querySelector(".sub");
    sub.textContent = it.host;
    const badge = (k, cls) => { const b = document.createElement("span"); b.className = "badge " + cls; b.textContent = t(k); sub.append(b); };
    if (it.weak) badge("pw_weak_b", "warnb");
    if (it.reused) badge("pw_reused_b", "warnb");
    if (it.note) { const n = document.createElement("span"); n.textContent = "· " + it.note; sub.append(n); }
    const dots = r.querySelector(".pw-dots");
    dots.textContent = revealed.has(it.id) ? revealed.get(it.id) : "•".repeat(Math.min(12, Math.max(8, it.len || 10)));
    if (revealed.has(it.id)) dots.classList.add("shown");
    const acts = r.querySelector(".acts");
    const btn = (icon, tip, fn, cls) => {
      const b = document.createElement("button");
      b.className = "icon-btn " + (cls || "");
      b.innerHTML = ic(icon, 15);
      b.title = t(tip);
      b.onclick = (e) => { e.stopPropagation(); fn(b); };
      acts.append(b);
    };
    btn(revealed.has(it.id) ? "eyeOff" : "eye", revealed.has(it.id) ? "pw_hide" : "pw_show", async () => {
      if (revealed.has(it.id)) { revealed.delete(it.id); render(); return; }
      const res = await BRRR.call("pw_reveal", { id: it.id });
      if (res && res.ok) { revealed.set(it.id, res.password); render(); setTimeout(() => { revealed.delete(it.id); render(); }, 30000); }
      else BRRR.flash(t("pw_verify_fail"));
    });
    btn("copy", "pw_copy_user", async () => { await BRRR.call("pw_copy", { id: it.id, field: "user" }); BRRR.flash(t("copied")); });
    btn("key", "pw_copy_pass", async () => {
      const res = await BRRR.call("pw_copy", { id: it.id, field: "pass" });
      BRRR.flash(res && res.ok ? t("pw_copied") : t("pw_verify_fail"));
    });
    btn("external", "open", () => BRRR.send("open_url", { url: it.origin, newtab: true }));
    btn("edit", "edit", () => dialog(t("pw_edit"), it));
    btn("trash", "remove", async () => { if (confirm(`${it.host} · ${it.username}: ${t("b_delete_confirm")}`)) await BRRR.call("pw_delete", { id: it.id }); }, "danger");
    return r;
  }

  function render() {
    stats();
    const list = $("list");
    list.innerHTML = "";
    let items = data.items.slice();
    if (filter === "weak") items = items.filter((i) => i.weak);
    if (filter === "reused") items = items.filter((i) => i.reused);
    if (q) { const ql = q.toLowerCase(); items = items.filter((i) => i.host.toLowerCase().includes(ql) || i.username.toLowerCase().includes(ql) || (i.note || "").toLowerCase().includes(ql)); }
    items.sort((a, b) => a.host.localeCompare(b.host) || a.username.localeCompare(b.username));
    if (!items.length) {
      list.innerHTML = `<div class="empty">${ic("key", 42)}<div></div></div>`;
      list.querySelector(".empty div").textContent = t(data.items.length ? "d_empty" : "pw_empty");
    } else {
      const rows = document.createElement("div");
      rows.className = "rows";
      items.forEach((i) => rows.append(row(i)));
      list.append(rows);
    }
    const nb = $("neverbox");
    nb.innerHTML = "";
    if (data.never.length) {
      const h = document.createElement("h2");
      h.textContent = t("pw_never_list");
      nb.append(h);
      const rows = document.createElement("div");
      rows.className = "rows";
      data.never.forEach((o) => {
        const r = document.createElement("div");
        r.className = "r";
        r.innerHTML = `<div class="ico">${ic("x", 16)}</div><div class="main"><div class="ttl"></div></div><div class="acts" style="opacity:1"><button class="btn sm"></button></div>`;
        r.querySelector(".ttl").textContent = o;
        const b = r.querySelector("button");
        b.textContent = t("remove");
        b.onclick = () => BRRR.call("pw_never_remove", { origin: o });
        rows.append(r);
      });
      nb.append(rows);
    }
  }

  async function load() {
    data = await BRRR.call("get_passwords");
    options();
    render();
  }

  btnLabel("add", "plus", "pw_add");
  btnLabel("import", "upload", "pw_import");
  btnLabel("export", "download", "pw_export");
  $("add").onclick = () => dialog(t("pw_add"), null);
  $("import").onclick = async () => {
    const r = await BRRR.call("pw_import");
    if (r && r.ok) BRRR.flash(`${r.count}${t("pw_imported")}`);
    else if (r && r.error !== "cancel") BRRR.flash(t("pw_import_fail"));
  };
  $("export").onclick = async () => {
    if (!confirm(t("pw_export_warn"))) return;
    const r = await BRRR.call("pw_export");
    if (r && r.ok) BRRR.flash(t("pw_exported"));
    else if (r && r.error === "verify") BRRR.flash(t("pw_verify_fail"));
  };
  $("q").addEventListener("input", () => { q = $("q").value.trim(); render(); });
  BRRR.on("passwords_changed", load);
  BRRR.on("settings", (s) => { BRRR.applySettings(s); document.title = t("pw_manager"); load(); });
  BRRR.call("get_state").then((st) => { BRRR.applySettings(st.settings); document.title = t("pw_manager"); load(); });
})();
