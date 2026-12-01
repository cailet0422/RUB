(() => {
  if (location.protocol !== "chrome-extension:" || window !== window.top) return;
  document.addEventListener("DOMContentLoaded", () => {
    const body = document.body;
    if (!body) return;
    let previous = "";
    let scheduled = false;
    const measure = () => {
      scheduled = false;
      const style = getComputedStyle(body);
      const margin = property => parseFloat(style[property]) || 0;
      const rect = body.getBoundingClientRect();
      const width = Math.max(rect.width, body.scrollWidth) + margin("marginLeft") + margin("marginRight");
      const height = Math.max(rect.height, body.scrollHeight) + margin("marginTop") + margin("marginBottom");
      const size = JSON.stringify([Math.ceil(width), Math.ceil(height)]);
      if (size !== previous) {
        previous = size;
        window.ipc.postMessage(size);
      }
    };
    const schedule = () => {
      if (!scheduled) {
        scheduled = true;
        requestAnimationFrame(measure);
      }
    };
    const observer = new ResizeObserver(schedule);
    observer.observe(body);
    observer.observe(document.documentElement);
    window.addEventListener("load", schedule, { once: true });
    schedule();
  }, { once: true });
})();
