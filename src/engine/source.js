// Only a blank, newly-created document receives the source. Never use
// document.write, innerHTML or an address containing the document body.
((source, title) => {
  if (location.href !== "about:blank" || window.opener || !document.body || document.body.firstChild) return;
  document.title = title;
  document.documentElement.style.colorScheme = "light dark";
  const pre = document.createElement("pre");
  pre.style.cssText = "margin:16px;white-space:pre-wrap;overflow-wrap:anywhere;tab-size:4;font:14px/1.55 monospace";
  pre.textContent = source;
  document.body.appendChild(pre);
})
