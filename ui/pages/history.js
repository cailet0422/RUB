(function () {
  const { ic, t } = BRRR;
  const $ = (id) => document.getElementById(id);
  $("logo").innerHTML = ic("history", 17);
  $("sic").innerHTML = ic("search", 15);
  let timer = null;

  async function load() {
    const items = await BRRR.call("get_history", { q: $("q").value.trim() });
    const list = $("list");
    list.innerHTML = "";
    if (!items.length) {
      list.innerHTML = `<div class="empty">${ic("history", 42)}<div></div></div>`;
      list.querySelector(".empty div").textContent = t("h_empty");
      return;
    }
    const loc = BRRR.lang === "en" ? "en-US" : BRRR.lang === "ja" ? "ja-JP" : "ko-KR";
    const now = new Date(), y = new Date(now);
    y.setDate(now.getDate() - 1);
    let day = "", rows = null;
    items.forEach((h) => {
      const d = new Date(h.last);
      const k = d.toDateString();
      if (k !== day) {
        day = k;
        const g = document.createElement("div");
        g.className = "grp-title";
        g.textContent = k === now.toDateString() ? t("h_today") : k === y.toDateString() ? t("h_yesterday") : d.toLocaleDateString(loc, { year: "numeric", month: "long", day: "numeric", weekday: "short" });
        list.append(g);
        rows = document.createElement("div");
        rows.className = "rows";
        list.append(rows);
      }
      const r = document.createElement("div");
      r.className = "r";
      r.innerHTML = `<span class="time"></span><div class="ico"></div><div class="main"><div class="ttl"></div><div class="sub"></div></div><div class="acts"></div>`;
      r.querySelector(".time").textContent = d.toLocaleTimeString(loc, { hour: "2-digit", minute: "2-digit" });
      const img = document.createElement("img");
      img.src = BRRR.favicon(h.url);
      img.onerror = () => { r.querySelector(".ico").innerHTML = ic("globe", 17); };
      r.querySelector(".ico").append(img);
      r.querySelector(".ttl").textContent = h.title || h.url;
      r.querySelector(".sub").textContent = h.url;
      const x = document.createElement("button");
      x.className = "icon-btn danger";
      x.innerHTML = ic("x", 15);
      x.title = t("remove");
      x.onclick = async (e) => { e.stopPropagation(); await BRRR.call("history_remove", { url: h.url }); r.remove(); };
      r.querySelector(".acts").append(x);
      r.onclick = (e) => BRRR.send("open_url", { url: h.url, newtab: true, background: e.ctrlKey });
      rows.append(r);
    });
  }

  $("q").addEventListener("input", () => { clearTimeout(timer); timer = setTimeout(load, 150); });
  $("clear").onclick = async () => { if (confirm(t("h_clear_confirm"))) { await BRRR.call("history_clear"); load(); } };
  BRRR.on("settings", (s) => { BRRR.applySettings(s); document.title = t("h_title"); load(); });
  BRRR.call("get_state").then((st) => { BRRR.applySettings(st.settings); document.title = t("h_title"); load(); });
})();
