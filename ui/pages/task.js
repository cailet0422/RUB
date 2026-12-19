(function () {
  const { ic, t, esc } = BRRR;
  const $ = (id) => document.getElementById(id);
  $("logo").innerHTML = ic("activity", 17);

  const MB = (b) => (b == null ? "—" : b >= 1024 ** 3 ? (b / 1024 ** 3).toFixed(2) + " GB" : Math.round(b / 1024 ** 2) + " MB");
  const GROUPS = [
    ["rub", "tm_g_rub", "var(--accent)"],
    ["engine", "tm_g_engine", "#8b5cf6"],
  ];
  let last = null;
  let discarding = false;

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
    const tabs = d.tabs;
    $("sleepall").disabled = discarding || !tabs.some(tab => tab.canSleep);
    tabs.forEach((tb) => {
      const r = document.createElement("div");
      r.className = "r tm-row";
      const icon = tb.internal ? '<img src="/shared/rub16.png" alt="">' : tb.favicon ? `<img src="${esc(tb.favicon)}" alt="">` : ic("globe", 16);
      r.innerHTML = `<div class="ico">${icon}</div>
        <div class="tm-name"><b></b><small></small></div>
        <span class="tm-state s-${tb.state}"></span>
        <div class="tm-act">
          <button class="icon-btn" data-a="show" title="">${ic("external", 15)}</button>
          <button class="icon-btn" data-a="sleep" title="">${ic("moon", 15)}</button>
          <button class="icon-btn" data-a="close" title="">${ic("x", 15)}</button>
        </div>`;
      r.querySelector("b").textContent = tb.title || tb.url || t("new_tab");
      r.querySelector("small").textContent = [tb.url, tb.winKind !== "normal" ? t("win_" + tb.winKind) : ""].filter(Boolean).join(" · ");
      r.querySelector(".tm-state").textContent = stateLabel(tb.state) + (tb.audio ? " · " + t("tm_audio") : "");
      const [show, sleep, close] = r.querySelectorAll(".tm-act button");
      show.title = t("tm_show");
      sleep.title = t("tm_sleep");
      close.title = t("close");
      sleep.disabled = discarding || !tb.canSleep;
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
    // Every row is an actual process. Servo normally runs inside RUB.
    const rows = d.procs.slice().sort((a, b) => b.mem - a.mem);
    for (const proc of rows) {
      const r = document.createElement("div");
      r.className = "r tm-row";
      const host = proc.kind === "rub";
      const label = host ? "tm_p_rub" : "tm_p_helper";
      const icon = host ? '<img src="/shared/rub16.png" alt="">' : ic("settings", 16);
      r.innerHTML = `<div class="ico">${icon}</div><div class="tm-name"><b></b><small></small></div>
        <span class="tm-state"></span><div class="tm-mem"></div><span class="tm-cpu"></span>`;
      r.querySelector("b").textContent = t(label);
      r.querySelector("small").textContent = t(label + "_d");
      r.querySelector(".tm-state").textContent = "PID " + proc.pid;
      r.querySelector(".tm-mem").textContent = MB(proc.mem);
      r.querySelector(".tm-cpu").textContent = proc.cpu == null ? "—" : `${proc.cpu.toFixed(1)}%`;
      r.querySelector(".tm-cpu").title = "CPU";
      box.append(r);
    }
  }

  function render(d) {
    last = d;
    summary(d);
    tabRows(d);
    engineRows(d);
    $("note").textContent = t(d.windows ? "tm_note" : "tm_note_linux");
  }

  let busy = false;
  async function refresh() {
    if (busy || document.hidden) return;
    busy = true;
    try {
      const report = await BRRR.call("task_info");
      if (report) render(report);
    } finally {
      busy = false;
    }
  }

  $("sleepall").onclick = async () => {
    if (discarding) return;
    discarding = true;
    $("sleepall").disabled = true;
    try {
      const r = await BRRR.call("task_sleep_all");
      BRRR.flash(t("tm_slept").replace("{n}", r.count || 0));
    } finally {
      discarding = false;
      refresh();
    }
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
