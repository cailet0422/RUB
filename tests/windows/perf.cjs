// Times everyday actions in RUB, and the same pages in Edge (same engine) for reference.
// Usage (Windows, Node 22+): node tests/windows/perf.cjs path\to\rub.exe [--edge]
const { spawn, execFileSync } = require("node:child_process");
const fs = require("node:fs");
const http = require("node:http");
const os = require("node:os");
const path = require("node:path");
const zlib = require("node:zlib");

const sleep = ms => new Promise(done => setTimeout(done, ms));
const stats = list => {
  const s = [...list].sort((a, b) => a - b);
  return s.length ? { n: s.length, median: Math.round(s[s.length >> 1]), max: Math.round(s.at(-1)) } : { n: 0 };
};

// A noisy 32x32 PNG per tab: real favicons differ and do not compress away.
function png(seed) {
  const raw = Buffer.alloc(32 * 129);
  for (let i = 0; i < raw.length; i++) raw[i] = i % 129 ? (seed = (seed * 1103515245 + 12345) & 0x7fffffff) >> 16 : 0;
  const chunk = (type, data) => {
    const body = Buffer.concat([Buffer.from(type), data]), out = Buffer.alloc(body.length + 8);
    out.writeUInt32BE(data.length); body.copy(out, 4); out.writeUInt32BE(zlib.crc32(body), body.length + 4);
    return out;
  };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(32); head.writeUInt32BE(32, 4); head[8] = 8; head[9] = 6;
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", head), chunk("IDAT", zlib.deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]);
}

const tabPage = n => `<!doctype html><title>tab ${n}</title><link rel=icon href="/icon/${n}.png"><body><script>
  window.keep = Array.from({ length: 200000 }, (_, i) => ({ i, s: "item " + i }));
  for (let i = 0; i < 3000; i++) { const d = document.createElement("div"); d.className = "row"; d.textContent = "row " + i; document.body.append(d); }
  const now = () => performance.timeOrigin + performance.now();
  window.shown = 0; window.used = 0;
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) return;
    requestAnimationFrame(() => requestAnimationFrame(() => {
      shown = now(); let n = 0; for (const k of keep) n += k.s.length; document.body.style.width = (900 + n % 7) + "px"; document.body.offsetHeight; used = now();
    }));
  });
</script>`;

const BUSY = `<!doctype html><title>busy</title><body><script>
  // 400 requests: what a large portal page does.
  window.requests = async () => {
    const t = performance.now(); let n = 0;
    await Promise.all(Array.from({ length: 6 }, async () => { while (n < 400) await (await fetch("/r/" + n++ + ".js")).text(); }));
    return performance.now() - t;
  };
  // 12,000 inserted elements over many frames, like an infinite feed.
  window.feed = async () => {
    const t = performance.now(), gaps = []; let last = t;
    for (let f = 0; f < 120; f++) {
      const part = document.createElement("div");
      for (let i = 0; i < 100; i++) { const d = document.createElement("div"); d.className = "c" + (f * 100 + i) + " item"; d.id = "i" + (f * 100 + i); d.textContent = "x"; part.append(d); }
      document.body.append(part);
      await new Promise(requestAnimationFrame);
      const x = performance.now(); gaps.push(x - last); last = x;
    }
    return { total: Math.round(performance.now() - t), worst: Math.round(Math.max(...gaps)) };
  };
 
</script>`;

const server = http.createServer((req, res) => {
  const send = (type, body) => { res.writeHead(200, { "Content-Type": type, "Cache-Control": "no-store" }); res.end(body); };
  const icon = /^\/icon\/(\d+)/.exec(req.url), tab = /^\/tab\/(\d+)/.exec(req.url);
  if (icon) send("image/png", png(+icon[1] + 1));
  else if (tab) send("text/html", tabPage(tab[1]));
  else if (req.url.startsWith("/r/")) send("text/javascript", "0;");
  else if (req.url.startsWith("/busy")) send("text/html", BUSY);
  else { res.writeHead(204); res.end(); }
});

async function connect(port, match) {
  for (let i = 0; i < 100; i++) {
    try {
      const pages = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
      const page = pages.find(p => p.type === "page" && match(p.url));
      if (page) {
        const ws = new WebSocket(page.webSocketDebuggerUrl), waiting = new Map();
        await new Promise((ok, fail) => { ws.onopen = ok; ws.onerror = fail; });
        let id = 0;
        ws.onmessage = event => { const m = JSON.parse(event.data); waiting.get(m.id)?.(m.result); waiting.delete(m.id); };
        const run = expression => new Promise(done => {
          waiting.set(++id, r => done(r?.result?.value));
          ws.send(JSON.stringify({ id, method: "Runtime.evaluate", params: { expression, awaitPromise: true, returnByValue: true } }));
        });
        run.close = () => ws.close();
        return run;
      }
    } catch {}
    await sleep(200);
  }
  throw new Error("Expected page did not open");
}

async function pageWork(port, site) {
  const page = await connect(port, u => u.startsWith(site + "busy"));
  await sleep(1500);
  const out = { requests: [], feed: await page("feed()") };
  for (let i = 0; i < 3; i++) out.requests.push(Math.round(await page("requests()")));
  page.close();
  return out;
}

