(() => {
  const nodes = [];
  const clip = (value, max) => String(value || '').slice(0, max);
  let limited = false;
  function visit(el, depth) {
    if (!el || limited) return;
    if (depth > 60 || nodes.length >= 800) { limited = true; return; }
    const tag = clip(el.localName, 64);
    const attributes = [];
    for (let i = 0; i < Math.min(12, el.attributes.length); i++) {
      const a = el.attributes[i];
      attributes.push([clip(a.name, 64), /^(value|nonce|srcdoc)$/i.test(a.name) ? '•••' : clip(a.value, 128)]);
    }
    const css = getComputedStyle(el);
    const styles = {};
    for (const key of ['display','position','margin','padding','border','background-color',
      'color','font-size','font-family','line-height','opacity','visibility','overflow','z-index']) {
      styles[key] = clip(css.getPropertyValue(key), 120);
    }
    const box = el.getBoundingClientRect();
    const text = !/^(script|style|textarea)$/i.test(tag) && el.firstChild?.nodeType === 3
      ? clip(el.firstChild.nodeValue, 120).trim() : '';
    nodes.push({ tag, depth, attributes, text, styles,
      box: [box.x, box.y, box.width, box.height].map(Math.round) });
    for (let child = el.firstElementChild; child && !limited; child = child.nextElementSibling) visit(child, depth + 1);
  }
  visit(document.documentElement, 0);
  return { title: clip(document.title || location.host, 256), nodes, limited };
})()
