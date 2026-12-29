// WebView2 opens the window an extension asks for, but tells the extension nothing about it and
// ignores the requested size. Bitwarden stops its passkey prompt when the window has no id.
(() => {
  const windows = globalThis.chrome?.windows;
  if (!windows?.create || !windows.getAll || !windows.get) return;
  const create = windows.create.bind(windows);
  const page = url => { try { return new URL(url, chrome.runtime.getURL("/")).href.split("#")[0]; } catch { return ""; } };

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
        const shown = (await windows.get(found.id).catch(() => null)) || { ...found, ...bounds };
        const extra = shown.width - bounds.width;
        if (extra > 0 && bounds.left != null) {
          // Wider than asked (there is a minimum width): keep the right edge where it was meant to be.
          shown.left = Math.max(bounds.left - extra, Math.min(bounds.left, 0));
          await windows.update(found.id, { left: shown.left }).catch(() => {});
        }
        return shown;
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
