// Prefer a site's own dark scheme. The host also notifies Servo of the user
// preference so media queries work before the fallback is evaluated.
(() => {
  if (window !== top) return;
  let sheet = null, requested = false, frame = 0;
  function remove() {
    if (!sheet) return;
    if (sheet instanceof HTMLStyleElement) sheet.remove();
    else document.adoptedStyleSheets = document.adoptedStyleSheets.filter(s => s !== sheet);
    sheet = null;
  }
  function luminance(css) {
    const rgb = css.match(/^rgba?\((.+)\)$/)?.[1]?.split(/[ ,/]+/).map(Number);
    if (!rgb || rgb[3] < 0.5) return null;
    return 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
  }
  function apply() {
    frame = 0;
    remove();
    if (!requested || !document.body || !(document.documentElement instanceof HTMLElement)) return;
    const root = getComputedStyle(document.documentElement);
    const body = getComputedStyle(document.body);
    const background = luminance(body.backgroundColor) ?? luminance(root.backgroundColor);
    if (background !== null ? background < 125 : luminance(body.color) > 155) return;

    // A transparent document relies on the browser's white backing surface.
    // Include that color in the filtered content, then undo the transform
    // for photographs, decoded media and nested rendering contexts.
    // Applying hue-rotate twice clips saturated channels before the inverse.
    const invert = "invert(1)";
    const css = '@media screen {html:root {filter:' + invert + ' !important;' +
        (luminance(root.backgroundColor) === null ? 'background-color:white !important;' : '') +
        '} img,video,canvas,iframe,object,embed {filter:' + invert + ' !important;}}';
    try {
      const fallback = new CSSStyleSheet();
      fallback.replaceSync(css);
      document.adoptedStyleSheets = [...document.adoptedStyleSheets, fallback];
      sheet = fallback;
    } catch {
      const fallback = document.createElement("style");
      fallback.textContent = css;
      (document.head || document.documentElement).appendChild(fallback);
      sheet = fallback;
    }
  }
  function update(enable) {
    requested = !!enable;
    if (frame) cancelAnimationFrame(frame);
    frame = 0;
    if (!requested) remove();
    else frame = requestAnimationFrame(apply);
  }
  Object.defineProperty(window, "__rubDark", {value: update});
})();
