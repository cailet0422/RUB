// node --test tests/search-suggestions.cjs
const assert = require("node:assert/strict");
const { test } = require("node:test");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

function section(file, start, end) {
  const source = fs.readFileSync(path.join(__dirname, "../ui", file + ".js"), "utf8");
  const from = source.indexOf(start), to = source.indexOf(end, from);
  assert.ok(from >= 0 && to > from);
  return source.slice(from, to);
}

const search = section("pages/newtab", '  const query = $("q")', '  $("engine").onclick');
const paint = section("shared/brrr", "    paintSuggestion(", "    color: {");

class Element {
  value = "";
  children = [];
  attributes = {};
  classList = { add() {}, remove() {} };
  addEventListener(name, fn) { this[name] = fn; }
  setAttribute(name, value) { this.attributes[name] = value; }
  removeAttribute(name) { delete this.attributes[name]; }
  append(el) { this.children.push(el); }
  replaceChildren() { this.children = []; }
  scrollIntoView() {}
  set innerHTML(_) { this.append(new Element()); }
  get lastElementChild() { return this.children.at(-1); }
  set textContent(value) { this.children = [value]; }
  get textContent() { return this.children.map(x => x.textContent ?? x).join(""); }
}

function newTab(enabled = true) {
  const q = new Element(), list = new Element(), form = new Element(), sent = [];
  const document = { activeElement: q, createElement: () => new Element(), querySelector: () => new Element() };
  const BRRR = vm.runInNewContext("({" + paint + "})", { document });
  let timer;
  BRRR.send = (cmd, data) => sent.push({ cmd, ...data });
  const context = {
    $: id => ({ q, suggestions: list, search: form })[id], ic: () => "", document, BRRR,
    settings: { search_suggest: enabled },
    setTimeout(fn) { timer = fn; }, clearTimeout() { timer = null; },
  };
  vm.runInNewContext(search, context);
  const type = text => { q.value = text; q.input(); };
  const key = (key, isComposing = false) => q.keydown({ key, isComposing, preventDefault() {} });
  return { q, list, form, sent, type, key, BRRR, fire: () => timer?.() };
}

test("only the current input can open a suggestion list", async () => {
  const { q, list, type, fire, BRRR } = newTab();
  const pending = {};
  BRRR.call = (cmd, { text }) => {
    assert.equal(cmd, "search_suggestions");
    return new Promise(resolve => { pending[text] = resolve; });
  };
  type("서");
  const old = fire();
  type("서울");
  const latest = fire();
  pending["서울"](["서울 날씨"]);
  await latest;
  pending["서"](["서점"]);
  await old;
  assert.equal(list.textContent, "서울 날씨");
  type("부산");
  const dismissed = fire();
  q.blur();
  pending["부산"](["부산역"]);
  await dismissed;
  assert.equal(list.children.length, 0);
  assert.equal(q.attributes["aria-expanded"], "false");
  type("서울");
  type(" ");
  assert.equal(fire(), undefined);
  const off = newTab(false);
  off.type("서울");
  assert.equal(off.fire(), undefined);
});

test("IME, Escape, keyboard submission, and clicking keep the intended search text", async () => {
  const { q, list, type, key, form, sent, BRRR, fire } = newTab();
  BRRR.call = async () => ["서울 날씨", "서울역"];
  type("서울");
  await fire();
  key("ArrowDown", true);
  assert.equal(q.value, "서울");
  key("ArrowDown");
  assert.equal(q.value, "서울 날씨");
  assert.equal(q.attributes["aria-activedescendant"], list.children[0].id);
  key("Escape");
  assert.equal(q.value, "서울");
  assert.equal(list.children.length, 0);
  type("서울");
  await fire();
  key("ArrowUp");
  form.submit({ preventDefault() {} });
  assert.deepEqual(sent.pop(), { cmd: "navigate", text: "서울역", search: true });
  type("서울");
  await fire();
  list.children[0].onclick();
  assert.deepEqual(sent.pop(), { cmd: "navigate", text: "서울 날씨", search: true });
  assert.equal(list.children.length, 0);
});

test("address bar puts completions first without moving an existing selection", () => {
  const popup = section("popup/popup", "  const P =", "  function sendSize()")
    + section("popup/popup", "  function omniItems()", "  R.omni =");
  const sent = [];
  const { P, omniItems } = vm.runInNewContext(popup + "\n({ P, omniItems })", {
    window: {}, render() {}, t: k => k, root: { querySelectorAll: () => [] },
    BRRR: { send: (_, data) => sent.push(data) },
  });
  const show = (seq, suggest) => P.show({ kind: "omni", data: { seq, suggest, text: "서울", items: [
    { type: "search", text: "서울" }, { type: "tab", url: "https://example.org", tabId: 5 },
  ] } });
  show(1, []);
  P.omniMove("down");
  assert.equal(sent.pop().tabId, 5);
  show(1, ["서울 날씨", "서울역"]);
  assert.equal(omniItems()[P.omniIdx].tabId, 5);
  show(2, ["서울역"]);
  P.omniMove("down");
  const choice = sent.pop();
  assert.equal(choice.value, "서울역");
  assert.equal(choice.search, true);
});
