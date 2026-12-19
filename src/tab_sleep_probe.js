(() => {
  // A failed, incomplete or cross-origin probe never authorizes eviction.
  const roots = [document];
  let visited = 0;
  while (roots.length) {
    const root = roots.pop();
    if (root.designMode === "on" || root.pictureInPictureElement ||
        root.defaultView?.navigator.mediaSession?.playbackState === "playing") return false;
    for (const media of root.querySelectorAll("audio,video")) {
      if ((!media.paused && !media.ended) || media.srcObject?.active ||
          media.ownerDocument?.defaultView?.__rubPausedWhenHidden?.(media)) return false;
    }
    for (const frame of root.querySelectorAll("iframe,frame")) {
      if (!frame.contentWindow) continue;
      if (!frame.contentDocument) return false;
      roots.push(frame.contentDocument);
    }
    const nodes = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT);
    while (nodes.nextNode()) {
      if (++visited > 30000) return false;
      const el = nodes.currentNode;
      if (el.shadowRoot) roots.push(el.shadowRoot);
      if (el.isContentEditable || el.hasAttribute?.("contenteditable") && el.contentEditable !== "false") return false;
      switch (el.tagName) {
        case "INPUT":
          if (el.type === "checkbox" || el.type === "radio") {
            if (el.checked !== el.defaultChecked || el.indeterminate) return false;
          } else if (el.type === "file" || el.type === "password") {
            if (el.value || el.files?.length) return false;
          } else if (el.type !== "hidden" && (el.value !== el.defaultValue || el.validity?.badInput)) return false;
          break;
        case "TEXTAREA":
          if (el.value !== el.defaultValue) return false;
          break;
        case "SELECT": {
          // A single-line dropdown with no selected attribute defaults to its
          // first enabled option. Explicit and multi-selection defaults differ.
          const options = Array.from(el.options);
          const implicit = !el.multiple && el.size <= 1 && !options.some(o => o.defaultSelected)
            ? options.find(o => !o.disabled) : null;
          if (options.some(o => o.selected !== (o.defaultSelected || o === implicit))) return false;
          break;
        }
      }
    }
  }
  return true;
})()
