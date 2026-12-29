// WebView2 opens the window an extension asks for, but tells the extension nothing about it and
// ignores the requested size. Bitwarden stops its passkey prompt when the window has no id.
(() => {
  const windows = globalThis.chrome?.windows;
  if (!windows?.create || !windows.getAll) return;
  const create = windows.create.bind(windows);
  const page = url => { try { return new URL(url, chrome.runtime.getURL("/")).href.split("#")[0]; } catch { return ""; } };

  // WebView2 makes these windows at least this wide but keeps reporting the requested width.
  const MIN_WIDTH = 480;

  async function open(options = {}) {
    const before = new Set((await windows.getAll()).map(w => w.id));
    const made = await create(options);
    if (made?.id != null) return made;
    const wanted = [options.url].flat().filter(Boolean).map(page);
    for (let i = 0; i < 50; i++) {
      const found = (await windows.getAll({ populate: true })).find(w => !before.has(w.id)
        && (!wanted.length || w.tabs?.some(t => wanted.includes(page(t.url || t.pendingUrl)))));
      if (found) {
        // RUB shows other extension pages as tabs, which it places itself.
        if (!wanted.some(url => new URL(url).searchParams.get("uilocation") === "popout")) return found;
        const bounds = {};
        for (const key of ["left", "top", "width", "height"]) if (Number.isFinite(options[key])) bounds[key] = Math.round(options[key]);
        if (bounds.width < MIN_WIDTH) {
          // Grow to the left, so that the window does not reach past the screen.
          if (bounds.left != null) bounds.left -= MIN_WIDTH - bounds.width;
          bounds.width = MIN_WIDTH;
        }
        if (Object.keys(bounds).length) await windows.update(found.id, bounds).catch(() => {});
        return { ...found, ...bounds };
      }
      await new Promise(done => setTimeout(done, 100));
    }
    return made;
  }

  windows.create = (options, callback) => {
    if (typeof options === "function") [options, callback] = [undefined, options];
    const result = open(options);
    if (typeof callback !== "function") return result;
    result.then(callback, error => { console.error("RUB: could not open the window", error); callback(); });
  };
})();
