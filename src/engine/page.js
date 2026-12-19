// Return the live HTML. Never fetch the URL again (POSTs, login state, etc.).
((saving, maxLength = Infinity) => {
  const root = document.documentElement;
  if (!root) return null;
  const doctype = document.doctype ? new XMLSerializer().serializeToString(document.doctype) + "\n" : "";
  const serialize = node => {
    const html = doctype + node.outerHTML;
    return html.length <= maxLength ? html : null;
  };
  if (!saving) return serialize(root);
  const copy = root.cloneNode(true);
  const head = copy.querySelector("head");
  if (!head) return null;

  // Save static HTML. Keep network asset URLs usable while preventing scripts,
  // forms and automatic redirects from running in a local-file origin.
  for (const el of copy.querySelectorAll("script,iframe,frame,object,embed,base,meta[charset],meta[http-equiv]")) el.remove();
  for (const el of [copy, ...copy.querySelectorAll("*")]) {
    for (const attr of el.getAttributeNames()) {
      if (/^on/i.test(attr) || attr === "nonce") el.removeAttribute(attr);
    }
    if (el.tagName === "INPUT" && /^(password|hidden|file)$/.test(el.type)) el.removeAttribute("value");
  }
  const charset = document.createElement("meta");
  charset.setAttribute("charset", "UTF-8");
  const policy = document.createElement("meta");
  policy.setAttribute("http-equiv", "Content-Security-Policy");
  policy.setAttribute("content", "script-src 'none'; object-src 'none'; frame-src 'none'; form-action 'none'");
  const base = document.createElement("base");
  if (/^https?:/i.test(document.baseURI)) base.setAttribute("href", document.baseURI);
  head.prepend(charset, policy, base);
  return serialize(copy);
})
