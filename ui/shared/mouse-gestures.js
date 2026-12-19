(() => {
  if (window.__rubGesturesInstalled) return;
  window.__rubGesturesInstalled = true;
  const isTop = window.top === window;
  const sendInput = (action) => {
    if (typeof __rubSend === "function") __rubSend(action);
    else if (typeof __rubInput === "function") __rubInput(action);
  };
  const hasSender = () => typeof __rubSend === "function" || typeof __rubInput === "function";
  const isEnabled = () => (typeof __rubGestEnabled === "boolean" ? __rubGestEnabled : !!window.__rubGesturesEnabled);
  const getLang = () => (typeof __rubGestLang === "string" ? __rubGestLang : (window.__rubGestureLanguage || "en"));
  const isPickerActive = () => !!window.__rubPickerActive || !!document.querySelector("[data-rub-picker]");

  window.addEventListener("pointerdown", (e) => {
    if (e.isTrusted && hasSender()) sendInput("popup_owner_click");
  }, true);
  // Attach non-passive wheel listener only while Ctrl is held so normal scrolling stays on the GPU compositor thread.
  const onCtrlWheel = (e) => {
    if (!e.isTrusted || !e.ctrlKey || !e.deltaY || !e.cancelable || !hasSender()) return;
    e.preventDefault();
    sendInput(e.deltaY < 0 ? "zoom_in" : "zoom_out");
  };
  let wheelArmed = false;
  const setWheelArmed = (on) => {
    if (on === wheelArmed) return;
    wheelArmed = on;
    if (on) window.addEventListener("wheel", onCtrlWheel, { capture: true, passive: false });
    else window.removeEventListener("wheel", onCtrlWheel, true);
  };
  window.addEventListener("keydown", (e) => { if (e.key === "Control") setWheelArmed(true); }, true);
  window.addEventListener("keyup", (e) => { if (e.key === "Control") setWheelArmed(false); }, true);
  window.addEventListener("blur", () => setWheelArmed(false));
  // Notify host when middle-clicking or Ctrl-clicking a link so it opens in a background tab.
  const markBgLink = (e) => {
    if (!e.isTrusted || !hasSender()) return;
    const link = e.target && e.target.closest && e.target.closest("a[href], area[href]");
    if (!link) return;
    if (e.button === 1 || (e.button === 0 && e.ctrlKey && !e.shiftKey && !e.altKey)) {
      sendInput("link_bg");
    }
  };
  window.addEventListener("mousedown", markBgLink, true);
  window.addEventListener("auxclick", markBgLink, true);

  if (!/^https?:$/.test(location.protocol)) return;
  if (location.origin === "https://rub.invalid") return;

  // Chromium-style subtle link hover URL preview pill (closed shadow DOM).
  let statusHost = null, statusBox = null, statusUrl = "", statusRight = false;
  function ensureStatus() {
    if (statusHost && statusHost.isConnected) return statusBox;
    statusHost = document.createElement("div");
    statusHost.setAttribute("data-rub-status", "");
    statusHost.setAttribute("aria-hidden", "true");
    statusHost.style.cssText = "all:initial!important;position:fixed!important;left:0!important;right:0!important;bottom:0!important;height:0!important;overflow:visible!important;pointer-events:none!important;z-index:2147483646!important";
    const sh = statusHost.attachShadow({ mode: "closed" });
    statusBox = document.createElement("div");
    statusBox.style.cssText = "position:fixed;bottom:0;left:0;max-width:56vw;padding:3px 9px;border-radius:0 6px 0 0;background:rgba(28,31,36,.88);color:#f3f4f6;font:12px/1.35 system-ui,-apple-system,sans-serif;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;box-shadow:0 1px 6px rgba(0,0,0,.25);opacity:0;transition:opacity .08s ease;pointer-events:none";
    sh.append(statusBox);
    (document.documentElement || document.body)?.append(statusHost);
    return statusBox;
  }
  function updateStatus(url, clientX, clientY) {
    if (!url || /^javascript:/i.test(url)) {
      if (statusBox) statusBox.style.opacity = "0";
      statusUrl = "";
      return;
    }
    const box = ensureStatus();
    if (!box) return;
    if (statusUrl !== url) {
      statusUrl = url;
      box.textContent = url.length > 260 ? url.slice(0, 260) + "…" : url;
    }
    const nearBottomLeft = clientY > innerHeight - 54 && clientX < innerWidth * 0.6;
    if (nearBottomLeft !== statusRight) {
      statusRight = nearBottomLeft;
      box.style.left = nearBottomLeft ? "auto" : "0";
      box.style.right = nearBottomLeft ? "0" : "auto";
      box.style.borderRadius = nearBottomLeft ? "6px 0 0 0" : "0 6px 0 0";
    }
    box.style.opacity = "1";
  }
  window.addEventListener("mouseover", (e) => {
    if (!isTop) return;
    const a = e.target && e.target.closest && e.target.closest("a[href], area[href]");
    updateStatus(a ? a.href : "", e.clientX, e.clientY);
  }, true);
  window.addEventListener("mouseout", (e) => {
    if (!isTop || !statusUrl) return;
    const rel = e.relatedTarget && e.relatedTarget.closest && e.relatedTarget.closest("a[href], area[href]");
    if (!rel) updateStatus("", 0, 0);
  }, true);
  window.addEventListener("scroll", () => { if (isTop && statusUrl) updateStatus("", 0, 0); }, true);

  const actions = {
    L: "back", R: "forward", U: "top", D: "bottom",
    UD: "reload", DR: "close_tab", DU: "new_tab",
    RL: "reopen_tab", LU: "prev_tab", RU: "next_tab",
  };
  const pictures = { L: "←", R: "→", U: "↑", D: "↓" };
  const labels = {
    ko: { back: "뒤로", forward: "앞으로", top: "페이지 맨 위", bottom: "페이지 맨 아래",
      reload: "새로고침", close_tab: "탭 닫기", new_tab: "새 탭", reopen_tab: "닫은 탭 다시 열기",
      prev_tab: "이전 탭", next_tab: "다음 탭", unknown: "인식되지 않은 제스처" },
    en: { back: "Back", forward: "Forward", top: "Top of page", bottom: "Bottom of page",
      reload: "Reload", close_tab: "Close tab", new_tab: "New tab", reopen_tab: "Reopen closed tab",
      prev_tab: "Previous tab", next_tab: "Next tab", unknown: "Unrecognized gesture" },
    ja: { back: "戻る", forward: "進む", top: "ページ先頭", bottom: "ページ末尾",
      reload: "再読み込み", close_tab: "タブを閉じる", new_tab: "新しいタブ", reopen_tab: "閉じたタブを開く",
      prev_tab: "前のタブ", next_tab: "次のタブ", unknown: "認識できないジェスチャー" },
  };
  let drag = null;
  let menuUntil = 0;

  function stop() {
    drag?.overlay?.remove();
    drag = null;
  }

  function openOverlay() {
    const host = document.createElement("div");
    host.setAttribute("data-rub-gesture", "");
    host.setAttribute("aria-hidden", "true");
    host.style.cssText = "all:initial!important;position:fixed!important;inset:0!important;width:100%!important;height:100%!important;max-width:none!important;max-height:none!important;margin:0!important;padding:0!important;border:0!important;overflow:hidden!important;background:transparent!important;pointer-events:none!important;z-index:2147483647!important";
    const shadow = host.attachShadow({ mode: "closed" });
    const canvas = document.createElement("canvas");
    const label = document.createElement("div");
    const ratio = Math.min(window.devicePixelRatio || 1, 2);
    canvas.width = Math.ceil(innerWidth * ratio);
    canvas.height = Math.ceil(innerHeight * ratio);
    canvas.style.cssText = "display:block;width:100%;height:100%";
    label.style.cssText = "position:absolute;bottom:32px;left:50%;transform:translateX(-50%);padding:9px 16px;border:1px solid #ffffff38;border-radius:10px;background:#21172eee;color:#fff;font:600 15px system-ui,sans-serif;white-space:nowrap;box-shadow:0 3px 18px #0007";
    shadow.append(canvas, label);
    if (host.showPopover) host.setAttribute("popover", "manual");
    (document.fullscreenElement || document.documentElement).append(host);
    if (host.showPopover) {
      try { host.showPopover(); } catch { host.removeAttribute("popover"); }
    }
    const pen = canvas.getContext("2d");
    if (pen) {
      pen.scale(ratio, ratio);
      pen.lineCap = "round";
    }
    Object.assign(drag, { overlay: host, pen, label });
  }

  function paint(e) {
    if (!drag.overlay) {
      if (Math.hypot(e.clientX - drag.prevX, e.clientY - drag.prevY) < 8) return;
      openOverlay();
    }
    const { pen, label, prevX, prevY, path } = drag;
    if (pen) {
      pen.beginPath();
      pen.moveTo(prevX, prevY);
      pen.lineTo(e.clientX, e.clientY);
      pen.lineWidth = 7;
      pen.strokeStyle = "#2d1745";
      pen.stroke();
      pen.lineWidth = 4;
      pen.strokeStyle = "#c5a4ff";
      pen.stroke();
    }
    drag.prevX = e.clientX;
    drag.prevY = e.clientY;
    const text = labels[getLang()] || labels.en;
    const arrows = [...path].map((direction) => pictures[direction]).join(" ");
    label.textContent = arrows ? arrows + "   " + (text[actions[path]] || text.unknown) : "";
    label.hidden = !arrows;
  }

  function record(e, isFinal) {
    const x = e.clientX - drag.x;
    const y = e.clientY - drag.y;
    const horizontal = Math.abs(x);
    const vertical = Math.abs(y);
    const dist = Math.max(horizontal, vertical);
    if (isFinal && !drag.path) {
      if (dist < 20) return;
    } else if (dist < 24 || Math.min(horizontal, vertical) * 1.15 > dist) {
      return;
    }
    const dir = horizontal >= vertical ? (x < 0 ? "L" : "R") : (y < 0 ? "U" : "D");
    if (drag.path.at(-1) !== dir && drag.path.length < 3) drag.path += dir;
    drag.x = e.clientX;
    drag.y = e.clientY;
  }

  window.addEventListener("mousedown", (e) => {
    if (isPickerActive() || !e.isTrusted || e.button !== 2) return;
    menuUntil = 0;
    stop();
    if (isEnabled() && (e.buttons & 2)) {
      drag = { x: e.clientX, y: e.clientY, prevX: e.clientX, prevY: e.clientY, path: "" };
    }
  }, true);
  window.addEventListener("mousemove", (e) => {
    if (!e.isTrusted || !drag) return;
    if (!(e.buttons & 2) || !isEnabled()) stop();
    else {
      record(e, false);
      paint(e);
    }
  }, true);
  window.addEventListener("mouseup", (e) => {
    if (!e.isTrusted || e.button !== 2 || !drag) return;
    record(e, true);
    const drew = !!drag.overlay;
    const action = actions[drag.path];
    stop();
    if (drew) menuUntil = performance.now() + 500;
    if (!isEnabled() || !action || !hasSender()) return;
    menuUntil = performance.now() + 500;
    if (action === "top" || action === "bottom") {
      const scroller = document.scrollingElement || document.documentElement || document.body;
      window.scrollTo({ top: action === "top" ? 0 : (scroller ? scroller.scrollHeight : 0) });
    } else {
      sendInput(action);
    }
  }, true);
  window.addEventListener("contextmenu", (e) => {
    if (e.isTrusted && performance.now() < menuUntil) {
      e.preventDefault();
      e.stopImmediatePropagation();
      menuUntil = 0;
    }
  }, true);
  window.addEventListener("keydown", (e) => { if (e.isTrusted && e.key === "Escape") stop(); }, true);
  window.addEventListener("blur", () => { stop(); if (statusUrl) updateStatus("", 0, 0); });
  window.addEventListener("resize", stop);
})();
