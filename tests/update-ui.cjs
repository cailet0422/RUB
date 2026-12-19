// node --test tests/update-ui.cjs
// Exercise the bundled controls and their IPC messages without contacting
// GitHub, downloading any executable or restarting the user's browser.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const vm = require("node:vm");

const read = name => fs.readFileSync(path.join(__dirname, "../ui", name + ".js"), "utf8");
const settings = read("pages/settings");
const popup = read("popup/popup");
const window = {};
vm.runInNewContext(read("shared/i18n"), { window });
const build = "stable";
const releases = { stable: "0.4.7", beta: "0.5.0-beta.1" };

class Element {
  children = [];
  elements = new Map();
  attrs = {};
  dataset = {};
  isConnected = true;
  classList = { toggle: (name, enabled) => { this.className = enabled ? name : ""; } };
  append(element) { this.children.push(element); }
  setAttribute(name, value) { this.attrs[name] = value; }
  querySelector(selector) {
    if (!this.elements.has(selector)) this.elements.set(selector, new Element());
    return this.elements.get(selector);
  }
}

function render(lang, status, privateWindow = false) {
  const events = [];
  const text = window.I18N[lang];
  const scope = vm.createContext({
    S: {}, ST: { os: "windows", private: privateWindow }, UP: null,
    t(key, params = {}) {
      let value = text[key];
      assert.ok(value, "Missing " + lang + " label " + key);
      for (const [name, part] of Object.entries(params)) value = value.replace("{" + name + "}", part);
      return value;
    },
    BRRR: { send(command) { events.push(command); } },
    document: { createElement: () => new Element() },
    row: () => new Element(), system() {}, applySearch() {},
    set(patch) { events.push({ ...patch }); },
  });
  const code = settings.slice(settings.indexOf("  function downloadStatus("), settings.indexOf("  function system(card)"));
  const card = new Element();
  vm.runInContext(code + "\nupdateRows", scope)(card, status);
  if (privateWindow) return { card, text, events };
  const [channel, version] = card.children;
  const [stable, beta] = channel.querySelector(".seg").children;
  const actions = version.querySelector(".ctl").children;
  return { events, text, scope, stable, beta, actions, hint: channel.querySelector("small").textContent,
    current: version.querySelector("b").textContent, state: version.querySelector("small").textContent };
}

for (const lang of ["ko", "en", "ja"]) {
  test(lang + " defaults to the installed build and selection only changes the feed", () => {
    const view = render(lang, { state: "idle", current: releases[build] });
    const target = build === "stable" ? "beta" : "stable";
    assert.equal(view[build].attrs["aria-pressed"], "true");
    assert.equal(view[target].attrs["aria-pressed"], "false");
    view[build].onclick();
    assert.deepEqual(view.events, []);
    view[target].onclick();
    assert.deepEqual(view.events, [{ update_channel: target }]);
    assert.equal(view.scope.UP.channel, target);
    assert.equal(view.scope.UP.state, "checking");
    assert.equal(view.scope.UP.latest, undefined);
  });

  test(lang + " labels both directions, explicit download, manual fallback and restart", () => {
    const commands = { manual: "update_page", available: "update_download", ready: "update_restart" };
    for (const channel of ["stable", "beta"]) {
      for (const state of ["manual", "available", "ready", "checking", "uptodate", "error", "downloading"]) {
        const view = render(lang, { state, current: releases[build], latest: releases[channel],
          channel, buildChannel: build, enabled: state !== "manual" });
        assert.deepEqual(view.events, []);
        assert.ok(view.current.includes(releases[build]));
        assert.ok(view.current.endsWith(view.text["up_" + build]));
        if (channel === "beta") assert.ok(view.hint.includes("WebView2"));
        if (state === "uptodate" && channel !== build) {
          assert.ok(view.state.includes(view.text["up_" + channel]));
          assert.notEqual(view.state, view.text.up_uptodate);
        }
        if (state === "ready" && channel !== build) {
          assert.ok(view.hint.includes(view.text["up_restart_" + channel]));
        }
        if (state === "downloading" || state === "ready") {
          assert.ok(view.hint.includes(view.text.up_switch_cancel));
          assert.equal(view.stable.disabled || view.beta.disabled, false);
        }
        const command = commands[state];
        assert.equal(view.actions.length, command ? 2 : 1);
        assert.equal(view.actions.at(-1).disabled, ["checking", "downloading", "ready"].includes(state));
        if (!command) continue;
        assert.ok(view.state.includes(releases[channel]));
        const button = view.actions[0];
        if (channel !== build && state !== "manual") {
          const key = state === "ready" ? "up_restart_" : "up_download_";
          assert.equal(button.textContent, view.text[key + channel]);
        }
        button.onclick();
        if (state !== "manual") button.onclick();
        assert.deepEqual(view.events, [command]);
      }
    }
  });
}

test("Final verification disables channel changes and action buttons", () => {
  const view = render("en", { state: "ready", installing: true, latest: releases.beta, channel: "beta" });
  assert.equal(view.state, view.text.up_verifying);
  for (const action of [view.stable, view.beta, ...view.actions]) {
    assert.equal(action.disabled, true);
    action.onclick();
  }
  assert.deepEqual(view.events, []);
});

test("A superseded popup or stale toast cannot act on another release", async () => {
  const code = popup.slice(popup.indexOf("  async function updateAction("), popup.indexOf("  R.menu ="));
  const live = { channel: "beta", latest: releases.beta, state: "available" };
  for (const change of [{}, { installing: true }, { state: "ready" }, { channel: "stable" }, { latest: "other" }]) {
    const events = [];
    const scope = { P: { seq: 4 }, close() {}, BRRR: {
      async call(command) { assert.equal(command, "update_status"); return { ...live, ...change }; },
      send(command) { events.push(command); },
    } };
    const run = vm.runInNewContext(code + "\nupdateAction", scope);
    const invoke = () => run(new Element(), "update_download", releases.beta, "beta");
    const pending = invoke();
    scope.P.seq++;
    await pending;
    assert.deepEqual(events, []);
    await invoke();
    assert.deepEqual(events, Object.keys(change).length ? [] : ["update_download"]);
  }
});


test("Download progress preserves live controls until the state changes", () => {
  const format = settings.slice(settings.indexOf("  function downloadStatus("), settings.indexOf("  function updateRows("));
  const listen = settings.slice(settings.indexOf('  BRRR.on("update"'), settings.indexOf("  async function refreshTools"));
  let update, rebuilds = 0;
  const sysCard = new Element();
  const scope = {
    ST: {}, UP: { state: "downloading", channel: build }, sysCard, BRRR: { on(name, fn) { update = fn; } },
    t: key => window.I18N.en[key], $: () => ({ value: "" }), system() { rebuilds++; }, applySearch() {},
  };
  vm.runInNewContext(format + listen, scope);
  for (const progress of [0.1, 0.23, 0.5]) update({ state: "downloading", channel: build, progress });
  assert.match(sysCard.querySelector(".update-version small").textContent, /50%$/);
  assert.equal(rebuilds, 0);
  update({ state: "ready", channel: build });
  assert.equal(rebuilds, 1);
});

test("Private windows have no channel, automatic update or installation controls", () => {
  for (const lang of ["ko", "en", "ja"]) {
    const { card, text, events } = render(lang, { state: "ready", latest: releases.beta }, true);
    assert.equal(card.children.length, 1);
    assert.equal(card.children[0].querySelector("small").textContent, text.up_private);
    assert.doesNotMatch(card.children[0].innerHTML, /button|input/);
    assert.deepEqual(events, []);
  }
});
