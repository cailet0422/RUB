const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");
const { test } = require("node:test");
const script = fs.readFileSync(path.join(__dirname, "../src/tab_ipc.js"), "utf8");

function page(origin) {
  const sent = [];
  const context = vm.createContext({ location: { origin }, chrome: { webview: { postMessage: s => sent.push(s) } } });
  vm.runInContext("var window = globalThis", context);
  vm.runInContext(script, context);
  return { context, sent };
}

test("web pages can declare their own global named ipc", () => {
  for (const origin of ["https://mail.google.com", "https://rub.app", "http://rub.app.example.com"]) {
    const { context } = page(origin);
    assert.equal(vm.runInContext("function ipc() { return 1 } ipc()", context), 1);
  }
});

test("built-in pages keep the bridge", () => {
  const { context, sent } = page("http://rub.app");
  vm.runInContext("window.ipc.postMessage('hi')", context);
  assert.deepEqual(sent, ["hi"]);
});
