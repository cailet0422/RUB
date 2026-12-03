const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");
const { test } = require("node:test");
const probe = fs.readFileSync(path.join(__dirname, "../src/tab_sleep_probe.js"), "utf8");

function page({ media = [], frames = [], shadows = [], session = "none" } = {}) {
  return {
    defaultView: { navigator: { mediaSession: { playbackState: session } } },
    querySelectorAll: selector => selector === "audio,video" ? media : frames,
    children: shadows.map(shadowRoot => ({ shadowRoot })),
  };
}
function idle(document) {
  document.createTreeWalker = root => {
    const children = root.children.values();
    return { nextNode() { return this.currentNode = children.next().value; } };
  };
  return vm.runInNewContext(probe, { document, NodeFilter: { SHOW_ELEMENT: 1 } });
}

test("background media stays awake even when muted or inside a shadow tree or frame", () => {
  const playing = { paused: false, ended: false, muted: true };
  assert.equal(idle(page({ media: [playing] })), false);
  assert.equal(idle(page({ shadows: [page({ media: [playing] })] })), false);
  assert.equal(idle(page({ frames: [{ contentWindow: {}, contentDocument: page({ media: [playing] }) }] })), false);
  assert.equal(idle(page({ frames: [{ contentWindow: {}, contentDocument: null }] })), false);
  assert.equal(idle(page({ session: "playing" })), false);
});

test("a quiet page with paused or ended media can sleep", () => {
  assert.equal(idle(page()), true);
  assert.equal(idle(page({ media: [{ paused: true, ended: false }, { paused: false, ended: true }] })), true);
});

test("recognize a visibility-induced pause but allow deliberately paused clips to sleep", () => {
  const visibility = fs.readFileSync(path.join(__dirname, "../src/tab_media_visibility.js"), "utf8");
  const window = {};
  const media = { paused: false, ended: false, muted: true, currentSrc: "clip" };
  const document = page({ media: [media] });
  const events = {};
  document.defaultView = window;
  window.navigator = {};
  media.ownerDocument = document;
  document.addEventListener = (type, fn) => { events[type] = fn; };
  vm.runInNewContext(visibility, { window, document });
  const hide = () => { document.hidden = true; events.visibilitychange({ timeStamp: 1000 }); };
  const show = () => { document.hidden = false; events.visibilitychange({ timeStamp: 3000 }); };
  const pause = at => { media.paused = true; events.pause({ target: media, timeStamp: at }); };
  hide();
  pause(1001);
  assert.equal(idle(document), false);
  show();
  hide();  // Already paused when the tab was hidden.
  assert.equal(idle(document), true);
  show();
  media.paused = false;
  hide();
  pause(4000);
  assert.equal(idle(document), true);
});