async function measureRub(exe, site, port, settings) {
  const data = fs.mkdtempSync(path.join(os.tmpdir(), "rub-perf-"));
  fs.writeFileSync(path.join(data, "settings.json"), JSON.stringify(settings));
  const child = spawn(exe, [site + "busy"], { env: { ...process.env, RUB_DATA_DIR: data, RUB_DEBUG_PORT: String(port), RUB_NO_SETTINGS: "1" }, stdio: "ignore" });
  const out = {};
  try {
    const ui = await connect(port, u => /^https?:\/\/rub\.app\/chrome/.test(u));
    await sleep(2500);
    Object.assign(out, await pageWork(port, site));
    // Answers from the UI thread; anything that blocks it shows up in the next answer.
    await ui(`window.__order = []; BRRR.on("tabs", d => { __order = d.tabs.map(t => t.id); __bytes = JSON.stringify(d).length; }); 0`);
    // Until the tab strip shows the new tab.
    const strip = cmd => ui(`(async () => { const t = performance.now(), had = document.querySelectorAll(".tab").length; ${cmd};
      while (document.querySelectorAll(".tab").length === had && performance.now() - t < 5000) await new Promise(r => setTimeout(r, 1)); return performance.now() - t; })()`);
    const timed = cmd => ui(`(async () => { const t = performance.now(); ${cmd}; await BRRR.call("default_status"); return performance.now() - t; })()`);
    // One tab after a short pause, as people open them; then 20 in a row.
    const paused = [];
    for (let i = 20; i < 24; i++) { await sleep(6500); paused.push(await timed(`BRRR.send("new_tab", { url: ${JSON.stringify(site + "tab/" + i)} })`)); }
    out.newTabAfterPause = stats(paused);
    out.newTabBlocks = [];
    for (let i = 0; i < 20; i++) { out.newTabBlocks.push(await timed(`BRRR.send("new_tab", { url: ${JSON.stringify(site + "tab/" + i)}, background: ${i % 2 === 1} })`)); await sleep(250); }
    out.newTabBlocks = stats(out.newTabBlocks);
    out.newTabShownInStrip = [];
    for (let i = 24; i < 30; i++) { out.newTabShownInStrip.push(await strip(`BRRR.send("new_tab", { url: ${JSON.stringify(site + "tab/" + i)} })`)); await sleep(250); }
    out.newTabShownInStrip = stats(out.newTabShownInStrip);
    await sleep(6000);
    const ids = await ui(`[...document.querySelectorAll(".tab")].map(e => [+e.dataset.id, e.querySelector(".tab-title").textContent])`);
    const tabs = ids.map(([id, title]) => ({ id, n: +(/^tab (\d+)$/.exec(title)?.[1] ?? -1) })).filter(t => t.n >= 0);
    const shown = [], used = [], blocked = [];
    for (const t of tabs.slice(0, 14)) {
      const page = await connect(port, u => u === site + "tab/" + t.n);
      await page("shown = used = 0");
      const r = await ui(`(async () => { const at = performance.timeOrigin + performance.now(), t = performance.now(); BRRR.send("activate_tab", { id: ${t.id} }); await BRRR.call("default_status"); return [at, performance.now() - t]; })()`);
      for (let i = 0; i < 100 && !(await page("used")); i++) await sleep(20);
      if (await page("used")) { shown.push(await page("shown") - r[0]); used.push(await page("used") - r[0]); }
      blocked.push(r[1]);
      page.close();
    }
    Object.assign(out, { tabs: tabs.length, switchPaint: stats(shown), switchUsable: stats(used), switchBlocks: stats(blocked), tabsMessageBytes: await ui("window.__bytes") });
    await ui(`BRRR.send("new_tab")`);
    await sleep(1500);
    const typing = [];
    for (const text of ["w", "we", "wea", "weat", "weath", "weathe", "weather"]) { typing.push(await timed(`BRRR.send("omni_input", { text: ${JSON.stringify(text)}, rect: { left: 200, top: 50, right: 900, bottom: 80 } })`)); await sleep(80); }
    out.typingBlocks = stats(typing);
  } finally {
    try { execFileSync("taskkill", ["/pid", String(child.pid), "/t", "/f"], { stdio: "ignore" }); } catch {}
    await sleep(1500);
  }
  return out;
}

async function measureEdge(site, port) {
  const exe = "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe";
  const data = fs.mkdtempSync(path.join(os.tmpdir(), "edge-perf-"));
  const child = spawn(exe, [`--user-data-dir=${data}`, `--remote-debugging-port=${port}`, "--no-first-run", "--no-default-browser-check", site + "busy"], { stdio: "ignore" });
  try { await sleep(2500); return await pageWork(port, site); }
  finally { try { execFileSync("taskkill", ["/pid", String(child.pid), "/t", "/f"], { stdio: "ignore" }); } catch {} await sleep(1000); }
}

(async () => {
  await new Promise(done => server.listen(0, "127.0.0.1", done));
  const site = `http://127.0.0.1:${server.address().port}/`;
  const exe = path.resolve(process.argv[2]);
  console.log("PERF rub", JSON.stringify(await measureRub(exe, site, 9341, {})));
  if (process.argv.includes("--edge")) {
    console.log("PERF rub-no-adblock", JSON.stringify(await measureRub(exe, site, 9342, { ad_blocking: false })));
    console.log("PERF edge", JSON.stringify(await measureEdge(site, 9343)));
  }
  server.close();
  process.exit(0);
})().catch(error => { console.error(error); process.exit(1); });
