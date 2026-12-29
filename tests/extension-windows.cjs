// node --test tests/extension-windows.cjs
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");
const { test } = require("node:test");
const script = fs.readFileSync(path.join(__dirname, "../src/extension_windows.js"), "utf8");
const POPOUT = "popup/index.html?uilocation=popout&key=1#/fido2";

function worker({ native, delay = 0 } = {}) {
  const base = "chrome-extension://abc/";
  const list = [{ id: 1, tabs: [{ url: "https://example.org/" }] }], updates = [];
  const windows = {
    getAll: async () => { if (delay-- === 0) list.push({ id: 7, width: 480, tabs: [{ url: "", pendingUrl: base + POPOUT }] }); return [...list]; },
    create: async () => { if (delay === 0) delay = 0; return native; },
    get: async id => ({ ...list.find(w => w.id === id) }),
    update: async (id, bounds) => { Object.assign(list.find(w => w.id === id), bounds, bounds.width && { width: Math.max(bounds.width, 480) }); updates.push([id, { ...bounds }]); },
  };
  const context = vm.createContext({ URL, console: { error() {} }, setTimeout: fn => setTimeout(fn, 0), chrome: { windows, runtime: { getURL: p => base + p.replace(/^\//, "") } } });
  vm.runInContext(script, context);
  return { windows, updates };
}

test("a popout that WebView2 does not report is found and gets the requested size", async () => {
  const { windows, updates } = worker({ delay: 2 });
  const options = { url: POPOUT, width: 380, height: 570.4, left: 641, top: 20 };
  const made = await windows.create(options);
  assert.equal(made.id, 7);
  assert.equal(made.width, 380);
  await new Promise(done => setTimeout(done, 20));
  assert.deepEqual(updates, [[7, { left: 641, top: 20, width: 380, height: 570 }], [7, { left: 541 }]]);
});

test("the callback form and a window WebView2 does report both work", async () => {
  const found = await new Promise(done => worker({ delay: 2 }).windows.create({ url: POPOUT }, done));
  assert.equal(found.id, 7);
  const { windows, updates } = worker({ native: { id: 3 }, delay: -1 });
  assert.equal((await windows.create({ url: POPOUT, width: 1 })).id, 3);
  assert.deepEqual(updates, []);
});
