(function () {
  const { ic, t } = BRRR;
  const $ = (id) => document.getElementById(id);
  let S = {}, ST = {}, BM = null;
  let bmCard = null, bmImportSrc = "whale";
  let backupPending = false, backupState = null;
  $("logo").classList.add("ruby");
  $("logo").innerHTML = '<img src="/shared/rub.png" alt="">';
  $("sic").innerHTML = ic("search", 15);
  $("qclear").innerHTML = ic("x", 13);

  const ENGINES = [
    ["google", "Google", "google.com"], ["naver", "NAVER", "naver.com"], ["duckduckgo", "DuckDuckGo", "duckduckgo.com"],
    ["bing", "Bing", "bing.com"], ["daum", "Daum", "daum.net"], ["brave", "Brave Search", "search.brave.com"],
    ["ecosia", "Ecosia", "ecosia.org"], ["yahoojp", "Yahoo! JAPAN", "yahoo.co.jp"], ["custom", "Custom", ""],
  ];
  const set = (patch) => { Object.assign(S, patch); BRRR.send("set_settings", { patch }); };
  const mins = (arr) => arr.map((n) => [n, n === 0 ? t("s_off") : n + t("s_min")]);

  const SECTIONS = [
    { id: "general", icon: "settings", title: "s_general", kw: "general 기본 일반", rows: [
      { type: "select", key: "language", label: "s_language", desc: "s_language_d", kw: "language lang 언어", options: () => [["ko", "한국어"], ["en", "English"], ["ja", "日本語"]] },
      { type: "select", key: "startup", label: "s_startup", kw: "startup restore newtab 시작 복원", options: () => [["newtab", t("s_startup_new")], ["restore", t("s_startup_restore")]] },
      { type: "text", key: "home_url", label: "s_home", kw: "home homepage url 홈페이지 주소" },
      { type: "switch", key: "mouse_gestures", label: "s_mouse_gestures", desc: "s_mouse_gestures_d", kw: "mouse gesture 우클릭 드래그 제스처" },
    ] },
    { id: "appearance", icon: "sun", title: "s_appearance", kw: "appearance 외관 모양", rows: [
      { type: "seg", key: "theme", label: "s_theme", kw: "theme dark light system 다크모드 라이트 테마", options: () => [["system", t("s_theme_system")], ["light", t("s_theme_light")], ["dark", t("s_theme_dark")]] },
      { type: "switch", key: "force_dark_web", label: "s_force_dark", desc: "s_force_dark_d", kw: "dark mode web 다크모드 웹페이지" },
    ] },
    { id: "theme", icon: "brush", title: "s_theme_custom", kw: "theme customize 테마 꾸미기", custom: (card) => ThemeEditor.build(card, S.ui || {}, (ui) => set({ ui: Object.assign({}, ui) })) },
    { id: "search", icon: "search", title: "s_search", kw: "search 검색", custom: engines },
    { id: "newtab", icon: "grid", title: "s_newtab", kw: "newtab start page 새 탭 시작 페이지", rows: [
      { type: "button", label: "s_newtab_open", desc: "s_newtab_d", btn: "s_newtab_open", kw: "newtab shortcut background ai 바로가기 배경 새 탭", fn: () => BRRR.send("navigate", { text: "rub://newtab#customize" }) },
    ] },
    { id: "bookmarks", icon: "bookmark", title: "s_bookmarks", kw: "bookmark bookmarks favorites 북마크 즐겨찾기", custom: bookmarks },
    { id: "backup", icon: "folder", title: "s_backup", kw: "backup restore profile export import 백업 복원 설정 프로필", custom: backup },
    { id: "translate", icon: "translate", title: "s_translate", kw: "translate translation 번역기 번역 파파고 papago deepl 딥엘 구글 빙 bing", custom: translateSec },
    { id: "downloads", icon: "download", title: "s_downloads", kw: "download downloads 다운로드", rows: [
      { type: "path", key: "download_dir", label: "s_dl_dir", kw: "download path folder 저장 위치 폴더", def: () => ST.downloadDir },
      { type: "switch", key: "ask_download", label: "s_ask_dl", kw: "ask download location 저장 위치 묻기" },
      { type: "switch", key: "auto_sort_downloads", label: "s_auto_sort", kw: "auto sort folder 자동 정리 폴더" },
    ] },
    { id: "capture", icon: "camera", title: "s_capture", kw: "capture screenshot 캡처 스크린샷", rows: [
      { type: "path", key: "capture_dir", label: "s_cap_dir", kw: "capture path folder 캡처 저장 위치", def: () => ST.captureDir },
      { type: "switch", key: "capture_copy", label: "s_cap_copy", desc: "s_cap_keys", kw: "clipboard shortcut copy 클립보드 복사 단축키" },
    ] },
    { id: "video", icon: "video", title: "s_video", kw: "video 동영상 비디오", custom: video },
    { id: "performance", icon: "activity", title: "s_performance", kw: "performance 성능", rows: [
      { type: "switch", key: "hw_accel", label: "s_hw_accel", desc: "s_hw_accel_d", kw: "gpu hardware acceleration 하드웨어 가속 그래픽", restart: true },
      { type: "switch", key: "webrtc_data_channels", label: "s_rtc", desc: "s_rtc_d", kw: "webrtc rtc p2p peer connection data channel", restart: true },
      { type: "select", key: "tab_sleep_minutes", num: true, label: "s_sleep", desc: "s_sleep_d", kw: "sleep tab cpu memory 절전", options: () => mins([0, 5, 10, 30, 60]) },
      { type: "switch", key: "tab_sleep_on_pressure", label: "s_pressure", desc: "s_pressure_d", kw: "memory pressure ram 메모리 부족 절전" },
      { type: "hosts", key: "tab_keep_awake_sites", label: "s_keep_awake", desc: "s_keep_awake_d", kw: "keep awake site exception 절전 예외 사이트" },
      { type: "select", key: "tab_discard_minutes", num: true, label: "s_discard", desc: "s_discard_d", kw: "discard unload memory 메모리 해제", options: () => mins([0, 30, 60, 120, 240]) },
      { type: "button", label: "s_task", desc: "s_task_d", btn: "open", kw: "task manager memory 작업 관리자", fn: () => BRRR.send("action", { name: "task_manager" }) },
    ] },
    { id: "passwords", icon: "key", title: "s_passwords", kw: "password passwords 비밀번호 패스워드", rows: [
      { type: "switch", key: "pw_offer_save", label: "pw_offer", kw: "password save 비밀번호 저장" },
      { type: "button", label: "s_pw_open", desc: "pw_hello_off", btn: "open", kw: "password manager windows hello 비밀번호 관리자", fn: () => BRRR.send("open_page", { name: "passwords" }) },
    ] },
    { id: "network", icon: "globe", title: "s_network", kw: "network proxy socks5 socks4 http https pac vpn 프록시 네트워크 서버", custom: network },
    { id: "privacy", icon: "lock", title: "s_privacy", kw: "privacy 프라이버시 개인정보", custom: privacy },
    { id: "system", icon: "download", title: "s_system", kw: "system 시스템", custom: system },
    { id: "about", icon: "info", title: "s_about", kw: "about 정보", custom: about },
  ];

  function row(r) {
    const el = document.createElement("div");
    el.className = "set-row";
    if (r.kw) el.dataset.kw = r.kw;
    el.innerHTML = `<div class="lbl"><b></b>${r.desc ? "<small></small>" : ""}</div><div class="ctl"></div>`;
    el.querySelector("b").textContent = t(r.label);
    if (r.desc) el.querySelector("small").textContent = t(r.desc);
    const ctl = el.querySelector(".ctl");
    const v = S[r.key];
    if (r.type === "switch") {
      ctl.innerHTML = '<label class="switch"><input type="checkbox"><span></span></label>';
      const c = ctl.querySelector("input");
      c.checked = !!v;
      c.onchange = () => {
        set({ [r.key]: c.checked });
        if (r.restart && !ctl.querySelector(".restart-btn")) {
          // Engine-level settings: offer to restart right here.
          const b = document.createElement("button");
          b.className = "btn sm primary restart-btn";
          b.textContent = t("s_restart_now");
          b.onclick = () => BRRR.send("action", { name: "restart_browser" });
          ctl.prepend(b);
        }
      };
    } else if (r.type === "select") {
      const s = document.createElement("select");
      s.className = "input";
      r.options().forEach(([val, label]) => {
        const o = document.createElement("option");
        o.value = val;
        o.textContent = label;
        if (String(val) === String(v)) o.selected = true;
        s.append(o);
      });
      s.onchange = () => set({ [r.key]: r.num ? +s.value : s.value });
      ctl.append(s);
    } else if (r.type === "seg") {
      const seg = document.createElement("div");
      seg.className = "seg";
      r.options().forEach(([val, label]) => {
        const b = document.createElement("button");
        b.textContent = label;
        if (val === v) b.className = "on";
        b.onclick = () => { seg.querySelectorAll("button").forEach((x) => x.classList.toggle("on", x === b)); set({ [r.key]: val }); };
        seg.append(b);
      });
      ctl.append(seg);
    } else if (r.type === "hosts") {
      const input = document.createElement("textarea");
      input.className = "input";
      input.rows = 2;
      input.placeholder = "example.org";
      input.setAttribute("aria-label", t(r.label));
      input.value = (v || []).join("\n");
      input.oninput = () => input.setCustomValidity("");
      input.onchange = () => {
        try {
          const hosts = input.value.split(/[\s,]+/).filter(Boolean).map(entry => {
            const url = new URL(entry.includes("://") ? entry : "https://" + entry);
            const host = url.hostname.replace(/\.+$/, "");
            if (!["http:", "https:"].includes(url.protocol) || url.username || url.password ||
                !host || host.includes("*") || host.split(".").some(part => !part)) throw new Error();
            return host;
          });
          const list = [...new Set(hosts)].sort();
          input.value = list.join("\n");
          set({ [r.key]: list });
        } catch {
          input.setCustomValidity(t("s_keep_awake_invalid"));
          input.reportValidity();
        }
      };
      ctl.append(input);
    } else if (r.type === "text") {
      const i = document.createElement("input");
      i.className = "input";
      i.style.width = "300px";
      i.value = v || "";
      i.onchange = () => set({ [r.key]: i.value.trim() });
      ctl.append(i);
    } else if (r.type === "path") {
      ctl.innerHTML = `<span class="path"></span><button class="btn sm"></button>`;
      const p = ctl.querySelector(".path");
      p.textContent = v || (r.def && r.def()) || "";
      p.title = p.textContent;
      const b = ctl.querySelector("button");
      b.textContent = t("s_change");
      b.onclick = async () => {
        const res = await BRRR.call("pick_folder");
        if (res && res.path) { set({ [r.key]: res.path }); p.textContent = res.path; p.title = res.path; }
      };
    } else if (r.type === "button") {
      const b = document.createElement("button");
      b.className = "btn sm" + (r.danger ? " danger" : "");
      b.textContent = t(r.btn || r.label);
      b.onclick = r.fn;
      ctl.append(b);
    }
    return el;
  }

  function countBookmarks(tree) {
    let urls = 0, folders = 0;
    const walk = (n) => {
      for (const c of (n && n.children) || []) {
        if (c.type === "folder") { folders++; walk(c); }
        else urls++;
      }
    };
    if (tree) { walk(tree.bar); walk(tree.other); }
    return { urls, folders };
  }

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

  function bookmarks(card) {
    bmCard = card;
    card.innerHTML = "";
    card.append(row({
      type: "switch",
      key: "show_bookmark_bar",
      label: "s_bm_bar",
      desc: "s_bm_bar_d",
      kw: "북마크바 즐겨찾기 bookmark bar Ctrl+Shift+B",
    }));

    const { urls, folders } = countBookmarks(BM);
    const openRow = document.createElement("div");
    openRow.className = "set-row";
    openRow.dataset.kw = "북마크 관리 즐겨찾기 bookmark manager";
    openRow.innerHTML = `<div class="lbl"><b></b><small></small></div><div class="ctl"><button class="btn sm"></button></div>`;
    openRow.querySelector("b").textContent = t("s_bm_open");
    openRow.querySelector("small").textContent = (urls || folders)
      ? `${t("s_bm_count", { n: urls, f: folders })} · ${t("s_bm_open_d")}`
      : t("s_bm_open_d");
    const openBtn = openRow.querySelector("button");
    openBtn.textContent = t("open");
    openBtn.onclick = () => BRRR.send("open_page", { name: "bookmarks" });
    card.append(openRow);

    const impRow = document.createElement("div");
    impRow.className = "set-row";
    impRow.dataset.kw = "북마크 가져오기 import whale chrome edge html json 웨일 크롬 엣지";
    impRow.innerHTML = `<div class="lbl"><b></b><small></small></div><div class="ctl"><select class="input"></select><button class="btn sm primary"></button></div>`;
    impRow.querySelector("b").textContent = t("s_bm_import");
    impRow.querySelector("small").textContent = t("s_bm_import_d");
    const sel = impRow.querySelector("select");
    [
      ["whale", t("b_import_whale")],
      ["chrome", t("b_import_chrome")],
      ["edge", t("b_import_edge")],
      ["file", t("b_import_file")],
    ].forEach(([val, label]) => {
      const o = document.createElement("option");
      o.value = val;
      o.textContent = label;
      if (val === bmImportSrc) o.selected = true;
      sel.append(o);
    });
    sel.onchange = () => { bmImportSrc = sel.value; };
    const impBtn = impRow.querySelector("button");
    impBtn.textContent = t("b_import");
    impBtn.onclick = async () => {
      let res = await BRRR.call("bm_import", { browser: sel.value });
      if (res && res.confirm) {
        const mode = await confirmImportDialog(res);
        res = await BRRR.call("bm_import_apply", { mode });
      }
      if (res && res.ok) {
        BRRR.flash(`${res.count}${t("b_imported")}`);
      } else if (!res || res.error !== "cancel") {
        BRRR.flash(t(res?.error === "save" ? "b_import_save_fail" : "b_import_fail"));
      }
    };
    card.append(impRow);

    card.append(row({
      type: "button",
      label: "s_bm_export",
      desc: "s_bm_export_d",
      btn: "b_export",
      kw: "북마크 내보내기 백업 export backup html",
      fn: async () => {
        const res = await BRRR.call("bm_export");
        if (res && res.ok) BRRR.flash(t("b_exported"));
        else if (!res || res.error !== "cancel") BRRR.flash(t("b_export_fail"));
      },
    }));
  }

  function secretRow(card, { key, label, desc, ph, kw }) {
    const r = document.createElement("div");
    r.className = "set-row";
    if (kw) r.dataset.kw = kw;
    r.innerHTML = `<div class="lbl"><b></b>${desc ? "<small></small>" : ""}</div><div class="ctl"><input class="input" type="password" style="width:260px" autocomplete="off"><button class="icon-btn" type="button"></button></div>`;
    r.querySelector("b").textContent = t(label);
    if (desc) r.querySelector("small").textContent = t(desc);
    const inp = r.querySelector("input");
    inp.value = S[key] || "";
    if (ph) inp.placeholder = ph;
    inp.onchange = () => set({ [key]: inp.value.trim() });
    const eye = r.querySelector("button");
    eye.innerHTML = ic("eye", 15);
    eye.title = t("pw_show");
    eye.onclick = () => {
      const show = inp.type === "password";
      inp.type = show ? "text" : "password";
      eye.innerHTML = ic(show ? "eyeOff" : "eye", 15);
      eye.title = t(show ? "pw_hide" : "pw_show");
    };
    card.append(r);
  }

  function updateBackupState() {
    document.querySelectorAll("[data-backup-mode]").forEach(button => { button.disabled = backupPending; });
    const status = $("profile-backup-status");
    if (!status) return;
    const labels = {
      selecting: "s_backup_selecting", starting: "s_backup_starting",
      exported: "s_backup_saved", restored: "s_backup_restored", error: "s_backup_failed",
    };
    const state = backupState?.state;
    status.textContent = state ? t(labels[state] || "s_backup_failed") : "";
    status.className = "status" + (state === "error" ? " err" : ["exported", "restored"].includes(state) ? " ok" : "");
    if (state === "error" && backupState.error) status.textContent += " " + backupState.error;
    const path = $("profile-backup-path");
    if (path) path.textContent = ["exported", "restored"].includes(state) ? backupState.path || "" : "";
    const previous = $("profile-backup-previous");
    if (previous) previous.textContent = state === "restored" && backupState.previous_profile
      ? t("s_backup_previous") + " · " + backupState.previous_profile : "";
  }

  async function startBackup(mode) {
    if (backupPending) return;
    backupPending = true;
    backupState = { state: "selecting" };
    updateBackupState();
    try {
      const result = await BRRR.call("profile_backup", { mode });
      if (result?.ok) {
        backupState = { state: "starting" };
      } else {
        backupPending = false;
        backupState = result?.error === "cancel" || result?.cancelled
          ? null : { state: "error", error: result?.error || "" };
      }
    } catch (error) {
      backupPending = false;
      backupState = { state: "error", error: String(error?.message || error || "") };
    }
    updateBackupState();
  }

  function backup(card) {
    for (const [mode, label, desc, button] of [
      ["export", "s_backup_create", "s_backup_create_d", "s_backup_save"],
      ["restore", "s_backup_restore", "s_backup_restore_d", "s_backup_choose"],
    ]) {
      const item = row({ type: "button", label, desc, btn: button,
        kw: "backup restore profile zip settings extension 백업 복원 전체 설정 확장 프로그램", fn: () => startBackup(mode) });
      item.querySelector("button").dataset.backupMode = mode;
      card.append(item);
    }
    const note = document.createElement("div");
    note.className = "set-row";
    note.innerHTML = '<div class="lbl"><small></small></div>';
    note.querySelector("small").textContent = t("s_backup_private");
    card.append(note);
    const result = document.createElement("div");
    result.className = "set-row";
    result.innerHTML = '<div class="lbl"><div id="profile-backup-status" role="status" aria-live="polite"></div><small id="profile-backup-path" style="overflow-wrap:anywhere"></small><small id="profile-backup-previous" style="overflow-wrap:anywhere"></small></div>';
    card.append(result);
    // The section is appended to the document after this custom renderer returns.
    queueMicrotask(updateBackupState);
  }

  function translateSec(card) {
    card.append(row({
      type: "select",
      key: "translate_engine",
      label: "s_tr_engine",
      desc: "s_tr_engine_d",
      kw: "translate engine google bing edge deepl papago 번역 엔진 구글 빙 딥엘 파파고",
      options: () => [
        ["google", t("tr_eng_google")],
        ["bing", t("tr_eng_bing")],
        ["deepl", t("tr_eng_deepl")],
        ["papago", t("tr_eng_papago")],
      ],
    }));
    card.append(row({
      type: "select",
      key: "translate_target",
      label: "s_tr_target",
      desc: "s_tr_target_d",
      kw: "translate target language 번역 언어 한국어 영어 일본어",
      options: () => [
        ["", t("s_tr_follow_ui")],
        ["ko", "한국어"], ["en", "English"], ["ja", "日本語"],
        ["zh-CN", "中文 (简体)"], ["zh-TW", "中文 (繁體)"],
        ["es", "Español"], ["fr", "Français"], ["de", "Deutsch"],
        ["ru", "Русский"], ["vi", "Tiếng Việt"], ["th", "ไทย"],
        ["id", "Bahasa Indonesia"], ["pt", "Português"], ["it", "Italiano"],
      ],
    }));
    secretRow(card, {
      key: "deepl_api_key",
      label: "s_tr_deepl_key",
      desc: "s_tr_deepl_key_d",
      ph: "xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx:fx",
      kw: "deepl 딥엘 api key 번역",
    });
    card.append(row({
      type: "text",
      key: "papago_client_id",
      label: "s_tr_papago_id",
      desc: "s_tr_papago_d",
      kw: "papago 파파고 naver 네이버 client id api",
    }));
    secretRow(card, {
      key: "papago_client_secret",
      label: "s_tr_papago_secret",
      ph: "Client Secret",
      kw: "papago 파파고 naver 네이버 client secret api",
    });

    const alwaysRow = document.createElement("div");
    alwaysRow.className = "set-row";
    alwaysRow.dataset.kw = "translate always auto site 항상 자동 번역 사이트";
    alwaysRow.style.flexWrap = "wrap";
    alwaysRow.innerHTML = `<div class="lbl"><b></b><small></small></div><div class="ctl" style="flex-wrap:wrap;justify-content:flex-end;max-width:440px"></div>`;
    alwaysRow.querySelector("b").textContent = t("s_tr_always");
    alwaysRow.querySelector("small").textContent = t("s_tr_always_d");
    const ctl = alwaysRow.querySelector(".ctl");
    const list = S.translate_always || [];
    if (!list.length) {
      const empty = document.createElement("span");
      empty.className = "muted";
      empty.style.fontSize = "12px";
      empty.textContent = t("s_tr_always_none");
      ctl.append(empty);
    } else {
      list.forEach((host) => {
        const chip = document.createElement("span");
        chip.className = "chip";
        chip.style.gap = "6px";
        const txt = document.createElement("span");
        txt.textContent = host;
        const x = document.createElement("button");
        x.className = "icon-btn";
        x.style.cssText = "width:18px;height:18px";
        x.innerHTML = ic("x", 12);
        x.title = t("remove");
        x.onclick = () => {
          const next = (S.translate_always || []).filter((h) => h !== host);
          set({ translate_always: next });
          build();
        };
        chip.append(txt, x);
        ctl.append(chip);
      });
    }
    card.append(alwaysRow);
  }

  function engines(card) {
    const g = document.createElement("div");
    g.className = "engines-grid";
    g.dataset.kw = `${t("s_engine")} search engine 검색 엔진 구글 네이버 다음 빙`;
    ENGINES.forEach(([k, name, dom]) => {
      const b = document.createElement("button");
      b.className = "engine-card" + (S.search_engine === k ? " on" : "");
      b.innerHTML = dom ? `<img src="/api/favicon?domain=${dom}" alt=""><span></span>` : `${ic("edit", 18)}<span></span>`;
      b.querySelector("span").textContent = name;
      const img = b.querySelector("img");
      if (img) img.onerror = () => img.remove();
      b.onclick = () => { set({ search_engine: k }); build(); };
      g.append(b);
    });
    card.append(g);
    if (S.search_engine === "custom") {
      const r = row({ type: "text", key: "custom_search", label: "s_custom_engine", kw: "custom search url 사용자 지정 검색" });
      r.querySelector("input").placeholder = "https://example.com/search?q=%s";
      card.append(r);
    }
    card.append(row({ type: "switch", key: "search_suggest", label: "s_suggest", kw: "suggest autocomplete 검색어 추천 자동완성" }));
  }

  // A path field for an external program: type a path, browse, or find it automatically.
  function toolRow(card, o) {
    const tools = ST.tools || {};
    const found = tools[o.tool];
    const r = document.createElement("div");
    r.className = "set-row";
    if (o.kw) r.dataset.kw = o.kw;
    r.innerHTML = `<div class="lbl"><b></b><small></small></div><div class="ctl"><input class="input" style="width:260px"><button class="btn sm" data-a="browse"></button><button class="btn sm" data-a="detect"></button></div>`;
    r.querySelector("b").textContent = t(o.label);
    const small = r.querySelector("small");
    small.append(document.createTextNode(t(o.desc) + " "));
    const st = document.createElement("span");
    st.className = found ? "tag-ok" : "tag-no";
    st.textContent = found ? `${t(S[o.key] ? "s_using" : "s_found_auto")}: ${found}` : (S[o.key] ? t("s_path_bad") : t("s_not_found"));
    small.append(st, document.createTextNode(" · "));
    const a = document.createElement("a");
    a.href = o.link;
    a.target = "_blank";
    a.textContent = t("s_get_tool");
    small.append(a);
    const inp = r.querySelector("input");
    inp.value = S[o.key] || "";
    inp.placeholder = t("s_auto_ph");
    inp.onchange = () => { set({ [o.key]: inp.value.trim() }); setTimeout(refreshTools, 200); };
    const browse = r.querySelector('[data-a="browse"]');
    browse.textContent = t("s_browse");
    browse.onclick = async () => {
      const res = await BRRR.call("pick_file");
      if (res && res.path) { inp.value = res.path; set({ [o.key]: res.path }); setTimeout(refreshTools, 200); }
    };
    // Auto-detect: search the usual places and use what was found (clears a broken manual path).
    const det = r.querySelector('[data-a="detect"]');
    det.textContent = t("s_detect_auto");
    det.onclick = async () => {
      const res = await BRRR.call("detect_tools", { auto: true });
      if (res && res[o.tool]) {
        set({ [o.key]: "" });
        BRRR.flash(`${t("s_found")}: ${res[o.tool]}`);
      } else {
        BRRR.flash(t("s_not_found"));
      }
      setTimeout(refreshTools, 200);
    };
    card.append(r);
  }

  let proxyDirty = false;
  let proxyTestState = null;
  function network(card) {
    card.innerHTML = "";
    const windows = ST.os === "windows";
    const mode = S.proxy_mode ?? "system";
    const supportsPac = windows && mode === "pac";
    const testable = mode === "manual" || supportsPac;
    let refreshStatus;
    const markProxy = (patch, rerender) => {
      proxyDirty = true;
      proxyTestState = null;
      set(patch);
      if (rerender) {
        network(card);
        applySearch(false);
      } else {
        refreshStatus?.();
        const rb = card.querySelector(".proxy-restart");
        if (rb) rb.style.display = "";
      }
    };

    // 1. Proxy mode selector
    const rMode = document.createElement("div");
    rMode.className = "set-row";
    rMode.dataset.kw = "proxy mode system direct manual pac socks4 socks5 http https 프록시 모드";
    rMode.innerHTML = `<div class="lbl"><b></b><small></small></div><div class="ctl"></div>`;
    rMode.querySelector("b").textContent = t("s_proxy_mode");
    rMode.querySelector("small").textContent = t("s_proxy_mode_d");
    rMode.querySelector("small").style.color = "var(--text-2)";
    const sel = document.createElement("select");
    sel.className = "input";
    const modes = [
      ["system", t("s_proxy_system")],
      ["direct", t("s_proxy_direct")],
      ["manual", t("s_proxy_manual")],
    ];
    if (windows) modes.push(["pac", t("s_proxy_pac")]);
    // An imported, unsupported configuration blocks external connections.
    // Preserve its value visibly until the user chooses a supported mode.
    if (!modes.some(([value]) => value === mode)) {
      modes.push([mode, mode === "pac" ? t("s_proxy_pac") : t("s_proxy_invalid"), true]);
      rMode.querySelector("small").textContent = t(mode === "pac" ? "s_proxy_pac_unsupported" : "s_proxy_invalid_d");
    }
    modes.forEach(([val, lbl, disabled]) => {
      const o = document.createElement("option");
      o.value = val;
      o.textContent = lbl;
      o.disabled = !!disabled;
      if (val === mode) o.selected = true;
      sel.append(o);
    });
    sel.onchange = () => markProxy({ proxy_mode: sel.value }, true);
    rMode.querySelector(".ctl").append(sel);
    card.append(rMode);

    if (mode === "system") {
      const rSys = document.createElement("div");
      rSys.className = "set-row";
      rSys.dataset.kw = "system proxy 시스템 프록시 설정";
      rSys.innerHTML = `<div class="lbl"><b></b><small></small></div><div class="ctl"></div>`;
      rSys.querySelector("b").textContent = t(windows ? "s_proxy_sys_open" : "s_proxy_linux");
      rSys.querySelector("small").textContent = t(windows ? "s_proxy_windows_d" : "s_proxy_linux_d");
      if (windows) {
        const b = document.createElement("button");
        b.className = "btn sm";
        b.textContent = t("open");
        b.onclick = () => BRRR.send("open_system_proxy");
        rSys.querySelector(".ctl").append(b);
      }
      card.append(rSys);
    } else if (mode === "manual") {
      const rProto = document.createElement("div");
      rProto.className = "set-row";
      rProto.dataset.kw = "proxy protocol http https socks5 socks4 프로토콜";
      rProto.innerHTML = `<div class="lbl"><b></b><small></small></div><div class="ctl"></div>`;
      rProto.querySelector("b").textContent = t("s_proxy_scheme");
      rProto.querySelector("small").textContent = t("s_proxy_scheme_d");
      const psel = document.createElement("select");
      psel.className = "input";
      const protocols = ["http", "https", "socks5", "socks4"];
      const scheme = S.proxy_scheme ?? "http";
      const choices = protocols.includes(scheme) ? protocols : [...protocols, scheme];
      choices.forEach(val => {
        const o = document.createElement("option");
        o.value = val;
        o.disabled = !protocols.includes(val);
        o.textContent = o.disabled ? t("s_proxy_invalid") : val.toUpperCase();
        if (val === scheme) o.selected = true;
        psel.append(o);
      });
      psel.onchange = () => markProxy({ proxy_scheme: psel.value }, false);
      rProto.querySelector(".ctl").append(psel);
      card.append(rProto);

      const rSrv = document.createElement("div");
      rSrv.className = "set-row";
      rSrv.dataset.kw = "proxy host port server address 서버 주소 포트";
      rSrv.innerHTML = `<div class="lbl"><b></b><small></small></div><div class="ctl" style="gap:6px"></div>`;
      rSrv.querySelector("b").textContent = t("s_proxy_server");
      rSrv.querySelector("small").textContent = t("s_proxy_server_d");
      const hostInp = document.createElement("input");
      hostInp.className = "input";
      hostInp.style.width = "190px";
      hostInp.placeholder = t("s_proxy_host_ph");
      hostInp.value = S.proxy_host || "";
      hostInp.onchange = () => markProxy({ proxy_host: hostInp.value.trim() }, false);
      const colon = document.createElement("span");
      colon.className = "muted";
      colon.textContent = ":";
      const portInp = document.createElement("input");
      portInp.className = "input";
      portInp.type = "number";
      portInp.min = "1";
      portInp.max = "65535";
      portInp.style.width = "88px";
      portInp.placeholder = t("s_proxy_port_ph");
      portInp.value = S.proxy_port || "";
      portInp.onchange = () => markProxy({ proxy_port: portInp.value.trim() }, false);
      rSrv.querySelector(".ctl").append(hostInp, colon, portInp);
      card.append(rSrv);
    } else if (supportsPac) {
      const rPac = document.createElement("div");
      rPac.className = "set-row";
      rPac.dataset.kw = "proxy pac script url 자동 구성";
      rPac.innerHTML = `<div class="lbl"><b></b><small></small></div><div class="ctl"></div>`;
      rPac.querySelector("b").textContent = t("s_proxy_pac_url");
      rPac.querySelector("small").textContent = t("s_proxy_pac_url_d");
      const pacInp = document.createElement("input");
      pacInp.className = "input";
      pacInp.style.width = "280px";
      pacInp.placeholder = "http://127.0.0.1:8080/proxy.pac";
      pacInp.value = S.proxy_pac_url || "";
      pacInp.onchange = () => markProxy({ proxy_pac_url: pacInp.value.trim() }, false);
      rPac.querySelector(".ctl").append(pacInp);
      card.append(rPac);
    }

    if (testable) {
      const rByp = document.createElement("div");
      rByp.className = "set-row";
      rByp.dataset.kw = "proxy bypass local exception 예외 주소";
      rByp.innerHTML = `<div class="lbl"><b></b><small></small></div><div class="ctl"></div>`;
      rByp.querySelector("b").textContent = t("s_proxy_bypass");
      rByp.querySelector("small").textContent = t("s_proxy_bypass_d");
      const bypInp = document.createElement("input");
      bypInp.className = "input";
      bypInp.style.width = "280px";
      bypInp.placeholder = "localhost;127.0.0.1;<local>";
      bypInp.value = S.proxy_bypass ?? "localhost;127.0.0.1;<local>";
      bypInp.onchange = () => markProxy({ proxy_bypass: bypInp.value.trim() }, false);
      rByp.querySelector(".ctl").append(bypInp);
      card.append(rByp);
    }

    if (testable || proxyDirty) {
      const rAct = document.createElement("div");
      rAct.className = "set-row";
      rAct.dataset.kw = "proxy test restart apply 연결 확인 재시작";
      rAct.innerHTML = `<div class="lbl"><small class="proxy-status"></small></div><div class="ctl" style="gap:8px"></div>`;
      const stEl = rAct.querySelector(".proxy-status");
      const renderStatus = () => {
        if (!proxyTestState) {
          stEl.style.color = "";
          stEl.textContent = t(proxyDirty ? "s_proxy_apply_hint" : "s_proxy_test_hint");
        } else if (proxyTestState.busy) {
          stEl.style.color = "";
          stEl.textContent = t("s_proxy_testing");
        } else if (proxyTestState.ok) {
          stEl.style.color = "var(--ok, #16a34a)";
          stEl.textContent = `${t("s_proxy_ok")} · ${proxyTestState.detail} (${proxyTestState.ms}ms)`;
        } else {
          stEl.style.color = "var(--danger, #dc2626)";
          stEl.textContent = `${t("s_proxy_fail")}: ${proxyTestState.error || ""}`;
        }
      };
      refreshStatus = renderStatus;
      renderStatus();
      const ctl = rAct.querySelector(".ctl");
      if (testable) {
        const testBtn = document.createElement("button");
        testBtn.className = "btn sm";
        testBtn.textContent = t("s_proxy_test");
        testBtn.onclick = async () => {
          // Read current input values even if user hasn't blurred yet.
          const inputs = card.querySelectorAll("input");
          if (mode === "manual" && inputs.length >= 2) {
            const h = inputs[0].value.trim(), pt = inputs[1].value.trim();
            if (h !== (S.proxy_host || "") || pt !== (S.proxy_port || "")) {
              markProxy({ proxy_host: h, proxy_port: pt }, false);
            }
          } else if (mode === "pac" && inputs.length >= 1) {
            const u = inputs[0].value.trim();
            if (u !== (S.proxy_pac_url || "")) markProxy({ proxy_pac_url: u }, false);
          }
          const request = { busy: true };
          proxyTestState = request;
          renderStatus();
          testBtn.disabled = true;
          try {
            const result = await BRRR.call("proxy_test", {
              mode,
              host: S.proxy_host || "",
              port: S.proxy_port || "",
              pac: S.proxy_pac_url || "",
            });
            if (proxyTestState === request) proxyTestState = result;
          } catch (e) {
            if (proxyTestState === request) proxyTestState = { ok: false, error: String(e) };
          }
          testBtn.disabled = false;
          renderStatus();
        };
        ctl.append(testBtn);
      }
      const restartBtn = document.createElement("button");
      restartBtn.className = "btn sm primary proxy-restart";
      if (!proxyDirty) restartBtn.style.display = "none";
      restartBtn.textContent = t("s_restart_now");
      restartBtn.onclick = () => BRRR.send("action", { name: "restart_browser" });
      ctl.append(restartBtn);
      card.append(rAct);
    }
  }

  function privacy(card) {
    {
      card.append(row({ type: "switch", key: "ad_blocking", label: "s_ad_blocking", desc: "s_ad_blocking_d", kw: "adblock easylist 광고 차단 애드블록" }));
      const allowRow = document.createElement("div");
      allowRow.className = "set-row";
      allowRow.dataset.kw = "adblock allowlist whitelist 광고 차단 예외 사이트 애드블록";
      allowRow.style.flexWrap = "wrap";
      allowRow.innerHTML = `<div class="lbl"><b></b><small></small></div><div class="ctl" style="flex-wrap:wrap;justify-content:flex-end"></div>`;
      allowRow.querySelector("b").textContent = t("s_adblock_allow");
      allowRow.querySelector("small").textContent = t("s_adblock_allow_d");
      const ctl = allowRow.querySelector(".ctl");
      const list = S.adblock_allowlist || [];
      if (!list.length) {
        const empty = document.createElement("span");
        empty.className = "muted";
        empty.style.fontSize = "12px";
        empty.textContent = t("s_adblock_allow_none");
        ctl.append(empty);
      } else {
        list.forEach((host) => {
          const chip = document.createElement("span");
          chip.className = "chip";
          chip.style.gap = "6px";
          const txt = document.createElement("span");
          txt.textContent = host;
          const x = document.createElement("button");
          x.className = "icon-btn";
          x.style.cssText = "width:18px;height:18px";
          x.innerHTML = ic("x", 12);
          x.title = t("remove");
          x.onclick = () => {
            const next = (S.adblock_allowlist || []).filter((h) => h !== host);
            set({ adblock_allowlist: next });
            build();
          };
          chip.append(txt, x);
          ctl.append(chip);
        });
      }
      card.append(allowRow);

      const customRow = document.createElement("div");
      customRow.className = "set-row";
      customRow.dataset.kw = "adblock custom element picker 직접 차단 광고 규칙 선택자";
      customRow.style.flexWrap = "wrap";
      customRow.innerHTML = `<div class="lbl"><b></b><small></small></div><div class="ctl" style="flex-wrap:wrap;justify-content:flex-end;max-width:440px"></div>`;
      customRow.querySelector("b").textContent = t("s_adblock_custom");
      customRow.querySelector("small").textContent = t("s_adblock_custom_d");
      const cctl = customRow.querySelector(".ctl");
      const rulesMap = S.adblock_custom_rules || {};
      const entries = [];
      Object.keys(rulesMap).sort().forEach((host) => {
        (rulesMap[host] || []).forEach((sel) => entries.push([host, sel]));
      });
      if (!entries.length) {
        const empty = document.createElement("span");
        empty.className = "muted";
        empty.style.fontSize = "12px";
        empty.textContent = t("s_adblock_custom_none");
        cctl.append(empty);
      } else {
        entries.forEach(([host, sel]) => {
          const chip = document.createElement("span");
          chip.className = "chip";
          chip.style.cssText = "gap:6px;max-width:260px";
          chip.title = `${host} · ${sel}`;
          const txt = document.createElement("span");
          txt.className = "ellipsis";
          txt.textContent = `${host} · ${sel}`;
          const x = document.createElement("button");
          x.className = "icon-btn";
          x.style.cssText = "width:18px;height:18px;flex:none";
          x.innerHTML = ic("x", 12);
          x.title = t("remove");
          x.onclick = () => {
            const next = Object.assign({}, S.adblock_custom_rules || {});
            const arr = (next[host] || []).filter((s) => s !== sel);
            if (arr.length) next[host] = arr;
            else delete next[host];
            set({ adblock_custom_rules: next });
            build();
          };
          chip.append(txt, x);
          cctl.append(chip);
        });
      }
      card.append(customRow);
    }
    card.append(row({ type: "button", label: "s_clear_history", btn: "remove", danger: true, kw: "history clear 방문 기록 삭제", fn: async () => { if (confirm(t("h_clear_confirm"))) { await BRRR.call("history_clear"); BRRR.flash(t("s_cleared")); } } }));
    card.append(row({ type: "button", label: "s_clear_data", btn: "remove", danger: true, kw: "cookies cache data clear 쿠키 캐시 기록 삭제", fn: () => BRRR.send("action", { name: "open_clear_data" }) }));
  }

  function video(card) {
    toolRow(card, { tool: "ytdlp", key: "ytdlp_path", label: "s_ytdlp", desc: "s_ytdlp_d", kw: "yt-dlp ytdlp youtube 유튜브 동영상", link: "https://github.com/yt-dlp/yt-dlp/releases/latest" });
    toolRow(card, { tool: "ffmpeg", key: "ffmpeg_path", label: "s_ffmpeg_path", desc: "s_ffmpeg_d", kw: "ffmpeg hls 동영상", link: "https://ffmpeg.org/download.html" });
    const n = document.createElement("div");
    n.className = "set-row";
    n.innerHTML = `<div class="lbl"><small></small></div>`;
    n.querySelector("small").textContent = t("media_note");
    card.append(n);
  }

  let UP = null, DEF = null, sysCard = null;
  function downloadStatus(u) {
    const percent = Math.round(Math.max(0, Math.min(1, u.progress || 0)) * 100);
    return t("up_downloading") + " · " + percent + "%";
  }

  function updateRows(card, u, rows = card) {
    // Build identity and the selected update feed can legitimately differ.
    const build = u.buildChannel || "beta";
    const channel = u.channel || S.update_channel || build;
    const switching = build !== channel;
    const pending = u.state === "downloading" || u.state === "ready";
    const keywords = "update version channel stable beta servo 업데이트 버전 채널 안정판 베타 更新 チャンネル 安定版 ベータ";
    const current = [t("up_current"), "v" + (u.current || ST.version || ""), t("up_" + build)].join(" · ");
    if (ST.private) {
      const note = document.createElement("div");
      note.className = "set-row update-row";
      note.dataset.kw = keywords;
      note.innerHTML = '<div class="lbl"><b></b><small></small></div>';
      note.querySelector("b").textContent = current;
      note.querySelector("small").textContent = t("up_private");
      rows.append(note);
      return;
    }
    const channelRow = document.createElement("div");
    channelRow.className = "set-row update-row";
    channelRow.dataset.kw = keywords;
    channelRow.innerHTML = `<div class="lbl"><b></b><small id="channel-hint"></small></div><div class="seg" role="group"></div>`;
    channelRow.querySelector("b").textContent = t("up_channel");
    const hint = channelRow.querySelector("small");
    const engine = ST.os === "windows" ? "WebView2" : "WebKitGTK";
    if (channel === "beta") {
      hint.textContent = t("up_beta_hint") + " " + t("up_profile_hint", { engine });
    } else {
      hint.textContent = t(switching ? "up_switch_stable" : "up_stable_hint");
    }
    if (!u.installing) {
      if (switching && u.state === "ready") {
        hint.textContent += " " + t("up_switch_ready", { action: t("up_restart_" + channel) });
      } else if (switching && u.state === "available") {
        hint.textContent += " " + t("up_switch_download");
      }
      if (pending) hint.textContent += " " + t("up_switch_cancel");
    }
    const group = channelRow.querySelector(".seg");
    group.setAttribute("aria-label", t("up_channel"));
    for (const target of ["stable", "beta"]) {
      const button = document.createElement("button");
      button.type = "button";
      button.textContent = t("up_" + target);
      button.classList.toggle("on", target === channel);
      button.setAttribute("aria-pressed", String(target === channel));
      button.setAttribute("aria-describedby", "channel-hint");
      button.dataset.channel = target;
      button.disabled = !!u.installing;
      button.onclick = () => {
        if (target === channel || u.installing) return;
        // Drop the previous feed's action immediately. The host checks the
        // chosen channel and publishes its status through the update event.
        UP = { current: u.current, buildChannel: build, channel: target, state: "checking", enabled: u.enabled };
        set({ update_channel: target });
        system(card);
        applySearch();
      };
      group.append(button);
    }
    rows.append(channelRow);

    const version = document.createElement("div");
    version.className = "set-row update-row update-version";
    version.dataset.kw = keywords;
    version.innerHTML = `<div class="lbl"><b></b><small role="status"></small></div><div class="ctl"></div>`;
    version.querySelector("b").textContent = current;
    const available = t(switching ? "up_target" : "up_available");
    const release = [t("up_" + channel), u.latest && "v" + u.latest].filter(Boolean).join(" · ");
    const state = {
      checking: t("up_checking"),
      uptodate: switching ? t("up_no_target", { channel: t("up_" + channel) }) : t("up_uptodate"),
      available: available + " · " + release,
      downloading: downloadStatus(u),
      ready: t("up_ready") + " · " + release,
      manual: [available, release, t("up_manual_d")].join(" · "),
      error: [t("up_error"), u.error].filter(Boolean).join(" · "),
    }[u.state] || (u.enabled === false ? t("up_dev") : "");
    version.querySelector("small").textContent = u.installing ? t("up_verifying") : state;
    const action = (label, command, primary = false) => {
      const button = document.createElement("button");
      button.className = "btn sm" + (primary ? " primary" : "");
      button.textContent = t(label);
      button.disabled = !!u.installing;
      button.onclick = () => {
        if (button.disabled || !button.isConnected) return;
        // Avoid duplicate requests while the next host status is in flight.
        button.disabled = true;
        BRRR.send(command);
        if (command === "update_page") button.disabled = false;
      };
      version.querySelector(".ctl").append(button);
      return button;
    };
    if (u.state === "ready") action(switching ? "up_restart_" + channel : "up_restart_long", "update_restart", true);
    else if (u.state === "available") action(switching ? "up_download_" + channel : "up_download", "update_download", true);
    else if (u.state === "manual") action("up_page", "update_page", true);
    action("up_check", "update_check").disabled = !!u.installing || u.state === "checking" || pending;
    rows.append(version);
    const auto = row({ type: "switch", key: "auto_update", label: "up_auto", desc: "up_auto_d", kw: "auto update 자동 업데이트" });
    auto.querySelector("input").disabled = !!u.installing;
    auto.querySelector("input").setAttribute("aria-label", t("up_auto"));
    rows.append(auto);
  }

  function system(card) {
    sysCard = card;
    const focusedChannel = card.contains(document.activeElement) && document.activeElement.dataset.channel;
    // Keep the complete height until all rows are ready. Focusing a control
    // mid-rebuild can force layout with the last row missing and clamp the
    // settings scroller before the new buttons have been painted.
    const rows = document.createDocumentFragment();
    updateRows(card, UP || {}, rows);
    // default browser
    const r3 = document.createElement("div");
    r3.className = "set-row";
    r3.dataset.kw = "default browser 기본 브라우저";
    r3.innerHTML = `<div class="lbl"><b></b><small></small></div><div class="ctl"></div>`;
    r3.querySelector("b").textContent = t("db_title");
    const isDef = DEF && DEF.isDefault;
    r3.querySelector("small").textContent = isDef ? t("db_is") : ST.os === "windows" ? `${t("db_not")} · ${t("db_hint")}` : t("db_not");
    if (!isDef) {
      const b = document.createElement("button");
      b.className = "btn sm primary";
      b.textContent = t("db_set");
      b.onclick = async () => {
        await BRRR.call("default_set");
        // Windows Settings is open; reflect the change when the user comes back.
        let n = 0;
        const poll = setInterval(async () => {
          DEF = await BRRR.call("default_status");
          if (DEF.isDefault || ++n > 60) { clearInterval(poll); system(card); applySearch(); }
        }, 2000);
      };
      r3.querySelector(".ctl").append(b);
    } else {
      const ok = document.createElement("span");
      ok.className = "tag-ok";
      ok.innerHTML = ic("check", 16);
      r3.querySelector(".ctl").append(ok);
    }
    rows.append(r3);
    card.replaceChildren(rows);
    if (focusedChannel) {
      card.querySelector('[data-channel="' + focusedChannel + '"]')?.focus({ preventScroll: true });
    }
  }

  BRRR.on("update", (u) => {
    if (ST.private) return;
    const prev = UP;
    UP = u;
    if (!sysCard) return;
    // Keep the channel selector usable while chunks arrive. Replacing a
    // button between pointer down and up can otherwise swallow cancellation.
    if (prev?.state === "downloading" && u.state === "downloading" &&
        !prev.installing && !u.installing && prev.channel === u.channel) {
      const label = sysCard.querySelector(".update-version small");
      const text = downloadStatus(u);
      if (label && label.textContent !== text) {
        delete label.dataset.orig;
        label.textContent = text;
        if ($("q").value) applySearch();
      }
      return;
    }
    system(sysCard);
    applySearch();
  });

  async function refreshTools() {
    const r = await BRRR.call("detect_tools");
    ST.tools = r;
    build();
  }

  function about(card) {
    [["s_version", ST.version, "version 버전"], ["s_webview", ST.engine + " " + (ST.webview || ""), "webview servo engine 엔진"], ["s_data", ST.dataDir, "data folder path 데이터 폴더"]].forEach(([k, v, kw]) => {
      const r = document.createElement("div");
      r.className = "set-row";
      r.dataset.kw = kw;
      r.innerHTML = `<div class="lbl"><b></b></div><div class="ctl"><span class="path" style="direction:ltr"></span></div>`;
      r.querySelector("b").textContent = t(k);
      r.querySelector(".path").textContent = v || "";
      card.append(r);
    });
  }

  // ---------------------------------------------------------------- search
  const escRe = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  function matchesTokens(text, tokens) {
    const low = text.toLowerCase();
    const compact = low.replace(/\s+/g, "");
    return tokens.every((tok) => low.includes(tok) || compact.includes(tok));
  }
  function collectText(el) {
    let txt = (el.textContent || "") + " " + (el.dataset.kw || "");
    el.querySelectorAll("input").forEach((i) => {
      if (i.value) txt += " " + i.value;
      if (i.placeholder) txt += " " + i.placeholder;
    });
    return txt;
  }
  function clearHighlights(root) {
    root.querySelectorAll("[data-orig]").forEach((el) => {
      el.textContent = el.dataset.orig;
      delete el.dataset.orig;
    });
  }
  function highlightLeaf(el, re) {
    if (!el || el.children.length > 0) return;
    const orig = el.dataset.orig != null ? el.dataset.orig : el.textContent;
    if (!orig) return;
    re.lastIndex = 0;
    if (!re.test(orig)) return;
    el.dataset.orig = orig;
    re.lastIndex = 0;
    const frag = document.createDocumentFragment();
    let last = 0, m;
    while ((m = re.exec(orig))) {
      if (!m[0]) break;
      if (m.index > last) frag.append(document.createTextNode(orig.slice(last, m.index)));
      const mark = document.createElement("mark");
      mark.className = "hl";
      mark.textContent = m[0];
      frag.append(mark);
      last = m.index + m[0].length;
    }
    if (last < orig.length) frag.append(document.createTextNode(orig.slice(last)));
    el.textContent = "";
    el.append(frag);
  }
  function buildHighlightRe(tokens) {
    const parts = tokens
      .slice()
      .sort((a, b) => b.length - a.length)
      .map((tok) => [...tok].map(escRe).join("\\s*"));
    return new RegExp(`(${parts.join("|")})`, "gi");
  }

  function applySearch(resetScroll) {
    const qInput = $("q");
    const raw = (qInput ? qInput.value : "").trim();
    const tokens = raw.toLowerCase().split(/\s+/).filter(Boolean);
    $("qclear").classList.toggle("hidden", !raw);

    const container = $("sections");
    const nav = $("nav");
    const oldEmpty = $("search-empty");
    if (oldEmpty) oldEmpty.remove();

    const hlRe = tokens.length ? buildHighlightRe(tokens) : null;
    let visibleSections = 0;

    container.querySelectorAll("section.section").forEach((sec) => {
      clearHighlights(sec);
      sec.querySelectorAll(".first-vis").forEach((el) => el.classList.remove("first-vis"));
      const id = sec.dataset.id;
      const navItem = nav.querySelector(`a[data-id="${id}"]`);
      const card = sec.querySelector(".set-card");

      if (!tokens.length) {
        sec.classList.remove("hidden");
        sec.querySelectorAll(".hidden").forEach((el) => {
          if (el.closest(".set-card") === card) el.classList.remove("hidden");
        });
        if (navItem) navItem.classList.remove("hidden");
        visibleSections++;
        return;
      }

      const titleSpan = sec.querySelector("h2 span");
      const secText = (titleSpan ? titleSpan.textContent : "") + " " + (sec.dataset.kw || "");
      const secMatch = matchesTokens(secText, tokens);
      let anyVisible = false;

      const thWrap = card.querySelector(".th-wrap");
      if (thWrap) {
        const preview = thWrap.querySelector(".th-preview");
        const seps = thWrap.querySelectorAll(".th-sep");
        if (secMatch) {
          anyVisible = true;
          thWrap.querySelectorAll(":scope > *").forEach((el) => el.classList.remove("hidden"));
        } else {
          seps.forEach((s) => s.classList.add("hidden"));
          const groupHit = {};
          thWrap.querySelectorAll(":scope > .th-presets, :scope > .th-row").forEach((item) => {
            const grp = item.dataset.thGroup;
            let txt = collectText(item);
            if (grp) {
              thWrap.querySelectorAll(`[data-th-follow="${grp}"]`).forEach((f) => { txt += " " + collectText(f); });
            }
            const hit = matchesTokens(txt, tokens);
            item.classList.toggle("hidden", !hit);
            if (grp) groupHit[grp] = hit;
            if (hit) anyVisible = true;
          });
          thWrap.querySelectorAll("[data-th-follow]").forEach((f) => {
            f.classList.toggle("hidden", !groupHit[f.dataset.thFollow]);
          });
          if (preview) preview.classList.toggle("hidden", !anyVisible);
        }
      } else {
        const grid = card.querySelector(":scope > .engines-grid");
        const rows = [...card.querySelectorAll(":scope > .set-row")];
        if (secMatch) {
          anyVisible = true;
          if (grid) grid.classList.remove("hidden");
          rows.forEach((r) => r.classList.remove("hidden"));
        } else {
          let gridVisible = false;
          if (grid) {
            gridVisible = matchesTokens(collectText(grid), tokens);
            grid.classList.toggle("hidden", !gridVisible);
            if (gridVisible) anyVisible = true;
          }
          let firstRowMarked = gridVisible;
          rows.forEach((r) => {
            const hit = matchesTokens(collectText(r), tokens);
            r.classList.toggle("hidden", !hit);
            if (hit) {
              anyVisible = true;
              if (!firstRowMarked) { r.classList.add("first-vis"); firstRowMarked = true; }
            }
          });
        }
      }

      sec.classList.toggle("hidden", !anyVisible);
      if (navItem) navItem.classList.toggle("hidden", !anyVisible);
      if (anyVisible) {
        visibleSections++;
        highlightLeaf(titleSpan, hlRe);
        sec.querySelectorAll(".set-row:not(.hidden) .lbl b, .set-row:not(.hidden) .lbl small, .th-row:not(.hidden) > .lbl, .th-wrap > .lbl:not(.hidden)").forEach((el) => {
          highlightLeaf(el, hlRe);
        });
      }
    });

    if (tokens.length && visibleSections === 0) {
      const empty = document.createElement("div");
      empty.id = "search-empty";
      empty.className = "empty";
      empty.innerHTML = `${ic("search", 40)}<div style="margin-bottom:14px"></div><button class="btn sm" type="button"></button>`;
      empty.querySelector("div").textContent = t("s_search_empty");
      const btn = empty.querySelector("button");
      btn.textContent = t("s_search_clear");
      btn.onclick = () => { $("q").value = ""; applySearch(true); $("q").focus(); };
      container.append(empty);
    }

    if (resetScroll) $("content").scrollTop = 0;
    spy();
  }

  function scrollToSection(id, smooth = true) {
    const section = $("sec-" + id);
    if (!section) return;
    const content = $("content");
    // Servo's scrollIntoView can place a heading behind the sticky search
    // bar. Measure it here so a wrapped toolbar is also accounted for.
    const toolbar = content.querySelector(".settings-topbar");
    const offset = toolbar.getBoundingClientRect().height + 10;
    const top = content.scrollTop + section.getBoundingClientRect().top - content.getBoundingClientRect().top - offset;
    if (smooth) content.scrollTo({ top, behavior: "smooth" });
    else content.scrollTop = top;
  }

  function build() {
    document.title = t("s_title");
    $("title").textContent = t("s_title");
    const nav = $("nav"), container = $("sections"), content = $("content");
    const scrollY = content.scrollTop;
    nav.innerHTML = "";
    container.innerHTML = "";
    bmCard = null;
    sysCard = null;
    // Features the engine on this OS doesn't have (passwords need Windows for now).
    SECTIONS.filter((sec) => !(sec.id === "passwords" && ST.passwords === false) && !(sec.id === "backup" && ST.os !== "windows")).forEach((sec) => {
      const a = document.createElement("a");
      a.innerHTML = `${ic(sec.icon, 16)}<span></span>`;
      a.querySelector("span").textContent = t(sec.title);
      a.dataset.id = sec.id;
      a.onclick = () => scrollToSection(sec.id);
      nav.append(a);
      const s = document.createElement("section");
      s.className = "section";
      s.id = "sec-" + sec.id;
      s.dataset.id = sec.id;
      if (sec.kw) s.dataset.kw = sec.kw;
      s.innerHTML = `<h2>${ic(sec.icon, 16)}<span></span></h2><div class="set-card"></div>`;
      s.querySelector("h2 span").textContent = t(sec.title);
      const card = s.querySelector(".set-card");
      sec.rows?.filter((r) => !r.when || r.when()).forEach((r) => card.append(row(r)));
      if (sec.custom) sec.custom(card);
      container.append(s);
    });
    content.scrollTop = scrollY;
    applySearch(false);
    if (location.hash && !build.done) scrollToSection(location.hash.slice(1), false);
    build.done = true;
  }

  function spy() {
    const content = $("content");
    let cur = null;
    SECTIONS.forEach((s) => {
      const el = document.getElementById("sec-" + s.id);
      if (!el || el.classList.contains("hidden")) return;
      if (cur === null || el.offsetTop - content.scrollTop < 140) cur = s.id;
    });
    $("nav").querySelectorAll("a").forEach((a) => a.classList.toggle("on", a.dataset.id === cur));
  }
  $("content").addEventListener("scroll", spy);

  $("q").addEventListener("input", () => applySearch(true));
  $("q").addEventListener("keydown", (e) => {
    if (e.key === "Escape" && $("q").value) {
      e.preventDefault();
      $("q").value = "";
      applySearch(true);
    }
  });
  $("qclear").onclick = () => {
    $("q").value = "";
    applySearch(true);
    $("q").focus();
  };
  document.addEventListener("keydown", (e) => {
    if (e.key === "/" && !e.ctrlKey && !e.altKey && !e.metaKey && !/^(INPUT|TEXTAREA|SELECT)$/.test((document.activeElement || {}).tagName)) {
      e.preventDefault();
      $("q").focus();
      $("q").select();
    }
  });

  BRRR.on("goto_section", (id) => {
    if ($("q").value) {
      $("q").value = "";
      applySearch(false);
    }
    scrollToSection(id);
  });
  BRRR.on("bookmarks", (b) => {
    BM = b;
    if (bmCard) {
      bookmarks(bmCard);
      applySearch(false);
    }
  });
  BRRR.on("settings", (s) => {
    const rebuild = s.language !== S.language
      || s.show_bookmark_bar !== S.show_bookmark_bar
      || JSON.stringify(s.adblock_allowlist || []) !== JSON.stringify(S.adblock_allowlist || [])
      || s.tab_sleep_on_pressure !== S.tab_sleep_on_pressure
      || JSON.stringify(s.tab_keep_awake_sites || []) !== JSON.stringify(S.tab_keep_awake_sites || [])
      || JSON.stringify(s.adblock_custom_rules || {}) !== JSON.stringify(S.adblock_custom_rules || {})
      || JSON.stringify(s.translate_always || []) !== JSON.stringify(S.translate_always || []);
    S = s;
    if (rebuild) build();
  });

  BRRR.call("get_state").then(async (st) => {
    ST = st;
    [UP, DEF, BM] = await Promise.all([
      st.private ? null : BRRR.call("update_status"),
      BRRR.call("default_status"),
      BRRR.call("get_bookmarks"),
    ]);
    S = st.settings;
    BRRR.applySettings(S);
    if (ST.os === "windows") {
      try { backupState = await BRRR.call("profile_backup_status"); } catch { backupState = null; }
    }
    document.title = t("s_title");
    build();
  });
})();
