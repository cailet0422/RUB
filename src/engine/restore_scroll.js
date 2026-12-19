// Reloaded tabs may grow as the first layout and lazy content arrive.
// Retry briefly, but never pull the user back after they take control.
((x, y) => {
  const url = location.href;
  const events = ["wheel", "touchstart", "pointerdown", "keydown"];
  let timer, tries = 0;
  const stop = () => {
    clearTimeout(timer);
    for (const event of events) removeEventListener(event, stop, true);
  };
  const restore = () => {
    if (location.href !== url) return stop();
    scrollTo({ left: x, top: y, behavior: "instant" });
    if (++tries >= 5 || (Math.abs(scrollX - x) < 2 && Math.abs(scrollY - y) < 2)) return stop();
    timer = setTimeout(restore, tries * 100);
  };
  for (const event of events) addEventListener(event, stop, true);
  restore();
})
