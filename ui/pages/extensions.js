(function () {
  const { ic, t } = BRRR;
  const lang = (ko, en, ja) => BRRR.lang === "en" ? en : BRRR.lang === "ja" ? ja : ko;
  let previous = [], privateMode = true;
  const $ = (id) => document.getElementById(id);
  $("logo").innerHTML = ic("puzzle", 17);
  $("pcic").innerHTML = ic("folder", 18);
  document.querySelectorAll(".install-card h3 img").forEach((i) => (i.onerror = () => i.remove()));

  function status(id, res) {
    const el = $(id);
    if (!res) { el.className = "status"; el.textContent = t("ext_installing"); return; }
    if (res.ok) { el.className = "status ok"; el.textContent = `${t("ext_installed")}: ${res.name || ""}`; }
    else if (res.error !== "cancel") {
      el.className = "status err";
      el.textContent = res.error === "already" ? t("ext_already")
        : res.error === "unsupported" ? lang("지원되는 확장 화면이나 사이트 규칙이 없습니다.",
          "No supported extension pages or site rules.", "対応する拡張機能の画面またはサイト設定がありません。")
        : [t("ext_failed"), res.error].filter(Boolean).join(" · ");
    }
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
    if (privateMode || !Array.isArray(list)) return;
    previous = list;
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
      const features = e.features || {};
      const sw = c.querySelector("input");
      sw.setAttribute("aria-label", e.name || e.id);
      sw.checked = e.enabled !== false;
      sw.disabled = !e.installed_ok || !features.supported;
      sw.onchange = async () => {
        sw.disabled = true;
        const result = await BRRR.call("ext_toggle", { id: e.id, on: sw.checked });
        if (!result?.ok) sw.checked = !!e.enabled;
        sw.disabled = false;
      };
      if (sw.disabled) badge(lang("사용 불가", "Unavailable", "利用不可"), "warnb");
      else if (features.limited) badge(lang("일부 지원", "Partial support", "一部対応"), "warnb");
      const bottom = c.querySelector(".bottom");
      const capabilities = [];
      if (features.popup) capabilities.push(lang("팝업", "Popup", "ポップアップ"));
      if (features.newtab) capabilities.push(t("new_tab"));
      if (features.storage) capabilities.push(lang("로컬 저장소", "Local storage", "ローカルストレージ"));
      const info = document.createElement("div");
      info.className = "ext-access";
      if (capabilities.length) info.textContent = capabilities.join(" · ");
      if (features.sites?.length) {
        const label = document.createElement("strong");
        label.textContent = lang("읽고 변경할 수 있는 사이트", "Read and change pages on", "読み取りと変更が可能なサイト");
        info.append(label);
        for (const site of features.sites) {
          const code = document.createElement("code");
          code.textContent = site;
          info.append(code);
        }
      }
      if (info.childNodes.length) c.insertBefore(info, bottom);
      const btn = (icon, label, fn, cls) => {
        const b = document.createElement("button");
        b.className = "btn sm " + (cls || "");
        b.innerHTML = `${ic(icon, 14)}<span></span>`;
        b.querySelector("span").textContent = label;
        b.onclick = fn;
        bottom.append(b);
      };
      if (e.enabled && features.options) btn("settings", t("e_options"), () => BRRR.send("ext_options", { id: e.id }));
      if (e.pinned || (e.enabled && (features.options || features.popup))) btn("pin", t(e.pinned ? "ext_unpin" : "ext_pin"), () => BRRR.send("ext_pin", { id: e.id }));
      const sp = document.createElement("span");
      sp.className = "spacer";
      bottom.append(sp);
      btn("trash", t("remove"), async () => { if (confirm(`${e.name}: ${t("e_remove_confirm")}`)) await BRRR.call("ext_remove", { id: e.id }); }, "danger");
      box.append(c);
    });
  }

  BRRR.on("extensions", render);
  function configure(settings) {
    BRRR.applySettings(settings);
    document.title = t("e_title");
    render(previous);
  }
  BRRR.on("settings", configure);
  BRRR.call("get_state").then(st => {
    privateMode = st.extensions !== true;
    configure(st.settings);
    if (privateMode) {
      $("private").classList.remove("hidden");
      document.querySelector(".section").classList.add("hidden");
      document.querySelector("[data-i18n=e_note]").classList.add("hidden");
      document.querySelector("[data-i18n=e_sub]").classList.add("hidden");
      return;
    }
    document.querySelector(".install-grid").classList.remove("hidden");
    BRRR.call("get_extensions").then(render);
  });
})();
