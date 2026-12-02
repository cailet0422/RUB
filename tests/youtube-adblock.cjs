const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");
const { test } = require("node:test");
const script = fs.readFileSync(path.join(__dirname, "../ui/shared/adblock-video.js"), "utf8");

function browser(allowlist = [], url = "https://www.youtube.com/watch?v=uknQ6njKGxI", ancestors = [], runtime = {}) {
  class Response {
    constructor(url, body) { this.url = url; this.body = body; }
    async json() { return JSON.parse(this.body); }
    async text() { return this.body; }
    async arrayBuffer() { return new TextEncoder().encode(this.body).buffer; }
    clone() { return new Response(this.url, this.body); }
  }
  const document = { readyState: "loading", addEventListener() {}, querySelector() {}, getElementById() {} };
  const location = new URL(url);
  location.ancestorOrigins = ancestors;
  const context = vm.createContext({
    location, document,
    URL, URLSearchParams, TextEncoder, TextDecoder, Response, XMLHttpRequest: class {},
    MutationObserver: class { observe() {} disconnect() {} }, addEventListener() {},
    queueMicrotask() {}, setTimeout() {}, clearTimeout() {}, setInterval() {}, performance, ...runtime,
  });
  context.top = context.window = context;
  vm.runInContext(script + "(" + JSON.stringify({ enabled: true, allowlist }) + ");", context);
  return context;
}

test("strip ads on the first synchronous read while retaining the video data", () => {
  const page = browser();
  page.ytInitialPlayerResponse = { adSlots: [1], videoDetails: { title: "ordinary" } };
  assert.deepEqual(page.ytInitialPlayerResponse, { videoDetails: { title: "ordinary" } });
  page.playerResponse = '{"adPlacements":[1],"streamingData":{"formats":[18]}}';
  assert.deepEqual(JSON.parse(page.playerResponse), { streamingData: { formats: [18] } });
});

test("filter cloned responses, XSSI prefix and encoded player responses", async () => {
  const page = browser();
  const encoded = '{"adSlots":[1],"videoDetails":{"title":"ordinary"}}';
  const prefix = ")]}'\n";
  const body = prefix + JSON.stringify([{ response: { data: { player_response: encoded } } }]);
  const response = new page.Response(page.location.href, body);
  for (const text of [await response.clone().text(), new TextDecoder().decode(await response.clone().arrayBuffer())]) {
    assert.ok(text.startsWith(prefix));
    const value = JSON.parse(JSON.parse(text.slice(prefix.length))[0].response.data.player_response);
    assert.deepEqual(value, { videoDetails: { title: "ordinary" } });
  }
  assert.deepEqual(await new page.Response("https://www.youtube.com/youtubei/v1/player", encoded).json(),
    { videoDetails: { title: "ordinary" } });
  for (const url of ["https://www.youtube.com/ordinary", "https://other.example/youtubei/v1/player"]) {
    assert.equal(await new page.Response(url, body).text(), body);
  }
  const ordinary = vm.runInContext(`JSON.parse('{"adSlots":[1]}')`, page);
  assert.deepEqual([...ordinary.adSlots], [1]);
});

test("site exception leaves first and subsequent reads intact", async () => {
  const page = browser(["youtube.com"]);
  page.ytInitialPlayerResponse = { adSlots: [1] };
  assert.deepEqual(page.ytInitialPlayerResponse, { adSlots: [1] });
  const response = new page.Response("https://www.youtube.com/youtubei/v1/player", '{"adSlots":[1]}');
  assert.deepEqual(await response.json(), { adSlots: [1] });
});

test("a prefetched player response is filtered before a stream reader or cache sees it", async () => {
  const address = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";
  const body = JSON.stringify({ adSlots: [{ id: 1 }], videoDetails: { videoId: "7W0NxSfy_wc" } });
  class NetworkResponse extends Response {}
  const fetch = async () => {
    const response = new NetworkResponse(body, { headers: { "Content-Type": "application/json", "x-sample": "keep" } });
    Object.defineProperty(response, "url", { value: address });
    return response;
  };
  const page = browser([], "https://www.youtube.com/results?search_query=test", [], { Response: NetworkResponse, fetch, Headers, Request });
  const response = await page.fetch(new URL(address));
  const copy = response.clone();
  for (const r of [response, copy]) {
    assert.equal(r.url, address);
    assert.equal(r.headers.get("x-sample"), "keep");
    assert.equal(r.bodyUsed, false);
    const content = JSON.parse(await new Response(r.body).text());
    assert.deepEqual(content, { videoDetails: { videoId: "7W0NxSfy_wc" } });
    assert.equal(r.bodyUsed, true);
  }
});

test("privacy-enhanced embeds inherit the top site's shield exception", () => {
  const url = "https://www.youtube-nocookie.com/embed/uknQ6njKGxI";
  for (const enabled of [true, false]) {
    const page = browser(enabled ? [] : ["example.org"], url, ["https://frame.example", "https://www.example.org"]);
    page.ytInitialPlayerResponse = { playerAds: [1], videoDetails: { title: "ordinary" } };
    assert.equal(Object.hasOwn(page.ytInitialPlayerResponse, "playerAds"), !enabled);
    assert.equal(page.ytInitialPlayerResponse.videoDetails.title, "ordinary");
  }
});

test("mute the confirmed ad clip and restore only the element RUB muted", () => {
  function video(muted) {
    const style = { getPropertyValue: () => "", getPropertyPriority: () => "", setProperty() {} };
    return { style, muted, duration: 15, currentTime: 0, paused: true, seekable: { length: 0 } };
  }
  for (const initiallyMuted of [false, true]) {
    for (const replace of [false, true]) {
      const ad = video(initiallyMuted);
      let current = ad;
      let type = 2;
      const player = { matches: () => true, getPresentingPlayerType: () => type,
        querySelector: () => current, querySelectorAll: () => [] };
      const events = {};
      const document = { readyState: "loading", addEventListener(name, fn) { events[name] = fn; },
        querySelector: () => player, getElementById: () => player };
      browser([], undefined, [], { document, queueMicrotask: fn => fn() });
      assert.equal(ad.muted, true);
      type = 1;
      if (replace) current = video(!initiallyMuted);
      events.visibilitychange();
      assert.equal(ad.muted, initiallyMuted);
      assert.equal(current.muted, replace ? !initiallyMuted : initiallyMuted);
    }
  }
});

test("anti-adblock honeypot #player-ads and in-player enforcement are not hidden, and onAbnormalityDetected is neutralized", async () => {
  const styles = [];
  const head = { appendChild(el) { styles.push(el.textContent); } };
  const document = {
    readyState: "complete",
    head,
    addEventListener() {},
    createElement: () => ({ id: "", textContent: "" }),
    getElementById: () => null,
    querySelector: () => null,
    querySelectorAll: () => [],
  };
  const page = browser([], undefined, [], { document });
  assert.equal(styles.length, 1);
  assert.equal(styles[0].includes("#player-ads"), false);
  assert.equal(/\n\s*ytd-enforcement-message-view-model,/.test(styles[0]), false);
  assert.equal(styles[0].includes("tp-yt-paper-dialog:has(ytd-enforcement-message-view-model)"), true);
  const fired = await vm.runInContext(`(async () => {
    let hit = false;
    await Promise.resolve().then(function check() { const onAbnormalityDetected = 1; hit = true; });
    return hit;
  })()`, page);
  assert.equal(fired, false);
});
