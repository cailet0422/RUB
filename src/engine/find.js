// Servo's partial text Range rectangles currently cover the entire text node.
// Use real inline marks, and keep the original Text object for restoration.
((query, matchCase, step) => {
  const previous = window.__rubFind;
  // Reuse live marks for repeated Enter / Shift+Enter without laying out the
  // entire page on every keypress. Query changes always use step zero.
  if (step && query) {
    const moved = previous?.move?.(step);
    if (moved) return moved;
  }
  const index = previous?.index ?? -1;
  previous?.clear?.();
  if (!query || !document.body) return [0, 0];

  const pattern = new RegExp(query.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), matchCase ? "gu" : "giu");
  const runs = [];
  let total = 0;
  // An inline boundary (e.g. bold inside a sentence) must not split a match.
  // A paragraph boundary or a hidden subtree must not join two words.
  const scan = (root, depth) => {
    const view = root.ownerDocument.defaultView;
    let text = "", nodes = [];
    const flush = () => {
      if (!text) return;
      let count = 0;
      pattern.lastIndex = 0;
      while (pattern.exec(text)) count++;
      if (count) {
        runs.push({ text, nodes, first: total, count });
        total += count;
      }
      text = "";
      nodes = [];
    };
    const stack = [root];
    while (stack.length) {
      const el = stack.pop();
      if (!el) { flush(); continue; }
      if (el.nodeType === 3) {
        if (el.length) {
          nodes.push({ el, start: text.length });
          text += el.data;
        }
        continue;
      }
      if (el.nodeType === 1) {
        if (/^(SCRIPT|STYLE|TEMPLATE|NOSCRIPT|TEXTAREA|SELECT|BR)$/.test(el.tagName) ||
            el.hidden || el.isContentEditable || el.namespaceURI !== "http://www.w3.org/1999/xhtml") {
          flush();
          continue;
        }
        const style = view.getComputedStyle(el);
        if (style.display === "none" || style.visibility !== "visible") { flush(); continue; }
        if (style.display !== "inline" && style.display !== "contents") {
          flush();
          stack.push(null);
        }
        if (el.tagName === "IFRAME" || el.tagName === "FRAME") {
          flush();
          const body = el.contentDocument?.body;
          if (body && depth < 8) scan(body, depth + 1);
          continue;
        }
        if (el.shadowRoot) {
          flush();
          if (depth < 8) scan(el.shadowRoot, depth + 1);
          continue;
        }
      }
      for (let child = el.lastChild; child; child = child.previousSibling) stack.push(child);
    }
    flush();
  };
  scan(document.body, 0);
  if (!total) return [0, 0];

  const active = step && index >= 0 ? (index + step + total) % total : 0;
  const marks = new Map();
  // Count every hit, but keep only a bounded neighborhood in the DOM.
  const from = Math.max(0, Math.min(total - 1000, active - 500));
  const to = from + 1000;
  for (const { text, nodes, first, count } of runs) {
    if (first >= to || first + count <= from) continue;
    let ordinal = first, n = 0, match;
    pattern.lastIndex = 0;
    while (ordinal < to && (match = pattern.exec(text))) {
      const hit = ordinal++;
      if (hit < from) continue;
      while (n + 1 < nodes.length && nodes[n + 1].start <= match.index) n++;
      for (let i = n; i < nodes.length && nodes[i].start < pattern.lastIndex; i++) {
        const { el, start } = nodes[i];
        if (!marks.has(el)) marks.set(el, []);
        marks.get(el).push({
          start: Math.max(0, match.index - start),
          end: Math.min(el.length, pattern.lastIndex - start),
          hit,
        });
      }
    }
  }

  const cleanup = [], groups = new Map();
  const select = (ordinal, selected) => {
    const group = groups.get(ordinal);
    if (!group || group.some(el => !el.isConnected)) return false;
    for (const el of group) el.style.setProperty("background", selected ? "#f97316" : "#fde047", "important");
    if (selected) group[0].scrollIntoView?.({block: "center", inline: "nearest"});
    return true;
  };
  let stale = false;
  const observer = new MutationObserver(() => { stale = true; observer.disconnect(); });
  window.__rubFind = {
    index: active,
    move(direction) {
      const next = (this.index + direction + total) % total;
      if (stale || observer.takeRecords().length || !groups.has(next)) return null;
      if (!select(this.index, false) || !select(next, true)) return null;
      this.index = next;
      return [next + 1, total];
    },
    clear() {
      delete window.__rubFind;
      observer.disconnect();
      for (const undo of cleanup) undo();
      cleanup.length = 0;
      groups.clear();
    }
  };
  for (const [node, parts] of marks) {
    if (!node.isConnected) continue;
    const doc = node.ownerDocument;
    const value = node.data, parent = node.parentNode;
    const inserted = [], fragment = doc.createDocumentFragment();
    const append = el => { inserted.push(el); fragment.appendChild(el); };
    let pos = parts[0].start;
    for (const part of parts) {
      if (pos < part.start) append(doc.createTextNode(value.slice(pos, part.start)));
      const mark = doc.createElement("mark");
      mark.textContent = value.slice(part.start, part.end);
      mark.style.cssText = "display:inline!important;padding:0!important;margin:0!important;font:inherit!important;" +
        "color:#111!important;background:#fde047!important";
      if (!groups.has(part.hit)) groups.set(part.hit, []);
      groups.get(part.hit).push(mark);
      append(mark);
      pos = part.end;
    }
    if (pos < value.length) append(doc.createTextNode(value.slice(pos)));
    node.data = value.slice(0, parts[0].start);
    parent.insertBefore(fragment, node.nextSibling);
    cleanup.push(() => {
      // Never overwrite an intervening edit or remove an unrelated sibling.
      let prev = node;
      const intact = inserted.every(el => {
        if (el !== prev.nextSibling || el.nodeType === 1 && (el.childNodes.length !== 1 || el.firstChild.nodeType !== 3)) return false;
        prev = el;
        return true;
      });
      if (intact && node.data + inserted.map(el => el.textContent).join("") === value) {
        node.data = value;
        for (const el of inserted) el.remove();
      } else {
        for (const el of inserted) {
          if (el.nodeType !== 1 || !el.parentNode) continue;
          while (el.firstChild) el.parentNode.insertBefore(el.firstChild, el);
          el.remove();
        }
      }
    });
  }
  observer.observe(document.body, { childList: true, characterData: true, subtree: true });
  select(active, true);
  return [active + 1, total];
})
