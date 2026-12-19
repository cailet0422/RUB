const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");

const probe = fs.readFileSync(path.join(__dirname, "../../src/tab_sleep_probe.js"), "utf8");

function page(children = [], media = [], frames = []) {
  return {
    children,
    querySelectorAll: selector => selector === "audio,video" ? media : frames,
    createTreeWalker(root) {
      const elements = root.children.values();
      return { nextNode() { return this.currentNode = elements.next().value; } };
    },
  };
}

function idle(document) {
  return vm.runInNewContext(probe, { document, NodeFilter: { SHOW_ELEMENT: 1 } });
}

test("protect edits inside ordinary, shadow and framed documents", () => {
  const edits = [
    { tagName: "INPUT", type: "text", defaultValue: "old", value: "new" },
    { tagName: "INPUT", type: "password", defaultValue: "saved", value: "saved" },
    { tagName: "INPUT", type: "file", files: [{}] },
    { tagName: "INPUT", type: "checkbox", defaultChecked: false, checked: true },
    { tagName: "INPUT", type: "radio", defaultChecked: true, checked: false },
    { tagName: "TEXTAREA", defaultValue: "", value: "draft" },
    { tagName: "SELECT", size: 1, options: [
      { selected: false, defaultSelected: false }, { selected: true, defaultSelected: false }
    ] },
    { tagName: "DIV", isContentEditable: true },
  ];
  for (const edit of edits) {
    const doc = page([edit]);
    assert.equal(idle(doc), false);
    assert.equal(idle(page([{ shadowRoot: doc }])), false);
    assert.equal(idle(page([], [], [{ contentWindow: {}, contentDocument: doc }])), false);
  }
});

test("default values and automatic dropdown selection are quiet", () => {
  assert.equal(idle(page([
    { tagName: "INPUT", type: "text", value: "old", defaultValue: "old" },
    { tagName: "INPUT", type: "hidden", value: "dynamic token", defaultValue: "" },
    { tagName: "INPUT", type: "radio", checked: false, defaultChecked: false },
    { tagName: "TEXTAREA", value: "same", defaultValue: "same" },
    { tagName: "SELECT", size: 1, options: [
      { selected: true, defaultSelected: false }, { selected: false, defaultSelected: false }
    ] },
    { tagName: "SELECT", multiple: true, options: [
      { selected: true, defaultSelected: true }, { selected: false, defaultSelected: false }
    ] },
  ])), true);
});

test("reject active media streams, picture-in-picture and incomplete scans", () => {
  assert.equal(idle(page([], [{ paused: true, srcObject: { active: true } }])), false);
  assert.equal(idle({ ...page(), pictureInPictureElement: {} }), false);
  assert.equal(idle({ ...page(), designMode: "on" }), false);
  assert.equal(idle(page(Array(30001).fill({}))), false);
});

const restoreScroll = fs.readFileSync(path.join(__dirname, "../../src/engine/restore_scroll.js"), "utf8");

function restoringTab() {
  const listeners = new Map();
  let retry = null;
  const tab = {
    location: { href: "https://example.org/long" },
    scrollX: 0, scrollY: 0, bottom: 400, listeners,
    scrollTo({ left, top }) { tab.scrollX = left; tab.scrollY = Math.min(top, tab.bottom); },
    addEventListener(name, fn) { listeners.set(name, fn); },
    removeEventListener(name) { listeners.delete(name); },
    setTimeout(fn) { retry = fn; return 42; },
    clearTimeout() { retry = null; },
    tick() { if (retry) retry(); },
  };
  vm.runInNewContext(restoreScroll + "(90, 1300)", tab);
  return tab;
}

test("restore both axes when a reloaded page grows during layout", () => {
  const tab = restoringTab();
  assert.equal(tab.scrollX, 90);
  assert.equal(tab.scrollY, 400);
  tab.bottom = 1500;
  tab.tick();
  assert.equal(tab.scrollY, 1300);
  assert.equal(tab.listeners.size, 0);
});

test("never keep moving a page after input or navigation", () => {
  for (const reason of ["wheel", "keydown", "pointerdown", "touchstart", "navigation"]) {
    const tab = restoringTab();
    if (reason === "navigation") tab.location.href += "/changed";
    else tab.listeners.get(reason)();
    tab.scrollY = 70;
    tab.bottom = 1500;
    tab.tick();
    assert.equal(tab.scrollY, 70);
    assert.equal(tab.listeners.size, 0);
  }
});
