// node --test tests/address-draft.cjs
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");
const { test } = require("node:test");
const source = fs.readFileSync(path.join(__dirname, "../ui/chrome/chrome.js"), "utf8");
const cut = (a, b) => { const i = source.indexOf(a), j = source.indexOf(b, i); assert.ok(i >= 0 && j > i); return source.slice(i, j); };
const code = "const drafts = new Map();" + cut("  function keepDraft(", "  function renderNav()") + "function renderNav() { const tab = activeTab();"
  + cut("    if (S.editing && S.editingTab", "    const rl = ") .replace(/^\s*(renderAdblock|\$\().*$/gm, "") + cut("    if (!S.editing) {", "    const si = ") + "}"
  + cut("  let addrJustFocused", '  addr.addEventListener("contextmenu"') + cut("  function addressInput()", "  // ------------------------------------------------------------ buttons");

function bar() {
  const S = { tabs: [{ id: 1, url: "https://a.example/", raw: "https://a.example/" }, { id: 2, url: "", raw: "newtab" }], active: 1 };
  const on = {}, sent = [], document = { activeElement: null };
  const addr = { value: "https://a.example/", selected: 0, addEventListener: (n, f) => { on[n] = f; }, select() { this.selected++; }, blur() { document.activeElement = null; on.blur(); } };
  const c = vm.createContext({ S, addr, document, omni: { classList: { add() {}, remove() {} } }, rectOf: () => [], activeTab: () => S.tabs.find(t => t.id === S.active),
    BRRR: { send: (cmd, d) => sent.push({ cmd, ...d }) }, setTimeout: f => f() });
  vm.runInContext(code + ";globalThis.renderNav = renderNav", c);
  return { S, addr, sent, render: () => c.renderNav(), focus() { document.activeElement = addr; on.focus(); }, blur() { document.activeElement = null; on.blur(); },
    type(text) { addr.value = text; on.input(); }, key: key => on.keydown({ key, preventDefault() {} }) };
}

test("typed text survives losing the focus and is not selected on return", () => {
  const b = bar();
  b.focus(); b.type("서울 날"); b.blur(); b.render();
  assert.equal(b.addr.value, "서울 날");
  const selected = b.addr.selected;
  b.focus();
  assert.equal(b.addr.selected, selected);
  assert.equal(b.sent.at(-1).cmd, "omni_input");
});

test("each tab keeps its own text until it shows another page", () => {
  const b = bar();
  b.focus(); b.type("first"); b.S.active = 2; b.render();
  assert.equal(b.addr.value, "");
  b.S.active = 1; b.render();
  assert.equal(b.addr.value, "first");
  Object.assign(b.S.tabs[0], { url: "https://b.example/", raw: "https://b.example/" }); b.render();
  assert.equal(b.addr.value, "https://b.example/");
});

test("Escape and Enter drop the typed text", () => {
  for (const key of ["Escape", "Enter"]) {
    const b = bar();
    b.focus(); b.type("서울"); b.key(key); b.blur(); b.render();
    assert.equal(b.addr.value, "https://a.example/", key);
  }
});
