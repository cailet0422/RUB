(function () {
  const { ic, t } = BRRR;
  const $ = (id) => document.getElementById(id);
  $("logo").innerHTML = ic("puzzle", 17);
  $("pcic").innerHTML = ic("folder", 18);
  document.querySelectorAll(".install-card h3 img").forEach((i) => (i.onerror = () => i.remove()));

  function status(id, res) {
    const el = $(id);
    if (!res) { el.className = "status"; el.textContent = t("ext_installing"); return; }
    if (res.ok) { el.className = "status ok"; el.textContent = `${t("ext_installed")}: ${res.name || ""}`; }
    else if (res.error !== "cancel") { el.className = "status err"; el.textContent = `${t("ext_failed")}: ${res.error === "already" ? t("ext_already") : res.error || ""}`; }
    else el.textContent = "";
  }

  async function install(source, value, st) {
    if (!value) return;
    status(st, null);
    const res = await BRRR.call("ext_install", { source, value });
    status(st, res);
  }
  $("cws-go").onclick = () => install("chrome", $("cws").value.trim(), "cws-st");
  $("amo-go").onclick = () => install("firefox", $("amo").value.trim(), "amo-st");
  $("cws").addEventListener("keydown", (e) => { if (e.key === "Enter") $("cws-go").click(); });
  $("amo").addEventListener("keydown", (e) => { if (e.key === "Enter") $("amo-go").click(); });
  $("pick-file").onclick = async () => { status("loc-st", null); status("loc-st", await BRRR.call("ext_pick", { folder: false })); };
  $("pick-folder").onclick = async () => { status("loc-st", null); status("loc-st", await BRRR.call("ext_pick", { folder: true })); };

  function render(list) {
    const box = $("list");
    box.innerHTML = "";
    $("count").textContent = String(list.length);
    if (!list.length) {
      box.innerHTML = `<div class="empty" style="grid-column:1/-1">${ic("puzzle", 40)}<div></div></div>`;
      box.querySelector(".empty div").textContent = t("ext_empty");
      return;
    }
    list.forEach((e) => {
      const c = document.createElement("div");
      c.className = "ext-card" + (e.enabled === false ? " off" : "");
      c.innerHTML = `<div class="top"><div class="eico"></div><div style="flex:1;min-width:0"><div class="nm"></div><div class="row" style="gap:6px;margin-top:3px"></div><div class="ds"></div></div><label class="switch"><input type="checkbox"><span></span></label></div><div class="bottom"></div>`;
      const ico = c.querySelector(".eico");
      if (e.icon && e.dir) {
        const img = document.createElement("img");
        img.src = `/api/ext-icon?dir=${encodeURIComponent(e.dir)}&file=${encodeURIComponent(e.icon)}`;
        img.onerror = () => { ico.innerHTML = ic("puzzle", 22); };
        ico.append(img);
      } else ico.innerHTML = ic("puzzle", 22);
      c.querySelector(".nm").textContent = e.name || e.id;
      const meta = c.querySelector(".row");
      const badge = (txt, cls) => { const b = document.createElement("span"); b.className = "badge " + (cls || ""); b.textContent = txt; meta.append(b); };
      if (e.version) badge("v" + e.version);
      badge(e.source === "chrome" ? "Chrome" : e.source === "firefox" ? (e.converted ? t("e_converted") : "Firefox") : t("e_local_src"), e.source === "firefox" ? "accent" : "");
      c.querySelector(".ds").textContent = e.description || e.id;
      const sw = c.querySelector("input");
      sw.checked = e.enabled !== false;
      sw.onchange = async () => { await BRRR.call("ext_toggle", { id: e.id, on: sw.checked }); };
      const bottom = c.querySelector(".bottom");
      const btn = (icon, label, fn, cls) => {
        const b = document.createElement("button");
        b.className = "btn sm " + (cls || "");
        b.innerHTML = `${ic(icon, 14)}<span></span>`;
        b.querySelector("span").textContent = label;
        b.onclick = fn;
        bottom.append(b);
      };
      if (e.options) btn("settings", t("e_options"), () => BRRR.send("ext_options", { id: e.id }));
      btn("pin", t(e.pinned ? "ext_unpin" : "ext_pin"), () => BRRR.send("ext_pin", { id: e.id }));
      const sp = document.createElement("span");
      sp.className = "spacer";
      bottom.append(sp);
      btn("trash", t("remove"), async () => { if (confirm(`${e.name}: ${t("e_remove_confirm")}`)) await BRRR.call("ext_remove", { id: e.id }); }, "danger");
      box.append(c);
    });
  }

  BRRR.on("extensions", render);
  BRRR.on("settings", (s) => { BRRR.applySettings(s); document.title = t("e_title"); });
  BRRR.call("get_state").then((st) => {
    BRRR.applySettings(st.settings);
    document.title = t("e_title");
    if (st.extensions === false) {
      // Extensions are disabled in private profiles.
      const n = document.createElement("div");
      n.className = "muted";
      n.style.cssText = "margin:12px 0 4px;padding:12px 14px;border-radius:10px;background:var(--surface-2,rgba(127,127,127,.12))";
      n.textContent = t("linux_unsupported_ext");
      document.querySelector(".topbar").after(n);
    }
    return BRRR.call("get_extensions");
  }).then(render);
})();
