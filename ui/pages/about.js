(function () {
  const { ic, t } = BRRR;
  document.getElementById("logo").classList.add("ruby");
  document.getElementById("logo").innerHTML = '<img src="/shared/rub.png" alt="">';
  const F = [
    ["puzzle", "e_title", "e_sub"],
    ["doc", "m_open_file", "PDF · DOCX · PPTX · XLSX · HWPX · HWP · TXT"],
    ["camera", "m_capture", "cap_region_d"],
    ["download", "m_downloads", "d_labels"],
    ["video", "media", "media_hls"],
    ["grid", "s_newtab", "s_newtab_d"],
    ["search", "s_engine", "Google · NAVER · DuckDuckGo · Bing · Daum"],
    ["bookmark", "b_title", "b_import_whale"],
    ["moon", "m_dark", "s_force_dark"],
    ["activity", "s_sleep", "s_sleep_d"],
  ];
  function render() {
    const box = document.getElementById("features");
    box.innerHTML = "";
    F.forEach(([icon, k, d]) => {
      const el = document.createElement("div");
      el.className = "feature";
      el.innerHTML = `${ic(icon, 18)}<div><b></b><span></span></div>`;
      el.querySelector("b").textContent = t(k);
      el.querySelector("span").textContent = t(d);
      box.append(el);
    });
  }
  BRRR.call("get_state").then((st) => {
    BRRR.applySettings(st.settings);
    document.getElementById("ver").textContent = `v${st.version} · WebView2 ${st.webview}`;
    render();
  });
  BRRR.on("settings", (s) => { BRRR.applySettings(s); render(); });
})();
