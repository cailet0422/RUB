// The page can see this channel. The Rust host treats every message here as
// untrusted data and consumes a native input event for actions on the browser.
(() => {
  if (window !== window.top || window.__rubDrain) return;
  const queue = [];
  const notify = console.debug.bind(console, "RUB:outbox");
  const post = body => {
    if (typeof body !== "string" || body.length > 160 * 1024 || queue.length >= 64) return;
    queue.push(body);
    if (queue.length === 1) notify();
  };
  Object.defineProperties(window, {
    __rubDrain: { value: () => queue.splice(0) },
    __rubInput: { value: post },
  });

  const saved = new WeakMap();
  let muted = false;
  function update(el) {
    if (!(el instanceof HTMLMediaElement)) return;
    if (muted) {
      if (!saved.has(el)) saved.set(el, el.muted);
      if (!el.muted) el.muted = true;
    } else if (saved.has(el)) {
      el.muted = saved.get(el);
      saved.delete(el);
    }
  }
  window.__rubSetMuted = on => {
    if (muted === on) return;
    muted = on;
    document.querySelectorAll("audio,video").forEach(update);
  };
  for (const name of ["play", "loadedmetadata", "volumechange"])
    document.addEventListener(name, event => update(event.target), true);

  let __rubGestEnabled = false, __rubGestLang = "en";
  window.__rubSyncGestures = (on, lang) => {
    __rubGestEnabled = !!on;
    __rubGestLang = lang;
  };
  const __rubSend = action => {
    if (!["link_bg", "popup_owner_click", "zoom_in", "zoom_out"].includes(action)) {
      post(JSON.stringify({type: "gesture", action}));
    }
  };
  function follow(event) {
    if (!event.isTrusted || event.defaultPrevented || event.shiftKey || event.altKey) return;
    const link = event.target.closest?.("a[href],area[href]");
    if (!link || !/^https?:$/.test(link.protocol)) return;
    if (event.button === 1 || (event.button === 0 && event.ctrlKey)) {
      event.preventDefault();
      post(JSON.stringify({type: "background", url: link.href}));
    } else if (link.hasAttribute("download") && event.button === 0) {
      event.preventDefault();
      post(JSON.stringify({type: "download", url: link.href, name: link.getAttribute("download")}));
    }
  }
  window.addEventListener("click", follow);
  window.addEventListener("auxclick", follow);
  /* gestures */
})();
