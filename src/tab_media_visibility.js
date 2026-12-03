(() => {
  // Chromium can pause a muted video immediately after the host hides its view.
  // Remember only videos that were playing at that visibility transition.
  let hiddenAt = -Infinity;
  let playingAtHide = new WeakMap();
  document.addEventListener("visibilitychange", event => {
    playingAtHide = new WeakMap();
    hiddenAt = document.hidden ? event.timeStamp : -Infinity;
    if (!document.hidden) return;
    for (const media of document.querySelectorAll("audio,video")) {
      if (!media.paused && !media.ended) playingAtHide.set(media, { src: media.currentSrc, pausedAtHide: false });
    }
  }, true);
  document.addEventListener("pause", event => {
    const snapshot = playingAtHide.get(event.target);
    if (snapshot) snapshot.pausedAtHide = document.hidden && event.timeStamp - hiddenAt <= 1000;
  }, true);
  for (const type of ["ended", "emptied", "play", "seeking"]) {
    document.addEventListener(type, event => playingAtHide.delete(event.target), true);
  }
  Object.defineProperty(window, "__rubPausedWhenHidden", { value: media => {
    const snapshot = playingAtHide.get(media);
    return document.hidden && !media.ended && !!snapshot?.pausedAtHide && media.currentSrc === snapshot.src;
  } });
})();
