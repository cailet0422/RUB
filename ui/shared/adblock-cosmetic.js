(function applyCosmetics(address, selectors, watchGeneric, generation) {
  if (location.href !== address) return;
  const previous = window.__rubCosmetics;
  if (previous?.address === address && previous.generation === generation) return;
  previous?.stop();

  // Constructed sheets also work on pages with an inline-style CSP.
  const sheet = new CSSStyleSheet();
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
  const applied = new Set();
  function add(rules) {
    const fresh = [];
    for (const rule of rules) {
      if (applied.has(rule) || !CSS.supports("selector(" + rule + ")")) continue;
      applied.add(rule);
      fresh.push(rule);
    }
    if (fresh.length) sheet.insertRule(fresh.join(",\n") + " { display: none !important; }", sheet.cssRules.length);
  }

  const roots = new Set();
  const seenClasses = new Set(), seenIds = new Set();
  const classes = new Set(), ids = new Set();
  let walker = null, timer = 0, observer;
  window.__rubCosmetics = {
    address, generation, add,
    stop() {
      observer?.disconnect();
      clearTimeout(timer);
      document.adoptedStyleSheets = document.adoptedStyleSheets.filter(s => s !== sheet);
      delete window.__rubCosmetics;
    }
  };
  add(selectors);
  if (!watchGeneric) return;

  function remember(name, seen, pending) {
    if (!name || name.length > 128 || seen.has(name)) return;
    if (seen.size >= 8192) seen.clear();
    seen.add(name);
    pending.add(name);
  }
  function inspect(el) {
    remember(el.id, seenIds, ids);
    for (const name of el.classList) remember(name, seenClasses, classes);
  }
  function take(set) {
    const batch = [];
    for (const name of set) {
      batch.push(name);
      set.delete(name);
      if (batch.length === 128) break;
    }
    return batch;
  }
  function schedule() {
    if (!timer) timer = setTimeout(scan, 16);
  }
  function scan() {
    timer = 0;
    // Traverse only inserted subtrees, yielding between batches on large pages.
    for (let n = 0; n < 384 && classes.size < 128 && ids.size < 128; ++n) {
      if (walker) {
        const node = walker.nextNode();
        if (node) { inspect(node); continue; }
        walker = null;
      }
      const root = roots.values().next().value;
      if (!root) break;
      roots.delete(root);
      if (!root.isConnected) continue;
      inspect(root);
      walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT);
    }
    if (classes.size || ids.size) {
      window.chrome.webview.postMessage("rub-cosmetic:" + JSON.stringify([take(classes), take(ids)]));
    }
    if (walker || roots.size || classes.size || ids.size) schedule();
  }
  observer = new MutationObserver(records => {
    for (const record of records) {
      if (record.type === "attributes") inspect(record.target);
      else for (const node of record.addedNodes) {
        if (node.nodeType === Node.ELEMENT_NODE) roots.add(node);
      }
    }
    if (roots.size || classes.size || ids.size) schedule();
  });
  observer.observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ["class", "id"] });
  roots.add(document.documentElement);
  schedule();
})
