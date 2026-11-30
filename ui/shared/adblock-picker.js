(() => {
  if (window.top !== window) return;
  if (typeof window.__rubStopAdPicker === "function") {
    window.__rubStopAdPicker();
  }

  const LANG = window.__rubPickerLang || "ko";
  const STRINGS = {
    ko: {
      hint: "차단할 광고 영역을 클릭하세요 · Esc 취소",
      ask: "이 항목을 광고로 차단할까요?",
      matches: "이 페이지에서 {n}개 요소 일치",
      invalid: "유효하지 않은 선택자입니다",
      tooBroad: "페이지 전체는 차단할 수 없어요",
      parent: "상위 영역",
      child: "하위 영역",
      preview: "미리보기",
      previewOn: "숨김 해제",
      block: "차단하기",
      repick: "다시 선택",
      cancel: "취소",
      selector: "CSS 선택자",
    },
    en: {
      hint: "Click an ad element to block · Esc to cancel",
      ask: "Block this element as an ad?",
      matches: "{n} matching element(s) on this page",
      invalid: "Invalid CSS selector",
      tooBroad: "Cannot block the entire page",
      parent: "Expand",
      child: "Narrow",
      preview: "Preview",
      previewOn: "Show again",
      block: "Block",
      repick: "Pick again",
      cancel: "Cancel",
      selector: "CSS selector",
    },
    ja: {
      hint: "ブロックする広告要素をクリック · Escでキャンセル",
      ask: "この要素を広告としてブロックしますか？",
      matches: "このページで {n} 件の要素が一致",
      invalid: "無効なCSSセレクターです",
      tooBroad: "ページ全体はブロックできません",
      parent: "親要素へ",
      child: "子要素へ",
      preview: "プレビュー",
      previewOn: "表示を戻す",
      block: "ブロック",
      repick: "選び直す",
      cancel: "キャンセル",
      selector: "CSSセレクター",
    },
  };
  const T = STRINGS[LANG] || STRINGS.ko;
  const msg = (k, p) => {
    let s = T[k] || STRINGS.en[k] || k;
    if (p) for (const key in p) s = s.replace("{" + key + "}", p[key]);
    return s;
  };

  window.__rubPickerActive = true;

  const escCss = (s) => {
    if (window.CSS && typeof CSS.escape === "function") return CSS.escape(s);
    return String(s).replace(/([^\w-])/g, "\\$1");
  };

  const isRootEl = (el) => !el || el === document.documentElement || el === document.body;
  const isPickerNode = (el) => !el || el === host || (el.hasAttribute && el.hasAttribute("data-rub-picker"));

  function looksRandom(s) {
    return !s || s.length > 48 || /[0-9]{6,}|[a-f0-9]{12,}/i.test(s) || /^[0-9]/.test(s);
  }

  function stableClasses(el) {
    if (!el || !el.classList) return [];
    return [...el.classList].filter((c) => {
      if (!c || c.length > 42) return false;
      if (/^(active|hover|focus|selected|open|show|hide|visible|hidden|is-|has-|js-)/i.test(c)) return false;
      if (/[0-9]{5,}|[a-f0-9]{10,}/i.test(c)) return false;
      return true;
    });
  }

  function countMatches(sel) {
    try {
      const list = document.querySelectorAll(sel);
      for (const n of list) {
        if (isRootEl(n)) return -2;
      }
      return list.length;
    } catch {
      return -1;
    }
  }

  function buildSelector(el) {
    if (isRootEl(el)) return "";
    const tag = el.tagName.toLowerCase();

    if (el.id && !looksRandom(el.id)) {
      const idSel = "#" + escCss(el.id);
      if (countMatches(idSel) === 1) return idSel;
    }

    if (tag === "iframe" || tag === "img") {
      const src = el.getAttribute("src") || "";
      try {
        const u = new URL(src, location.href);
        if (/^https?:$/.test(u.protocol)) {
          const frag = u.hostname + (u.pathname && u.pathname !== "/" ? u.pathname.slice(0, 48) : "");
          if (frag && frag.length >= 4) {
            const attrSel = `${tag}[src*="${frag.replace(/["\\]/g, "\\$&")}"]`;
            const cnt = countMatches(attrSel);
            if (cnt >= 1 && cnt <= 20) return attrSel;
          }
        }
      } catch {}
    }

    const classes = stableClasses(el);
    if (classes.length) {
      const clsSel = tag + classes.slice(0, 2).map((c) => "." + escCss(c)).join("");
      const cnt = countMatches(clsSel);
      if (cnt >= 1 && cnt <= 12) return clsSel;
    }

    if (el.id) {
      const idSel = "#" + escCss(el.id);
      if (countMatches(idSel) === 1) return idSel;
    }

    // Build a short ancestor path anchored at an ID or distinctive class.
    const parts = [];
    let cur = el;
    for (let depth = 0; cur && !isRootEl(cur) && depth < 5; depth++) {
      const ct = cur.tagName.toLowerCase();
      if (depth > 0 && cur.id && !looksRandom(cur.id)) {
        const anchor = "#" + escCss(cur.id);
        if (countMatches(anchor) === 1) {
          parts.unshift(anchor);
          break;
        }
      }
      const cls = stableClasses(cur);
      let part = ct + (cls.length ? "." + escCss(cls[0]) : "");
      const parent = cur.parentElement;
      if (parent) {
        const same = [...parent.children].filter((ch) => ch.tagName === cur.tagName);
        if (same.length > 1) {
          const idx = same.indexOf(cur) + 1;
          part += `:nth-of-type(${idx})`;
        }
      }
      parts.unshift(part);
      const candidate = parts.join(" > ");
      const cnt = countMatches(candidate);
      if (cnt >= 1 && cnt <= 6) return candidate;
      cur = parent;
    }
    return parts.join(" > ");
  }

  function describeEl(el) {
    if (!el || isRootEl(el)) return "";
    let s = el.tagName.toLowerCase();
    if (el.id) s += "#" + el.id.slice(0, 24);
    else if (el.classList && el.classList.length) s += "." + [...el.classList].slice(0, 2).join(".").slice(0, 32);
    const r = el.getBoundingClientRect();
    if (r.width > 0 && r.height > 0) s += ` (${Math.round(r.width)}×${Math.round(r.height)})`;
    return s;
  }

  // ---------------------------------------------------------------- UI (closed Shadow DOM)
  const host = document.createElement("div");
  host.setAttribute("data-rub-picker", "");
  host.style.cssText = "all:initial!important;position:fixed!important;inset:0!important;width:100%!important;height:100%!important;margin:0!important;padding:0!important;border:0!important;background:transparent!important;pointer-events:none!important;z-index:2147483647!important";
  const shadow = host.attachShadow({ mode: "closed" });

  const style = document.createElement("style");
  style.textContent = `
    * { box-sizing: border-box; font-family: "Pretendard", "Segoe UI", "Malgun Gothic", system-ui, sans-serif; }
    .capture { position: fixed; inset: 0; cursor: crosshair; pointer-events: auto; background: transparent; }
    .capture.off { pointer-events: none; cursor: default; }
    .boxes { position: fixed; inset: 0; pointer-events: none; overflow: hidden; }
    .hl { position: fixed; border: 2px solid #e5484d; background: rgba(229, 72, 77, .22); border-radius: 4px; pointer-events: none; transition: left .04s, top .04s, width .04s, height .04s; box-shadow: 0 0 0 1px rgba(255,255,255,.35) inset; }
    .hl.confirm { border-style: dashed; background: rgba(229, 72, 77, .26); }
    .pill { position: fixed; top: 14px; left: 50%; transform: translateX(-50%); display: flex; align-items: center; gap: 10px; padding: 8px 14px; border-radius: 22px; background: rgba(24, 26, 31, .94); color: #f3f4f6; border: 1px solid rgba(255,255,255,.14); box-shadow: 0 8px 28px rgba(0,0,0,.38); font-size: 13px; pointer-events: auto; max-width: calc(100vw - 24px); }
    .pill .tag { font-family: Consolas, monospace; font-size: 11.5px; color: #ff8b8f; max-width: 260px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .pill button { border: 1px solid rgba(255,255,255,.22); background: rgba(255,255,255,.08); color: #fff; border-radius: 12px; height: 24px; padding: 0 10px; font-size: 12px; cursor: pointer; }
    .pill button:hover { background: rgba(255,255,255,.16); }
    .card { position: fixed; right: 20px; bottom: 20px; width: min(390px, calc(100vw - 32px)); background: #1e2026; color: #eceef2; border: 1px solid rgba(255,255,255,.14); border-radius: 14px; box-shadow: 0 14px 40px rgba(0,0,0,.5); padding: 15px 16px; pointer-events: auto; display: none; flex-direction: column; gap: 11px; }
    .card.open { display: flex; }
    .card.top { bottom: auto; top: 20px; }
    .card-head { display: flex; align-items: center; gap: 9px; font-size: 14px; font-weight: 700; }
    .card-head .ico { width: 28px; height: 28px; border-radius: 8px; background: rgba(229, 72, 77, .18); color: #ff6b70; display: flex; align-items: center; justify-content: center; flex: none; }
    .meta { font-size: 12px; color: #a7aeb8; }
    .meta.err { color: #ff7b80; }
    .sel-wrap { display: flex; flex-direction: column; gap: 5px; }
    .sel-wrap label { font-size: 11.5px; color: #9aa2ad; }
    .sel-input { width: 100%; height: 32px; padding: 0 10px; border-radius: 8px; border: 1px solid rgba(255,255,255,.16); background: #14161a; color: #f3f4f6; font-family: Consolas, "Cascadia Mono", monospace; font-size: 12px; outline: none; }
    .sel-input:focus { border-color: #2ec5b1; }
    .tools { display: flex; gap: 6px; flex-wrap: wrap; }
    .btn { height: 30px; padding: 0 11px; border-radius: 8px; border: 1px solid rgba(255,255,255,.16); background: rgba(255,255,255,.06); color: #eceef2; font-size: 12px; font-weight: 500; cursor: pointer; display: inline-flex; align-items: center; gap: 5px; }
    .btn:hover:not(:disabled) { background: rgba(255,255,255,.13); }
    .btn:disabled { opacity: .38; cursor: default; }
    .btn.on { background: rgba(46, 197, 177, .2); border-color: #2ec5b1; color: #7ce8da; }
    .btn.danger { background: #e5484d; border-color: #e5484d; color: #fff; font-weight: 600; }
    .btn.danger:hover:not(:disabled) { background: #f0555a; }
    .foot { display: flex; justify-content: flex-end; gap: 7px; padding-top: 2px; }
  `;

  const capture = document.createElement("div");
  capture.className = "capture";
  const boxes = document.createElement("div");
  boxes.className = "boxes";

  const pill = document.createElement("div");
  pill.className = "pill";
  pill.innerHTML = `<span class="hint"></span><span class="tag"></span><button type="button"></button>`;
  pill.querySelector(".hint").textContent = msg("hint");
  const pillTag = pill.querySelector(".tag");
  const pillCancel = pill.querySelector("button");
  pillCancel.textContent = msg("cancel");

  const card = document.createElement("div");
  card.className = "card";
  card.innerHTML = `
    <div class="card-head">
      <div class="ico"><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3l7.5 3v5.5c0 4.7-3.2 8.3-7.5 9.5-4.3-1.2-7.5-4.8-7.5-9.5V6z"/><path d="M9 12l2 2 4-4"/></svg></div>
      <span class="ask"></span>
    </div>
    <div class="meta"></div>
    <div class="tools">
      <button type="button" class="btn" data-a="parent"></button>
      <button type="button" class="btn" data-a="child"></button>
      <button type="button" class="btn" data-a="preview"></button>
    </div>
    <div class="sel-wrap">
      <label></label>
      <input class="sel-input" spellcheck="false" autocomplete="off">
    </div>
    <div class="foot">
      <button type="button" class="btn" data-a="cancel"></button>
      <button type="button" class="btn" data-a="repick"></button>
      <button type="button" class="btn danger" data-a="block"></button>
    </div>
  `;
  card.querySelector(".ask").textContent = msg("ask");
  card.querySelector(".sel-wrap label").textContent = msg("selector");
  const metaEl = card.querySelector(".meta");
  const selInput = card.querySelector(".sel-input");
  const btnParent = card.querySelector('[data-a="parent"]');
  const btnChild = card.querySelector('[data-a="child"]');
  const btnPreview = card.querySelector('[data-a="preview"]');
  const btnCancel = card.querySelector('[data-a="cancel"]');
  const btnRepick = card.querySelector('[data-a="repick"]');
  const btnBlock = card.querySelector('[data-a="block"]');
  btnParent.textContent = "▲ " + msg("parent");
  btnChild.textContent = "▼ " + msg("child");
  btnPreview.textContent = msg("preview");
  btnCancel.textContent = msg("cancel");
  btnRepick.textContent = msg("repick");
  btnBlock.textContent = msg("block");

  shadow.append(style, capture, boxes, pill, card);
  if (host.showPopover) host.setAttribute("popover", "manual");
  (document.documentElement || document.body).append(host);
  if (host.showPopover) {
    try { host.showPopover(); } catch { host.removeAttribute("popover"); }
  }

  let mode = "pick"; // "pick" | "confirm"
  let hovered = null;
  let picked = null;
  let pickStack = [];
  let previewOn = false;
  let previewStyle = null;

  function clearPreview() {
    previewOn = false;
    if (previewStyle) { previewStyle.remove(); previewStyle = null; }
    btnPreview.classList.remove("on");
    btnPreview.textContent = msg("preview");
  }

  function applyPreview(sel) {
    if (!previewOn) return;
    if (!previewStyle) {
      previewStyle = document.createElement("style");
      previewStyle.id = "rub-custom-adblock-preview";
      (document.head || document.documentElement).appendChild(previewStyle);
    }
    const cnt = countMatches(sel);
    previewStyle.textContent = cnt > 0 ? `${sel} { display: none !important; }` : "";
  }

  function renderBoxes(els, isConfirm) {
    boxes.textContent = "";
    if (previewOn) return;
    const max = Math.min(els.length, 40);
    for (let i = 0; i < max; i++) {
      const r = els[i].getBoundingClientRect();
      if (r.width <= 0 && r.height <= 0) continue;
      const b = document.createElement("div");
      b.className = "hl" + (isConfirm ? " confirm" : "");
      b.style.left = r.left + "px";
      b.style.top = r.top + "px";
      b.style.width = r.width + "px";
      b.style.height = r.height + "px";
      boxes.append(b);
    }
  }

  function elementAt(x, y) {
    capture.style.pointerEvents = "none";
    const el = document.elementFromPoint(x, y);
    capture.style.pointerEvents = mode === "pick" ? "auto" : "none";
    if (!el || isRootEl(el) || isPickerNode(el)) return null;
    return el;
  }

  function refreshConfirm() {
    const sel = selInput.value.trim();
    const cnt = sel ? countMatches(sel) : -1;
    btnParent.disabled = !picked || isRootEl(picked.parentElement);
    btnChild.disabled = pickStack.length === 0;
    if (cnt === -2) {
      metaEl.textContent = msg("tooBroad");
      metaEl.className = "meta err";
      btnBlock.disabled = true;
      btnPreview.disabled = true;
      renderBoxes([], true);
    } else if (cnt <= 0) {
      metaEl.textContent = msg("invalid");
      metaEl.className = "meta err";
      btnBlock.disabled = true;
      btnPreview.disabled = true;
      renderBoxes([], true);
    } else {
      metaEl.textContent = msg("matches", { n: cnt });
      metaEl.className = "meta";
      btnBlock.disabled = false;
      btnPreview.disabled = false;
      try {
        renderBoxes([...document.querySelectorAll(sel)], true);
      } catch {
        renderBoxes([], true);
      }
    }
    if (previewOn) applyPreview(sel);
  }

  function enterPick() {
    clearPreview();
    mode = "pick";
    picked = null;
    pickStack = [];
    capture.classList.remove("off");
    capture.style.pointerEvents = "auto";
    pill.style.display = "flex";
    card.classList.remove("open");
    pillTag.textContent = "";
    renderBoxes([], false);
  }

  function enterConfirm(el) {
    mode = "confirm";
    picked = el;
    pickStack = [];
    capture.classList.add("off");
    capture.style.pointerEvents = "none";
    pill.style.display = "none";
    const r = el.getBoundingClientRect();
    card.classList.toggle("top", r.bottom > innerHeight - 240 && r.right > innerWidth - 420);
    card.classList.add("open");
    selInput.value = buildSelector(el);
    refreshConfirm();
  }

  function cleanup() {
    clearPreview();
    window.__rubPickerActive = false;
    delete window.__rubStopAdPicker;
    window.removeEventListener("keydown", onKey, true);
    window.removeEventListener("scroll", onViewport, true);
    window.removeEventListener("resize", onViewport, true);
    window.removeEventListener("pagehide", cleanup, true);
    host.remove();
  }
  window.__rubStopAdPicker = cleanup;

  function onViewport() {
    if (mode === "pick" && hovered && hovered.isConnected) renderBoxes([hovered], false);
    else if (mode === "confirm") refreshConfirm();
  }

  function onKey(e) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      cleanup();
    } else if (e.key === "Enter" && mode === "confirm" && !btnBlock.disabled && shadow.activeElement !== selInput) {
      e.preventDefault();
      e.stopPropagation();
      btnBlock.click();
    }
  }

  capture.addEventListener("mousemove", (e) => {
    if (mode !== "pick") return;
    const el = elementAt(e.clientX, e.clientY);
    hovered = el;
    if (el) {
      pillTag.textContent = describeEl(el);
      renderBoxes([el], false);
    } else {
      pillTag.textContent = "";
      renderBoxes([], false);
    }
  });

  capture.addEventListener("wheel", (e) => {
    if (mode !== "pick") return;
    e.preventDefault();
    window.scrollBy(e.deltaX, e.deltaY);
    const el = elementAt(e.clientX, e.clientY);
    hovered = el;
    renderBoxes(el ? [el] : [], false);
  }, { passive: false });

  capture.addEventListener("mousedown", (e) => {
    if (mode !== "pick") return;
    e.preventDefault();
    e.stopPropagation();
    if (e.button === 2) { cleanup(); return; }
    if (e.button !== 0) return;
    const el = elementAt(e.clientX, e.clientY);
    if (el) enterConfirm(el);
  });

  capture.addEventListener("contextmenu", (e) => {
    e.preventDefault();
    e.stopPropagation();
  });

  pillCancel.onclick = cleanup;
  btnCancel.onclick = cleanup;
  btnRepick.onclick = enterPick;

  btnParent.onclick = () => {
    if (!picked || isRootEl(picked.parentElement)) return;
    pickStack.push(picked);
    picked = picked.parentElement;
    selInput.value = buildSelector(picked);
    refreshConfirm();
  };

  btnChild.onclick = () => {
    if (!pickStack.length) return;
    picked = pickStack.pop();
    selInput.value = buildSelector(picked);
    refreshConfirm();
  };

  btnPreview.onclick = () => {
    const sel = selInput.value.trim();
    if (!sel || countMatches(sel) <= 0) return;
    previewOn = !previewOn;
    btnPreview.classList.toggle("on", previewOn);
    btnPreview.textContent = previewOn ? msg("previewOn") : msg("preview");
    if (previewOn) {
      applyPreview(sel);
      renderBoxes([], true);
    } else {
      clearPreview();
      refreshConfirm();
    }
  };

  selInput.addEventListener("input", refreshConfirm);
  selInput.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !btnBlock.disabled) {
      e.preventDefault();
      btnBlock.click();
    }
  });

  btnBlock.onclick = () => {
    const sel = selInput.value.trim();
    if (!sel || countMatches(sel) <= 0) return;
    cleanup();
    // Apply immediately in DOM so there is zero visual delay while host persists the rule.
    try {
      let st = document.getElementById("rub-custom-adblock");
      if (!st) {
        st = document.createElement("style");
        st.id = "rub-custom-adblock";
        (document.head || document.documentElement).appendChild(st);
      }
      st.textContent = (st.textContent ? st.textContent + "\n" : "") + `${sel} { display: none !important; }`;
    } catch {}
    if (typeof __rubInput === "function") {
      __rubInput(JSON.stringify({ type: "adblock_add_rule", selector: sel }));
    }
  };

  window.addEventListener("keydown", onKey, true);
  window.addEventListener("scroll", onViewport, true);
  window.addEventListener("resize", onViewport, true);
  window.addEventListener("pagehide", cleanup, true);
})();
