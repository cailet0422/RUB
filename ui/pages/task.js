(function () {
  const { ic, t, esc } = BRRR;
  const $ = (id) => document.getElementById(id);
  $("logo").innerHTML = ic("activity", 17);

  const MB = (b) => (b == null ? "—" : b >= 1024 ** 3 ? (b / 1024 ** 3).toFixed(2) + " GB" : Math.round(b / 1024 ** 2) + " MB");
  const GROUPS = [
    ["tabs", "tm_g_tabs", "var(--accent)"],
    ["engine", "tm_g_engine", "#8b5cf6"],
    ["ui", "tm_g_ui", "#f59e0b"],
    ["rub", "tm_g_rub", "#d0102a"],
    ["ext", "tm_g_ext", "#10b981"],
  ];
  const KIND = { browser: "tm_p_browser", gpu: "tm_p_gpu", renderer: "tm_p_renderer", utility: "tm_p_utility", helper: "tm_p_helper", rub: "tm_p_rub" };
  let last = null, sortKey = "mem";

  function summary(d) {
    $("total").textContent = MB(d.total);
    $("sub").textContent = t("tm_sub").replace("{n}", d.count).replace("{w}", d.wins);
    const bar = $("bar"), leg = $("legend");
    bar.innerHTML = "";
    leg.innerHTML = "";
    GROUPS.forEach(([k, label, color]) => {
      const v = d.groups[k] || 0;
      if (!v) return;
      const seg = document.createElement("div");
      seg.style.cssText = `width:${Math.max(0.5, (v / d.total) * 100)}%;background:${color}`;
      seg.title = `${t(label)} ${MB(v)}`;
      bar.append(seg);
      const l = document.createElement("span");
      l.innerHTML = `<i style="background:${color}"></i><span></span><b></b>`;
      l.querySelector("span").textContent = t(label);
      l.querySelector("b").textContent = MB(v);
      leg.append(l);
    });
  }

  function stateLabel(s) {
    return { active: t("tm_s_active"), background: t("tm_s_bg"), sleeping: t("tm_s_sleep"), discarded: t("tm_s_discarded") }[s] || s;
  }

  function tabRows(d) {
    const box = $("tabs");
    box.innerHTML = "";
    const tabs = d.tabs.slice().sort((a, b) => (sortKey === "cpu" ? b.cpu - a.cpu : (b.mem || 0) - (a.mem || 0)));
    const max = Math.max(1, ...tabs.map((x) => x.mem || 0));
    tabs.forEach((tb) => {
      const r = document.createElement("div");
      r.className = "r tm-row";
      const icon = tb.internal ? '<img src="/shared/rub16.png" alt="">' : tb.favicon ? `<img src="${esc(tb.favicon)}" alt="">` : ic("globe", 16);
      r.innerHTML = `<div class="ico">${icon}</div>
        <div class="tm-name"><b></b><small></small></div>
        <span class="tm-state s-${tb.state}"></span>
        <div class="tm-mem"><span></span><div class="tm-mini"><i></i></div></div>
        <span class="tm-cpu"></span>
        <div class="tm-act">
          <button class="icon-btn" data-a="show" title="">${ic("external", 15)}</button>
          <button class="icon-btn" data-a="sleep" title="">${ic("moon", 15)}</button>
          <button class="icon-btn" data-a="close" title="">${ic("x", 15)}</button>
        </div>`;
      r.querySelector("b").textContent = tb.title || tb.url || t("new_tab");
      r.querySelector("small").textContent = [tb.url, tb.winKind !== "normal" ? t("win_" + tb.winKind) : "", tb.shared ? t("tm_shared") : ""].filter(Boolean).join(" · ");
      r.querySelector(".tm-state").textContent = stateLabel(tb.state) + (tb.audio ? " · " + t("tm_audio") : "");
      r.querySelector(".tm-mem span").textContent = d.perTab ? (tb.state === "discarded" ? "0 MB" : MB(tb.mem)) : "—";
      r.querySelector(".tm-mini i").style.width = d.perTab ? `${((tb.mem || 0) / max) * 100}%` : "0";
      r.querySelector(".tm-cpu").textContent = d.perTab && tb.state !== "discarded" ? `${tb.cpu.toFixed(1)}%` : "";
      const [show, sleep, close] = r.querySelectorAll(".tm-act button");
      show.title = t("tm_show");
      sleep.title = t("tm_sleep");
      close.title = t("close");
      sleep.disabled = tb.state === "active" || tb.state === "discarded" || tb.winKind === "incognito";
      r.querySelectorAll(".tm-act button").forEach((b) => (b.onclick = async (e) => {
        e.stopPropagation();
        await BRRR.call("task_tab", { id: tb.id, action: b.dataset.a });
        setTimeout(refresh, 250);
      }));
      r.ondblclick = () => BRRR.call("task_tab", { id: tb.id, action: "show" });
      box.append(r);
    });
    if (!tabs.length) box.innerHTML = `<div class="r"><span class="muted">${esc(t("tm_none"))}</span></div>`;
  }

  function engineRows(d) {
    const box = $("engine");
    box.innerHTML = "";
    // Everything that isn't a tab: RUB itself, its own screens, the engine's shared processes.
    const groups = {};
    // Linux: page processes can't be split per tab, so they are listed here as one row.
    d.procs.filter((p) => p.group !== "tabs" || !d.perTab).forEach((p) => {
      const key = p.group === "tabs" ? "pages" : p.group === "engine" ? p.kind : p.group;
      const g = (groups[key] = groups[key] || { mem: 0, cpu: 0, n: 0, group: p.group, kind: p.kind });
      g.mem += p.mem;
      g.cpu += p.cpu;
      g.n += 1;
    });
    Object.entries(groups).sort((a, b) => b[1].mem - a[1].mem).forEach(([key, g]) => {
      const r = document.createElement("div");
      r.className = "r tm-row";
      const label = key === "pages" ? "tm_p_pages" : key === "ui" ? "tm_p_ui" : key === "ext" ? "tm_p_ext" : KIND[g.kind] || "tm_p_helper";
      const icon = key === "rub" || key === "ui" ? '<img src="/shared/rub16.png" alt="">' : ic(g.kind === "gpu" ? "activity" : "settings", 16);
      r.innerHTML = `<div class="ico">${icon}</div><div class="tm-name"><b></b><small></small></div><span class="tm-state"></span>
        <div class="tm-mem"><span></span></div><span class="tm-cpu"></span><div class="tm-act"></div>`;
      r.querySelector("b").textContent = t(label);
      r.querySelector("small").textContent = t(label + "_d") + (g.n > 1 ? ` · ${t("tm_procs").replace("{n}", g.n)}` : "");
      r.querySelector(".tm-mem span").textContent = MB(g.mem);
      r.querySelector(".tm-cpu").textContent = `${g.cpu.toFixed(1)}%`;
      box.append(r);
    });
  }

  function render(d) {
    last = d;
    summary(d);
    tabRows(d);
    engineRows(d);
    $("note").textContent = t(d.perTab ? "tm_note" : "tm_note_linux");
  }

  let busy = false;
  async function refresh() {
    if (busy || document.hidden) return;
    busy = true;
    try { render(await BRRR.call("task_info")); } finally { busy = false; }
  }

  $("sleepall").onclick = async () => {
    const r = await BRRR.call("task_sleep_all");
    BRRR.flash(t("tm_slept").replace("{n}", r.count || 0));
    setTimeout(refresh, 400);
  };

  function applyLang() {
    document.title = t("tm_title");
    document.querySelectorAll("[data-i18n]").forEach((e) => (e.textContent = t(e.dataset.i18n)));
    if (last) render(last);
  }
  BRRR.on("settings", (s) => { BRRR.applySettings(s); applyLang(); });
  BRRR.call("get_state").then((st) => { BRRR.applySettings(st.settings); applyLang(); refresh(); });
  setInterval(refresh, 2000);
  document.addEventListener("visibilitychange", refresh);
})();
