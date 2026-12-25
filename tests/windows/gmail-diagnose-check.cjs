// Runs gmail-diagnose.ps1 against a page that sticks on "loading" because of a broken service worker.
const { execFileSync } = require("node:child_process");
const fs = require("node:fs"), http = require("node:http"), os = require("node:os"), path = require("node:path");
const { spawn } = require("node:child_process");
const rub = path.resolve(process.argv[2]), data = fs.mkdtempSync(path.join(os.tmpdir(), "rub-diag-")), out = path.join(data, "report.txt");
const server = http.createServer((q, r) => {
  const p = q.url.split("?")[0], send = (t, b, h = {}) => { r.writeHead(200, { "Content-Type": t, ...h }); r.end(b); };
  if (p === "/mail/hang") return;
  if (p === "/mail/no") { r.writeHead(403); return r.end(); }
  if (p === "/mail/sw.js") return send("text/javascript", `oninstall = () => skipWaiting(); onactivate = e => e.waitUntil(clients.claim()); onfetch = e => { if (e.request.url.includes("app.js")) e.respondWith(new Promise(() => {})); };`);
  if (p === "/mail/app.js") return send("text/javascript", `document.body.insertAdjacentHTML === 0; const d = document.createElement("div"); d.setAttribute("role", "main"); document.body.append(d);`);
  if (p === "/mail/u/0/") return send("text/html", `<!doctype html><title>secret title</title><div id=loading>Loading someone@example.com</div><script>
    fetch("/mail/hang?token=SECRETVALUE"); fetch("/mail/no?u=someone@example.com"); setTimeout(() => { throw new Error("broken for someone@example.com"); }, 300);
    navigator.serviceWorker.register("/mail/sw.js", { scope: "/mail/" }).then(() => navigator.serviceWorker.ready).then(() => { const s = document.createElement("script"); s.src = "/mail/app.js"; document.body.append(s); });
  </script>`, { "Content-Security-Policy": "object-src 'none'" });
  r.writeHead(404); r.end();
});
server.listen(0, "127.0.0.1", () => {
  const url = `http://127.0.0.1:${server.address().port}/mail/u/0/`;
  fs.writeFileSync(path.join(data, "settings.json"), JSON.stringify({ default_asked: true }));
  const child = spawn("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", path.join(__dirname, "gmail-diagnose.ps1"), "-Rub", rub, "-Url", url, "-Seconds", "10", "-Out", out],
    { env: { ...process.env, RUB_DATA_DIR: data, RUB_NO_SETTINGS: "1" }, stdio: "inherit" });
  child.on("exit", code => {
    const text = fs.existsSync(out) ? fs.readFileSync(out, "utf8") : "";
    console.log(text);
    try { execFileSync("taskkill", ["/im", "rub.exe", "/t", "/f"], { stdio: "ignore" }); } catch {}
    const [, first = "", second = ""] = text.split("== ");
    const checks = {
      exit: code === 0, stuck: first.includes('"opened":false'), recovers: second.includes('"opened":true'),
      pending: /still waiting:[^]*\/mail\/hang/.test(first), exception: first.includes("EXCEPTION") && first.includes("broken for <email>"),
      http: first.includes("HTTP 403"), private: !/someone@|SECRETVALUE|secret title/.test(text),
    };
    console.log("DIAG", JSON.stringify(checks));
    process.exit(Object.values(checks).every(Boolean) ? 0 : 1);
  });
});
