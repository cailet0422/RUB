// WebView2 opens the window an extension asks for, but tells the extension nothing about it and
// ignores the requested size. Bitwarden stops its passkey prompt when the window has no id.
(() => {
  const windows = globalThis.chrome?.windows;
  if (!windows?.create || !windows.getAll || !windows.get) return;
  const create = windows.create.bind(windows);
  const page = url => { try { return new URL(url, chrome.runtime.getURL("/")).href.split("#")[0]; } catch { return ""; } };

  // Windows have a minimum width, reported only once the new size is in place. A wider window
  // than asked for would reach past the right edge of the screen.
  async function keepRightEdge(id, { left, width }) {
    const shown = await windows.get(id).catch(() => null);
    const extra = shown ? shown.width - width : 0;
    if (extra > 0 && shown.left === left) await windows.update(id, { left: left - extra }).catch(() => {});
  }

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
        if (Object.keys(bounds).length) await windows.update(found.id, bounds).catch(() => {});
        if (bounds.width && bounds.left != null) setTimeout(() => keepRightEdge(found.id, bounds), 300);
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
