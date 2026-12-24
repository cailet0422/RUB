// Measures how long RUB's own UI waits for an answer while a page streams media.
// Usage (Windows, Node 22+): node tests/windows/ui-latency.cjs path\to\rub.exe [max-ms]
const { spawn, execFileSync } = require("node:child_process");
const fs = require("node:fs");
const http = require("node:http");
const os = require("node:os");
const path = require("node:path");

const exe = path.resolve(process.argv[2]);
const limit = Number(process.argv[3] || 0);
const sleep = ms => new Promise(done => setTimeout(done, ms));
const PORT = 9333;

// Six parallel loops ask for ranges of one long video, as streaming players do.
const PAGE = `<!doctype html><title>stream</title><script>
let n = 0;
async function loop() {
  while (!window.stop_) { try { await (await fetch("/clip.mp4?bytes=" + n++)).arrayBuffer(); } catch {} }
}
window.start = () => { for (let i = 0; i < 6; i++) loop(); };
</script>`;

let served = 0;
const server = http.createServer((req, res) => {
  if (!req.url.startsWith("/clip.mp4")) {
    res.writeHead(200, { "Content-Type": "text/html" });
    return res.end(PAGE);
  }
  served++;
  res.writeHead(200, { "Content-Type": "video/mp4", "Content-Range": "bytes 0-15/90000000", "Cache-Control": "no-store" });
  res.end(Buffer.alloc(16));
});

async function connect(match) {
  for (let i = 0; i < 80; i++) {
    try {
      const pages = await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json();
      const page = pages.find(p => match(p.url));
      if (page) {
        const ws = new WebSocket(page.webSocketDebuggerUrl);
        await new Promise((ok, fail) => { ws.onopen = ok; ws.onerror = fail; });
        let id = 0;
        const waiting = new Map();
        ws.onmessage = event => {
          const m = JSON.parse(event.data);
          waiting.get(m.id)?.(m.result);
          waiting.delete(m.id);
        };
        return expression => new Promise(done => {
          waiting.set(++id, r => done(r?.result?.value));
          ws.send(JSON.stringify({ id, method: "Runtime.evaluate", params: { expression, awaitPromise: true, returnByValue: true } }));
        });
      }
    } catch {}
    await sleep(500);
  }
  throw new Error("RUB did not open the expected page");
}

// The same round trip a click on a toolbar button makes.
const ROUND_TRIP = `(async () => { const t = performance.now();
  await Promise.race([BRRR.call("default_status"), new Promise(r => setTimeout(r, 15000))]);
  return performance.now() - t; })()`;

async function sample(ui, ms) {
  const times = [];
  for (const end = Date.now() + ms; Date.now() < end; await sleep(100)) times.push(await ui(ROUND_TRIP));
  times.sort((a, b) => a - b);
  return { samples: times.length, median: Math.round(times[times.length >> 1]), max: Math.round(times.at(-1)) };
}

(async () => {
  const data = fs.mkdtempSync(path.join(os.tmpdir(), "rub-latency-"));
  await new Promise(done => server.listen(0, "127.0.0.1", done));
  const site = `http://127.0.0.1:${server.address().port}/`;
  const child = spawn(exe, [site], { env: { ...process.env, RUB_DATA_DIR: data, RUB_DEBUG_PORT: String(PORT), RUB_NO_SETTINGS: "1" }, stdio: "ignore" });
  let failed = false;
  try {
    const ui = await connect(url => /^https?:\/\/rub\.app\/chrome/.test(url));
    const page = await connect(url => url.startsWith(site));
    await sleep(4000);
    const idle = await sample(ui, 5000);
    await page("start()");
    await sleep(1500);
    const before = served;
    const busy = await sample(ui, 12000);
    console.log(JSON.stringify({ exe: path.basename(exe), idle, streaming: busy, responses: served - before }));
    failed = served === before || (limit > 0 && busy.max > limit);
    if (failed) console.error(`UI answers took up to ${busy.max} ms (limit ${limit} ms)`);
  } finally {
    try { execFileSync("taskkill", ["/pid", String(child.pid), "/t", "/f"], { stdio: "ignore" }); } catch {}
    server.close();
  }
  process.exit(failed ? 1 : 0);
})().catch(error => { console.error(error); process.exit(1); });
