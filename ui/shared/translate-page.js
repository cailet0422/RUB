(() => {
  if (window.__rubTranslateInstalled) return;
  window.__rubTranslateInstalled = true;

  const SKIP_TAGS = new Set([
    "SCRIPT", "STYLE", "NOSCRIPT", "CODE", "PRE", "KBD", "SAMP", "VAR",
    "SVG", "MATH", "TEXTAREA", "INPUT", "SELECT", "OPTION", "CANVAS", "IFRAME",
  ]);

  let active = false;
  let session = 0;
  let cfg = { target: "ko", engine: "google", token: "" };
  let reqSeq = 0;
  const pending = new Map();
  const origMap = new Map(); // Text node -> original string
  let origTitle = null;
  let observer = null;
  let mutating = false;
  let mutTimer = null;
  let pendingNodes = new Set();
  let inflight = 0;
  let queue = [];

  function sendHost(obj) {
    const payload = JSON.stringify(Object.assign({ token: cfg.token }, obj));
    if (typeof __rubInput === "function") {
      __rubInput(payload);
    } else if (window.ipc && typeof window.ipc.postMessage === "function") {
      window.ipc.postMessage(payload);
    }
  }

  function isSkippedEl(el) {
    let cur = el;
    while (cur && cur.nodeType === 1) {
      if (SKIP_TAGS.has(cur.tagName)) return true;
      if (cur.getAttribute("translate") === "no" || cur.classList.contains("notranslate")) return true;
      if (cur.isContentEditable) return true;
      if (cur.hasAttribute("data-rub-picker") || cur.hasAttribute("data-rub-status") || cur.hasAttribute("data-rub-gesture")) return true;
      cur = cur.parentElement;
    }
    return false;
  }

  function looksAlreadyTarget(text, target) {
    const letters = text.replace(/[\s\d\p{P}\p{S}]+/gu, "");
    if (!letters) return true;
    const len = letters.length;
    if (target === "ko") {
      const m = letters.match(/[\uAC00-\uD7A3\u1100-\u11FF\u3130-\u318F]/g);
      return !!(m && m.length / len > 0.55);
    }
    if (target === "ja") {
      const m = letters.match(/[\u3040-\u30FF]/g);
      return !!(m && m.length / len > 0.25);
    }
    if (target === "zh-CN" || target === "zh-TW") {
      const han = letters.match(/[\u4E00-\u9FFF]/g);
      const kana = letters.match(/[\u3040-\u30FF]/g);
      return !!(han && !kana && han.length / len > 0.6);
    }
    if (target === "ru") {
      const m = letters.match(/[\u0400-\u04FF]/g);
      return !!(m && m.length / len > 0.6);
    }
    if (target === "th") {
      const m = letters.match(/[\u0E00-\u0E7F]/g);
      return !!(m && m.length / len > 0.6);
    }
    return false;
  }

  function shouldTranslate(text) {
    const trimmed = text.trim();
    if (trimmed.length < 2) return false;
    if (/^(https?:\/\/|www\.|mailto:|\S+@\S+\.\S+)/i.test(trimmed)) return false;
    if (!/[\p{L}]/u.test(trimmed)) return false;
    if (looksAlreadyTarget(trimmed, cfg.target)) return false;
    return true;
  }

  function collectTextNodes(root) {
    const out = [];
    if (!root) return out;
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    let n;
    while ((n = walker.nextNode())) {
      if (origMap.has(n)) continue;
      const p = n.parentElement;
      if (!p || isSkippedEl(p)) continue;
      if (!shouldTranslate(n.nodeValue || "")) continue;
      out.push(n);
    }
    return out;
  }

  function inViewport(node) {
    const el = node.parentElement;
    if (!el) return false;
    const r = el.getBoundingClientRect();
    if (r.width === 0 && r.height === 0) return false;
    return r.bottom >= -150 && r.top <= innerHeight + 250;
  }

  function enqueueNodes(nodes) {
    if (!nodes.length) return;
    const vis = [], rest = [];
    for (const n of nodes) {
      if (inViewport(n)) vis.push(n);
      else rest.push(n);
    }
    const ordered = vis.concat(rest);
    let batch = [];
    let chars = 0;
    for (const n of ordered) {
      const raw = n.nodeValue || "";
      const m = /^(\s*)([\s\S]*?)(\s*)$/.exec(raw);
      if (!m || !m[2]) continue;
      const item = { node: n, raw, lead: m[1], core: m[2], trail: m[3] };
      if (batch.length >= 24 || chars + item.core.length > 2200) {
        if (batch.length) queue.push(batch);
        batch = [];
        chars = 0;
      }
      batch.push(item);
      chars += item.core.length;
    }
    if (batch.length) queue.push(batch);
    pump();
  }

  function requestBatch(texts) {
    const mySession = session;
    return new Promise((resolve) => {
      const reqId = ++reqSeq;
      pending.set(reqId, { session: mySession, resolve });
      sendHost({
        type: "tr_req",
        reqId,
        texts,
        engine: cfg.engine,
        target: cfg.target,
      });
    });
  }

  window.__rubTranslateReply = (reqId, res) => {
    const entry = pending.get(reqId);
    if (!entry) return;
    pending.delete(reqId);
    if (entry.session !== session) {
      entry.resolve(null);
      return;
    }
    entry.resolve(res);
  };

  async function pump() {
    const mySession = session;
    while (active && mySession === session && inflight < 2 && queue.length > 0) {
      const batch = queue.shift();
      inflight++;
      const texts = batch.map((b) => b.core);
      const res = await requestBatch(texts);
      inflight--;
      if (!active || mySession !== session) return;
      if (!res || !res.ok) {
        const err = (res && res.error) || "Translation failed";
        queue = [];
        active = false;
        stopObserver();
        sendHost({ type: "tr_state", state: "error", error: err });
        return;
      }
      const list = res.texts || [];
      mutating = true;
      try {
        for (let i = 0; i < batch.length; i++) {
          const b = batch[i];
          const tr = list[i];
          if (b.node.isConnected && typeof tr === "string" && tr.length) {
            if (!origMap.has(b.node)) origMap.set(b.node, b.raw);
            b.node.nodeValue = b.lead + tr + b.trail;
          }
        }
      } finally {
        mutating = false;
      }
    }
    if (active && mySession === session && inflight === 0 && queue.length === 0) {
      sendHost({ type: "tr_state", state: "done" });
    }
  }

  function stopObserver() {
    if (observer) {
      observer.disconnect();
      observer = null;
    }
    clearTimeout(mutTimer);
    pendingNodes.clear();
  }

  function startObserver() {
    stopObserver();
    if (!document.body) return;
    observer = new MutationObserver((muts) => {
      if (!active || mutating) return;
      for (const m of muts) {
        for (const n of m.addedNodes) {
          if (n.nodeType === 1 || n.nodeType === 3) pendingNodes.add(n);
        }
      }
      if (!pendingNodes.size) return;
      clearTimeout(mutTimer);
      mutTimer = setTimeout(() => {
        if (!active) return;
        const roots = [...pendingNodes];
        pendingNodes.clear();
        const fresh = [];
        for (const r of roots) {
          if (!r.isConnected) continue;
          if (r.nodeType === 3) {
            if (!origMap.has(r) && r.parentElement && !isSkippedEl(r.parentElement) && shouldTranslate(r.nodeValue || "")) {
              fresh.push(r);
            }
          } else if (r.nodeType === 1 && !isSkippedEl(r)) {
            fresh.push(...collectTextNodes(r));
          }
        }
        if (fresh.length) enqueueNodes(fresh);
      }, 350);
    });
    observer.observe(document.body, { childList: true, subtree: true });
  }

  function restoreDom() {
    mutating = true;
    try {
      for (const [node, orig] of origMap.entries()) {
        if (node.isConnected) node.nodeValue = orig;
      }
      origMap.clear();
      if (origTitle !== null) {
        document.title = origTitle;
        origTitle = null;
      }
    } finally {
      mutating = false;
    }
  }

  window.__rubTranslateRestore = () => {
    session++;
    active = false;
    queue = [];
    inflight = 0;
    pending.clear();
    stopObserver();
    restoreDom();
    sendHost({ type: "tr_state", state: "original" });
  };

  window.__rubTranslateStart = async (opts) => {
    session++;
    const mySession = session;
    stopObserver();
    queue = [];
    inflight = 0;
    pending.clear();
    if (origMap.size > 0 || origTitle !== null) {
      restoreDom();
    }
    cfg = Object.assign({ target: "ko", engine: "google", token: "" }, opts || {});
    active = true;
    sendHost({ type: "tr_state", state: "translating" });

    // Translate document.title if needed
    if (document.title && shouldTranslate(document.title)) {
      origTitle = document.title;
      requestBatch([origTitle]).then((res) => {
        if (active && mySession === session && res && res.ok && res.texts && res.texts[0]) {
          document.title = res.texts[0];
        }
      });
    }

    const nodes = collectTextNodes(document.body);
    startObserver();
    if (!nodes.length) {
      sendHost({ type: "tr_state", state: "done" });
      return;
    }
    enqueueNodes(nodes);
  };
})();
