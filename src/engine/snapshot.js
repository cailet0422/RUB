// Measure once, without resizing the rendering context shared with other tabs.
// The host owns a timeout and calls restore on both success and cancellation.
((token) => {
  const root = document.scrollingElement || document.documentElement;
  if (!root || !innerWidth || !innerHeight) return null;
  const x = scrollX, y = scrollY;
  const width = innerWidth, height = innerHeight;
  const pageWidth = Math.max(root.scrollWidth, width);
  const pageHeight = Math.max(root.scrollHeight, height);
  const fixed = [];
  const saved = [];
  const override = (el, key, value) => {
    const old = el.style.getPropertyValue(key), priority = el.style.getPropertyPriority(key);
    saved.push(() => {
      if (el.style.getPropertyValue(key) !== value) return;
      if (old) el.style.setProperty(key, old, priority);
      else el.style.removeProperty(key);
    });
    el.style.setProperty(key, value, "important");
  };

  window.__rubSnapshot = {
    token,
    move(left, top) {
      if (width !== innerWidth || height !== innerHeight) return false;
      // Fixed controls belong in the first viewport only.
      if ((left || top) && fixed.length) {
        for (const el of fixed) override(el, "visibility", "hidden");
        fixed.length = 0;
      }
      scrollTo({ left, top, behavior: "instant" });
      return Math.abs(scrollX - left) < 2 && Math.abs(scrollY - top) < 2;
    },
    restore() {
      delete window.__rubSnapshot;
      for (const undo of saved.reverse()) undo();
      scrollTo({ left: x, top: y, behavior: "instant" });
    },
  };
  if (pageWidth > width || pageHeight > height) {
    const sticky = [];
    for (const el of document.querySelectorAll("body *")) {
      const position = getComputedStyle(el).position;
      if (position === "fixed") fixed.push(el);
      if (position === "sticky") sticky.push(el);
    }
    for (const el of sticky) {
      for (const side of ["top", "left", "right", "bottom"]) override(el, side, "auto");
    }
  }
  return [pageWidth, pageHeight, width, height];
})
