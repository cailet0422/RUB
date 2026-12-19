// Run with: node --test tests/extensions/api.cjs
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const vm = require("node:vm");

const script = fs.readFileSync(path.join(__dirname, "../../src/extensions/api.js"), "utf8");
const manifest = require("./fixture/manifest.json");
const messages = require("./fixture/_locales/en/messages.json");
const id = "a".repeat(32);
const origin = "https://" + id + ".rub-extension.invalid";
const plain = obj => JSON.parse(JSON.stringify(obj));

function page({ permission = true, url = origin, frame = false, options = "options.html" } = {}) {
  const location = { origin: url, assign(value) { this.href = value; } };
  const values = new Map();
  const storage = {
    getItem: key => values.get(key) ?? null,
    setItem: (key, value) => values.set(key, value),
    removeItem: key => values.delete(key),
  };
  const handlers = {};
  const scope = { location, localStorage: storage, TextEncoder, URL,
    addEventListener(type, listener) { handlers[type] = listener; },
  };
  scope.window = scope;
  scope.top = frame ? {} : scope;
  const install = vm.runInNewContext(script, scope);
  const config = { ...manifest, permissions: permission ? ["storage"] : [] };
  install(id, JSON.stringify(config), "ko-KR", JSON.stringify(messages), options);
  return { scope, api: scope.chrome, values, handlers };
}

test("Only own-origin top-level pages get package APIs", () => {
  for (const url of ["https://example.org", "https://rub.invalid", origin.replace("https:", "http:"),
                     origin + ".example.org", origin.replace(id, "b".repeat(32))]) {
    assert.equal(page({ url }).api, undefined);
  }
  assert.equal(page({ frame: true }).api, undefined);
  const { api, scope } = page({ permission: false });
  assert.equal(api, scope.browser);
  for (const key of ["tabs", "scripting", "webRequest", "storage"]) assert.equal(api[key], undefined);
  for (const key of ["sendMessage", "connect", "nativeMessaging"]) assert.equal(api.runtime[key], undefined);
  assert.equal(scope.ipc, undefined);
  assert.equal(scope.BRRR, undefined);
});

test("Resource URLs stay local and manifest values are copied", async () => {
  const { api: { runtime, extension }, scope } = page();
  assert.equal(runtime.id, id);
  assert.equal(extension.getURL("/images/icon.svg"), origin + "/images/icon.svg");
  assert.equal(runtime.getURL("a/../options.html?view=1"), origin + "/options.html?view=1");
  for (const url of ["file:///x", "data:,x", "rub://settings", "https://rub.invalid",
                     "https://user@" + origin.split("//")[1], "//example.org/test"]) {
    assert.throws(() => runtime.getURL(url), /extension resource/);
  }
  runtime.getManifest().version = "99.9";
  assert.equal(runtime.getManifest().version, "1.0");
  await runtime.openOptionsPage();
  assert.equal(scope.location.href, origin + "/options.html");
  await assert.rejects(page({ options: null }).api.runtime.openOptionsPage(), /No options/);
});

test("Locale placeholders and built-in message names resolve", () => {
  const { i18n } = page().api;
  assert.equal(i18n.getUILanguage(), "ko-KR");
  assert.equal(i18n.getMessage("@@ui_locale"), "ko_KR");
  assert.equal(i18n.getMessage("@@extension_id"), id);
  assert.equal(i18n.getMessage("Unknown"), "");
  assert.equal(i18n.getMessage("NAME"), "RUB fixture");
  assert.equal(i18n.getMessage("visits", ["5"]), "Popup views 5");
  assert.equal(i18n.getMessage("visits", "$2"), "Popup views $2");
});

test("Local storage supports callback and Promise access, defaults, deletion and reserved keys", async () => {
  const { local } = page().api.storage;
  const data = JSON.parse('{"__proto__": "record", "constructor": [1], "name": "테스트"}');
  await local.set(data);
  assert.deepEqual(plain(await local.get(["missing", "__proto__"])), JSON.parse('{"__proto__":"record"}'));
  assert.deepEqual(plain(await local.get({ name: "fallback", missing: true })), { name: "테스트", missing: true });
  assert.deepEqual(plain(await new Promise(resolve => local.get(resolve))), data);
  assert.equal(await local.getBytesInUse(null), Buffer.byteLength(JSON.stringify(data)));
  assert.equal(await local.getBytesInUse("unknown"), 0);
  await new Promise(resolve => local.remove(["name", "constructor"], resolve));
  assert.deepEqual(plain(await local.getKeys()), ["__proto__"]);
  await local.clear();
  assert.equal(await local.getBytesInUse(null), 0);
});

test("Storage quota is in bytes and a failed mutation never changes prior values", async () => {
  const { storage: { local }, runtime } = page().api;
  await local.set({ ready: true });
  const large = { text: "큰".repeat(Math.ceil(local.QUOTA_BYTES / 3)) };
  await assert.rejects(local.set(large), /1 MiB/);
  const observed = await new Promise(resolve => local.set(large, () => resolve(runtime.lastError?.message)));
  assert.match(observed, /1 MiB/);
  assert.equal(runtime.lastError, undefined);
  assert.deepEqual(plain(await local.get()), { ready: true });
  await assert.rejects(local.remove([1]), /string/);
});

test("Change events include local and same-area updates without duplicate notifications", async () => {
  const { api: { storage: { onChanged, local } }, values, handlers, scope } = page();
  const events = [];
  const listener = (change, area) => events.push([plain(change), area]);
  onChanged.addListener(listener);
  assert.equal(onChanged.hasListener(listener), true);
  await local.set({ count: 1 });
  await local.set({ count: 1 });
  const [key, oldValue] = values.entries().next().value;
  const event = { key, oldValue, newValue: '{"count":2}', storageArea: scope.localStorage };
  handlers.storage({ ...event, storageArea: {} });
  handlers.storage({ ...event, key: "elsewhere" });
  handlers.storage(event);
  values.set(key, event.newValue);
  await local.remove("count");
  onChanged.removeListener(listener);
  assert.equal(onChanged.hasListeners(), false);
  await local.set({ count: 10 });
  assert.deepEqual(events, [
    [{ count: { newValue: 1 } }, "local"],
    [{ count: { oldValue: 1, newValue: 2 } }, "local"],
    [{ count: { oldValue: 2 } }, "local"],
  ]);
});
