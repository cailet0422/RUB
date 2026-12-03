(() => {
  // Only a positive result permits suspension. A cross-origin frame may be
  // playing muted video even when WebView2 reports that this tab is silent.
  const roots = [document];
  let visited = 0;
  while (roots.length) {
    const root = roots.pop();
    if (root.pictureInPictureElement || root.defaultView?.navigator.mediaSession?.playbackState === "playing") return false;
    for (const media of root.querySelectorAll("audio,video")) {
      if ((!media.paused && !media.ended) || media.ownerDocument?.defaultView?.__rubPausedWhenHidden?.(media)) return false;
    }
    for (const frame of root.querySelectorAll("iframe,frame")) {
      if (!frame.contentWindow) continue;
      if (!frame.contentDocument) return false;
      roots.push(frame.contentDocument);
    }
    const nodes = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT);
    while (nodes.nextNode()) {
      if (++visited > 30000) return false;
      if (nodes.currentNode.shadowRoot) roots.push(nodes.currentNode.shadowRoot);
    }
  }
  return true;
})()
