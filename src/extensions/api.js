// Installed by Servo on the package origin only. These APIs use web
// primitives of the current document and never send commands to RUB.
(function (id, manifestText, language, messagesText, optionsURL) {
  "use strict";
  const origin = "https://" + id + ".rub-extension.invalid";
  if (window !== window.top || location.origin !== origin) return;

  const own = (object, key) => Object.prototype.hasOwnProperty.call(object, key);
  const manifest = JSON.parse(manifestText);
  const messages = new Map(Object.entries(JSON.parse(messagesText)).map(([k, v]) => [k.toLowerCase(), v]));
  const runtime = {
    id,
    getManifest: () => JSON.parse(manifestText),
    getURL(path) {
      const url = new URL(String(path), origin + "/");
      if (url.origin !== origin || url.protocol !== "https:" || url.username || url.password) {
        throw new TypeError("Expected an extension resource");
      }
      return url.href;
    },
    openOptionsPage(callback) {
      return respond(() => {
        if (!optionsURL) throw new Error("No options page");
        location.assign(runtime.getURL(optionsURL));
      }, callback);
    },
  };

  function respond(operation, callback) {
    const promise = Promise.resolve().then(operation);
    if (typeof callback !== "function") return promise;
    promise.then(callback, err => {
      runtime.lastError = { message: String(err.message || err) };
      try { callback(); } finally { delete runtime.lastError; }
    });
  }

  const i18n = {
    getUILanguage: () => language,
    getMessage(name, substitutions = []) {
      const key = String(name).toLowerCase();
      if (key === "@@extension_id") return id;
      if (key === "@@ui_locale") return language.replace(/-/g, "_");
      const entry = messages.get(key);
      if (typeof entry?.message !== "string") return "";
      const values = Array.isArray(substitutions) ? substitutions : [substitutions];
      const placeholders = new Map(Object.entries(entry.placeholders || {}).map(([k, v]) => [k.toLowerCase(), v]));
      const insert = (_, arg) => arg === "$" ? "$" : String(values[Number(arg) - 1] ?? "");
      return entry.message.replace(/\$([\$1-9])|\$([\w@]+)\$/g, (token, arg, place) => {
        if (arg) return insert(token, arg);
        const content = placeholders.get(place.toLowerCase())?.content;
        return typeof content === "string" ? content.replace(/\$([\$1-9])/g, insert) : "";
      });
    },
  };

  function localStorageArea() {
    const storageKey = "rub.extension.storage.local.v1";
    const quota = 1024 * 1024;
    const bytes = text => new TextEncoder().encode(text).length;
    const dictionary = value => Object.assign(Object.create(null), value);
    const parse = raw => dictionary(raw ? JSON.parse(raw) : null);
    const read = () => parse(localStorage.getItem(storageKey));
    const keys = value => {
      if (typeof value === "string") return [value];
      if (Array.isArray(value) && value.every(k => typeof k === "string")) return value;
      throw new TypeError("Expected a string or array of strings");
    };
    const select = query => {
      const data = read();
      if (query == null) return data;
      const defaults = typeof query === "object" && !Array.isArray(query);
      const result = dictionary(defaults ? query : null);
      for (const name of defaults ? Object.keys(query) : keys(query)) {
        if (own(data, name)) result[name] = data[name];
      }
      return result;
    };
    const listeners = new Set();
    const onChanged = {
      addListener(fn) { if (typeof fn === "function") listeners.add(fn); },
      removeListener(fn) { listeners.delete(fn); },
      hasListener: fn => listeners.has(fn),
      hasListeners: () => listeners.size > 0,
    };
    function notify(before, after) {
      if (!listeners.size) return;
      const changes = dictionary();
      for (const key of new Set([...Object.keys(before), ...Object.keys(after)])) {
        if (JSON.stringify(before[key]) === JSON.stringify(after[key])) continue;
        changes[key] = {};
        if (own(before, key)) changes[key].oldValue = before[key];
        if (own(after, key)) changes[key].newValue = after[key];
      }
      if (!Object.keys(changes).length) return;
      for (const listener of [...listeners]) {
        try { listener(changes, "local"); } catch (err) { console.error(err); }
      }
    }
    function write(operation) {
      const before = read();
      const data = dictionary(before);
      operation(data);
      const raw = JSON.stringify(data);
      if (bytes(raw) > quota) throw new Error("storage.local exceeds 1 MiB");
      if (raw === "{}") localStorage.removeItem(storageKey);
      else localStorage.setItem(storageKey, raw);
      notify(before, parse(raw));
    }
    addEventListener("storage", event => {
      if (event.key === storageKey && event.storageArea === localStorage) {
        notify(parse(event.oldValue), parse(event.newValue));
      }
    });
    const local = {
      QUOTA_BYTES: quota,
      get(query, callback) {
        if (typeof query === "function") return respond(read, query);
        return respond(() => select(query), callback);
      },
      getKeys(callback) { return respond(() => Object.keys(read()), callback); },
      getBytesInUse(query, callback) {
        if (typeof query === "function") { callback = query; query = null; }
        return respond(() => {
          const raw = JSON.stringify(select(query));
          return raw === "{}" ? 0 : bytes(raw);
        }, callback);
      },
      set(items, callback) {
        return respond(() => write(data => {
          if (!items || typeof items !== "object" || Array.isArray(items)) throw new TypeError("Expected an object");
          Object.assign(data, items);
        }), callback);
      },
      remove(query, callback) {
        return respond(() => write(data => { for (const name of keys(query)) delete data[name]; }), callback);
      },
      clear(callback) {
        return respond(() => write(data => { for (const name of Object.keys(data)) delete data[name]; }), callback);
      },
    };
    return { local, onChanged };
  }

  const api = { runtime, i18n, extension: { getURL: runtime.getURL } };
  if (Array.isArray(manifest.permissions) && manifest.permissions.includes("storage")) {
    api.storage = localStorageArea();
  }
  window.chrome = window.browser = api;
})
