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
  const byId = id => document.getElementById(id);
  const text = (ko, en, ja) => BRRR.lang === "ja" ? ja : BRRR.lang === "en" ? en : ko;
  let info, gpu, features;

  function row(target, name, value, available) {
    const entry = document.createElement("div");
    entry.className = "engine-property";
    const label = document.createElement("span");
    label.textContent = name;
    const status = document.createElement("span");
    status.className = available ? "available" : "muted";
    status.textContent = value;
    entry.append(label, status);
    byId(target).append(entry);
  }

  function showGPU() {
    const labels = {
      off: text("하드웨어 가속 설정이 꺼져 있습니다.", "Acceleration is turned off.", "ハードウェアアクセラレーションはオフです。"),
      idle: text("셰이더를 실행하고 결과를 확인합니다.", "Run a compute shader and verify the output.", "シェーダーを実行し、結果を確認します。"),
      running: text("연산 중…", "Running…", "実行中…"),
      pass: text("연산 검증 통과", "Compute verified", "計算を検証しました"),
      no_adapter: text("어댑터를 찾지 못했습니다.", "No adapter available.", "アダプターが見つかりません。"),
      unavailable: text("API를 사용할 수 없습니다.", "API unavailable.", "API を使用できません。"),
      timeout: text("응답 시간 초과", "Timed out", "タイムアウト"),
      failed: text("연산 검증 실패", "Verification failed", "検証に失敗しました")
    };
    const state = !info.accelerated ? "off" : gpu?.status || (navigator.gpu ? "idle" : "unavailable");
    const fallback = gpu?.fallback === true
      ? text("대체 어댑터", "Fallback adapter", "フォールバックアダプター") : "";
    byId("gpu-status").textContent = [labels[state], gpu?.result?.join(", "), gpu?.adapter, fallback, gpu?.reason].filter(Boolean).join(" · ");
    byId("gpu-test").disabled = ["off", "running", "unavailable"].includes(state);
    byId("gpu-test").textContent = text("연산 테스트", "Test compute", "計算テスト");
  }
  byId("gpu-test").onclick = async () => {
    gpu = {status: "running"};
    showGPU();
    gpu = await RubPlatform.gpu();
    showGPU();
  };

  function showAPIs() {
    if (!byId("web-list").open) return;
    features ||= RubPlatform.features();
    byId("api-list").replaceChildren();
    Object.entries(features).forEach(([name, present]) => {
      row("api-list", name, present ? text("감지됨", "Detected", "検出") : text("없음", "Unavailable", "未検出"), present);
    });
  }
  byId("web-list").addEventListener("toggle", showAPIs);

  function showEngine() {
    if (!info) return;
    const media = info.media;
    byId("system-label").textContent = text("엔진 및 미디어", "Engine and media", "エンジンとメディア");
    byId("renderer").textContent = info.renderer;
    byId("runtime").textContent = media.error || [media.backend, media.version].join(" ");
    byId("web-label").textContent = text("웹 기능", "Web features", "ウェブ機能");
    byId("codec-label").textContent = text("설치된 디코더", "Installed decoders", "インストール済みデコーダー");
    byId("codec-help").textContent = text(
      "현재 사용할 수 있는 디코더 후보입니다. 실제 재생과 하드웨어 가속은 영상 규격과 드라이버에 따라 달라집니다.",
      "These are available decoders. Playback and acceleration depend on the stream and drivers.",
      "利用可能なデコーダーの候補です。再生とハードウェア支援は動画形式やドライバーによって異なります。");
    byId("api-help").textContent = text(
      "이 페이지에서 감지한 API입니다. 웹 표준 전체의 호환성을 보장하지 않습니다.",
      "These APIs were detected on this page. Support for individual features may vary.",
      "このページで検出した API です。各機能の対応範囲は異なります。");
    byId("codecs").replaceChildren();
    const output = media.lastVideoOutput;
    if (output?.name) {
      const mode = output.hardware ? text("하드웨어", "Hardware", "ハードウェア")
        : text("소프트웨어", "Software", "ソフトウェア");
      const source = output.source === "mse" ? "MSE" : "";
      row("codecs", text("최근 영상 출력", "Last video output", "直近の映像出力"),
        [output.name, mode, output.format, source].filter(Boolean).join(" · "), true);
    }
    for (const c of media.codecs || []) {
      const values = c.decoders.map(d => d.name + (d.hardware ? " (HW)" : ""));
      row("codecs", c.name, values.join(", ") || text("없음", "Unavailable", "未検出"), values.length > 0);
    }
    if (media.missingElements?.length) row("codecs", text("필요한 플러그인", "Missing plugins", "不足するプラグイン"), media.missingElements.join(", "), false);
    showGPU();
    showAPIs();
  }
  // Refresh on demand instead of polling or retaining a playback history.
  async function refreshMedia() {
    if (!info || document.hidden || !byId("codec-list").open) return;
    const next = await BRRR.call("engine_info");
    if (next?.media) { info = next; showEngine(); }
  }
  byId("codec-list").addEventListener("toggle", refreshMedia);
  document.addEventListener("visibilitychange", refreshMedia);
  byId("engine-notices").addEventListener("toggle", async () => {
    const out = byId("notice-text");
    if (!byId("engine-notices").open || out.dataset.loaded) return;
    try {
      const response = await fetch("/pages/engine-notices.txt");
      if (!response.ok) throw new Error();
      out.textContent = await response.text();
      out.dataset.loaded = "true";
    } catch {
      out.textContent = text("고지문을 불러오지 못했습니다.", "Could not load the notices.", "ライセンス情報を読み込めませんでした。");
    }
  });
  function render() {
    byId("notice-label").textContent = text("엔진과 미디어 라이선스", "Engine and media licenses", "エンジンとメディアのライセンス");
    showEngine();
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
  Promise.all([BRRR.call("get_state"), BRRR.call("engine_info")]).then(([st, engine]) => {
    info = engine;
    BRRR.applySettings(st.settings);
    document.getElementById("ver").textContent = `v${st.version} · ${st.engine} ${st.webview}`;
    render();
  });
  BRRR.on("settings", (s) => { BRRR.applySettings(s); render(); });
})();
