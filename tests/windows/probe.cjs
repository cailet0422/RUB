const { spawn, execFileSync } = require("node:child_process");
const fs = require("node:fs"), http = require("node:http"), os = require("node:os"), path = require("node:path");
const sleep = ms => new Promise(r => setTimeout(r, ms));
const say = (k, v) => console.log("PROBE", k, typeof v === "string" ? v : JSON.stringify(v));
const list = async (port, tries = 5) => { try { return await (await fetch(`http://127.0.0.1:${port}/json/list`, { headers: { Connection: "close" }, signal: AbortSignal.timeout(4000) })).json(); } catch (e) { if (!tries) throw e; await sleep(300); return list(port, tries - 1); } };
async function attach(target) {
  const ws = new WebSocket(target.webSocketDebuggerUrl), waiting = new Map(); let id = 0;
  await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = no; setTimeout(() => no(new Error("no websocket answer")), 5000); });
  ws.onmessage = e => { const m = JSON.parse(e.data); waiting.get(m.id)?.(m); waiting.delete(m.id); };
  const cmd = (method, params = {}) => Promise.race([new Promise(r => { waiting.set(++id, r); ws.send(JSON.stringify({ id, method, params })); }), sleep(15000).then(() => ({ timeout: method }))]);
  const run = async expression => { const m = await cmd("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true, userGesture: true }); return m.result?.exceptionDetails ? "THROWN " + (m.result.exceptionDetails.exception?.description || m.result.exceptionDetails.text) : m.timeout ? "TIMEOUT" : m.result?.result?.value; };
  run.cmd = cmd; run.close = () => ws.close(); return run;
}
async function find(port, match, tries = 60) { for (let i = 0; i < tries; i++) { try { const t = (await list(port)).find(match); if (t) return attach(t); } catch {} await sleep(300); } throw new Error("no target " + match); }
const ps = script => { try { return execFileSync("powershell", ["-NoProfile", "-Command", script], { encoding: "utf8", maxBuffer: 1e8, timeout: 60000 }).trim(); } catch (e) { return "PS ERROR " + String(e.stderr || e).slice(0, 600); } };
const WIN = `Add-Type @"
using System;using System.Text;using System.Collections.Generic;using System.Runtime.InteropServices;
public class W{public delegate bool P(IntPtr h,IntPtr l);public struct R{public int L,T,Ri,B;}
[DllImport("user32.dll")]static extern bool EnumWindows(P p,IntPtr l);[DllImport("user32.dll")]static extern bool IsWindowVisible(IntPtr h);
[DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetWindowText(IntPtr h,StringBuilder s,int n);[DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern int GetClassName(IntPtr h,StringBuilder s,int n);
[DllImport("user32.dll")]static extern bool GetWindowRect(IntPtr h,out R r);[DllImport("user32.dll")]static extern uint GetWindowThreadProcessId(IntPtr h,out uint p);[DllImport("user32.dll")]public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")]public static extern bool SetForegroundWindow(IntPtr h);[DllImport("user32.dll")]public static extern void keybd_event(byte k,byte s,uint f,IntPtr e);
public static string All(){var o=new StringBuilder();var fg=GetForegroundWindow();EnumWindows((h,l)=>{if(!IsWindowVisible(h))return true;var t=new StringBuilder(80);GetWindowText(h,t,80);var c=new StringBuilder(80);GetClassName(h,c,80);R r;GetWindowRect(h,out r);uint p;GetWindowThreadProcessId(h,out p);string n="?";try{n=System.Diagnostics.Process.GetProcessById((int)p).ProcessName;}catch{}
if(r.Ri-r.L>0&&n!="explorer")o.Append((h==fg?"*":"")+n+"|"+c+"|"+t+"|"+r.L+","+r.T+" "+(r.Ri-r.L)+"x"+(r.B-r.T)+" ;; ");return true;},IntPtr.Zero);return o.ToString();}}
"@;`;
const windows = tag => say("windows " + tag, ps(WIN + "[W]::All()"));
const front = name => ps(WIN + `$h=(Get-Process ${name} | ? MainWindowHandle -ne 0 | select -First 1).MainWindowHandle; [W]::keybd_event(0x12,0,0,[IntPtr]::Zero);[W]::keybd_event(0x12,0,2,[IntPtr]::Zero); [W]::SetForegroundWindow($h)`);
const shot = tag => { const b = ps(`Add-Type -A System.Windows.Forms,System.Drawing;$s=[Windows.Forms.Screen]::PrimaryScreen.Bounds;$b=New-Object Drawing.Bitmap $s.Width,$s.Height;[Drawing.Graphics]::FromImage($b).CopyFromScreen(0,0,0,0,$b.Size);$m=New-Object IO.MemoryStream;$c=[Drawing.Imaging.ImageCodecInfo]::GetImageEncoders()|? MimeType -eq 'image/jpeg';$p=New-Object Drawing.Imaging.EncoderParameters 1;$p.Param[0]=New-Object Drawing.Imaging.EncoderParameter ([Drawing.Imaging.Encoder]::Quality),([long]45);$b.Save($m,$c,$p);[Convert]::ToBase64String($m.ToArray())`); b.match(/.{1,3000}/g)?.forEach((x, i) => console.log(`SHOT ${tag} ${i} ${x}`)); };


const [now, old] = process.argv.slice(2).map(p => path.resolve(p)), BW = "nngceckbapebfimnlniiiahkandclblb";
const data = fs.mkdtempSync(path.join(process.cwd(), "rub-probe-"));
fs.writeFileSync(path.join(data, "settings.json"), JSON.stringify({ default_asked: true, language: "ko" }));
const start = (exe, port, args) => spawn(exe, args, { env: { ...process.env, RUB_DATA_DIR: data, RUB_DEBUG_PORT: String(port), RUB_NO_SETTINGS: "1" }, stdio: "ignore" });
const stop = c => { try { execFileSync("taskkill", ["/pid", String(c.pid), "/t", "/f"], { stdio: "ignore" }); } catch {} };
const api = `(async () => { const T = p => Promise.race([Promise.resolve().then(() => p()).catch(e => "ERR " + e.message), new Promise(r => setTimeout(() => r("NO ANSWER"), 8000))]);`;
const pageText = `({ text: document.body.innerText.slice(0, 300), size: [innerWidth, innerHeight] })`;
// What Bitwarden's openFido2Popout does, then the message its background sends to the popout.
async function popout(name, port) {
  const sw = await find(port, t => t.type === "service_worker" && t.url.includes(BW));
  say(name + " worker", await sw(`({ url: location.href, m: chrome.runtime.getManifest().background, v: chrome.runtime.getManifest().version })`));
  await sw(`globalThis.__gone = []; chrome.windows.onRemoved.addListener(id => __gone.push(id)); 0`);
  say(name + " create", await sw(api + `const tab = (await chrome.tabs.query({})).find(t => t.url?.includes("localhost")); const s = await chrome.windows.get(tab.windowId);
    const opt = { type: "popup", focused: true, width: 380, height: 570, left: s.left + s.width - 395, top: s.top + 90, url: "popup/index.html?uilocation=popout&singleActionPopout=vault_Fido2Popout_abc#/fido2?sessionId=abc&fallbackSupported=true&senderTabId=" + tab.id + "&senderUrl=" + encodeURIComponent(tab.url) };
    const made = await T(() => new Promise(r => chrome.windows.create(opt, r))); globalThis.__made = made?.id; return { want: [opt.left, opt.top], id: made?.id ?? null, got: made && [made.left, made.top, made.width, made.height] }; })()`));
  await sleep(4000);
  const pop = await find(port, t => t.url.includes("singleActionPopout"), 10).catch(() => null);
  if (pop) say(name + " popout before message", await pop(pageText));
  await sw(`chrome.runtime.sendMessage({ command: "BrowserFido2UserInterfaceServiceMessage", sessionId: "abc", type: "InformCredentialNotFoundRequest", fallbackSupported: true }).catch(() => {}); 0`);
  await sleep(2500); windows(name + " popout"); shot(name + "-popout");
  if (pop) say(name + " popout after message", await pop(pageText));
  await sw(`chrome.windows.remove(__made).catch(() => {}); 0`); await sleep(1500);
  say(name + " onRemoved has the id", await sw(`[__made ?? null, __gone]`));
}
async function bing(ua) {
  const https = require("node:https");
  const raw = (host, p, headers) => new Promise(done => https.get({ host, path: p, headers }, r => { let n = 0; r.on("data", d => { n += d.length; }).on("end", () => done(r.statusCode + "/" + n)); }).on("error", e => done(String(e))));
  const base = { "User-Agent": ua, Accept: "*/*" }, p = "/osjson.aspx?query=weather&language=ko-KR";
  const cases = { plain: base, lang: { ...base, "Accept-Language": "ko-KR,ko;q=0.9,en;q=0.8" }, fetch: { ...base, "Accept-Language": "*", "Sec-Fetch-Mode": "cors" }, referer: { ...base, Referer: "https://www.bing.com/" }, none: {}, curl: { "User-Agent": "curl/8", Accept: "*/*" } };
  for (let round = 0; round < 3; round++) { const out = {}; for (const host of ["api.bing.com", "www.bing.com"]) for (const [k, h] of Object.entries(cases)) out[host.slice(0, 3) + " " + k] = await raw(host, p, h); say("bing " + round + " " + ua.slice(-60), out); await sleep(1500); }
}
async function toolbar(name, ui, port) {
  await ui(`BRRR.call("ext_open", { id: "${BW}", rect: { left: 600, top: 40, right: 640, bottom: 80 } })`); await sleep(4000);
  const match = t => t.type !== "service_worker" && t.url.includes(BW) && t.url.includes("popup/index");
  const tb = await find(port, match, 10);
  tb(`navigator.credentials.get({ publicKey: { challenge: new Uint8Array(32), rpId: "bitwarden.com", timeout: 60000, userVerification: "required" } }).catch(() => {}); 0`);
  await sleep(3500); windows(name + " passkey");
  ps(WIN + `Add-Type 'using System;using System.Runtime.InteropServices;public class F{[DllImport("user32.dll",CharSet=CharSet.Unicode)]public static extern IntPtr FindWindow(string c,string t);}';[W]::keybd_event(0x12,0,0,[IntPtr]::Zero);[W]::keybd_event(0x12,0,2,[IntPtr]::Zero);[W]::SetForegroundWindow([F]::FindWindow("Credential Dialog Xaml Host",[NullString]::Value))`);
  await sleep(1200); windows(name + " passkey dialog in front"); shot(name + "-passkey");
  windows(name + " later"); say(name + " popup still open", await list(port, 1).then(l => l.some(match), e => "no answer: " + e.cause + " " + e.message));
}
const server = http.createServer((q, r) => { r.writeHead(200, { "Content-Type": "text/html" }); r.end("<title>site</title><body>login page"); }).listen(0, "127.0.0.1", async () => {
  const site = `http://localhost:${server.address().port}/`; const alive = [];
  try {
    let child = start(old, 9333, [site]); alive.push(child);
    let ui = await find(9333, t => /rub\.app\/chrome/.test(t.url)); await sleep(2500);
    say("install with old", await ui(`BRRR.call("ext_install", { source: "chrome", value: "${BW}" })`)); await sleep(5000);
    stop(child); await sleep(2500);
    child = start(now, 9334, [site]); alive.push(child); const port = 9334;
    ui = await find(port, t => /rub\.app\/chrome/.test(t.url)); await sleep(6000);
    const isPop = t => /rub\.app\/popup/.test(t.url);
    const rows = async () => { try { const p = await find(port, isPop, 5); const v = await p(`[...document.querySelectorAll(".omni .mi")].map(e => e.innerText.replace(/\\s+/g, " "))`); p.close(); return v; } catch (e) { return String(e); } };
    const type = async text => { await ui(`document.getElementById("addr").focus(); document.getElementById("addr").select(); 0`); await ui.cmd("Input.insertText", { text }); };
    for (const engine of ["google", "bing", "naver"]) { await ui(`BRRR.call("set_settings", { patch: { search_engine: "${engine}" } })`); await sleep(300); for (const text of ["서울", "weather"]) { await type(text); await sleep(1500); say("suggest " + engine + " " + text, await rows()); } }
    await ui(`BRRR.call("set_settings", { patch: { search_engine: "google" } })`);
    await type("w"); await sleep(1200); const seen = [], p = await find(port, isPop);
    for (const c of "eather to") { await ui.cmd("Input.insertText", { text: c }); for (let i = 0; i < 4; i++) { await sleep(60); seen.push(await p(`document.querySelectorAll(".omni .mi").length`)); } }
    say("rows while typing", seen);
    const keys = k => ps(`Add-Type -A System.Windows.Forms;[Windows.Forms.SendKeys]::SendWait('${k}')`);
    const state = async tag => say(tag, { value: await ui(`document.getElementById("addr").value`), focused: await ui(`document.activeElement.id + " " + document.hasFocus()`), rows: (await rows()).length });
    front("rub"); await sleep(500); keys("^l"); await sleep(400); keys("seoul w"); await sleep(1300); await state("typed with keys");
    const pad = spawn("notepad.exe", { stdio: "ignore" }); alive.push(pad); await sleep(2000); front("notepad"); await sleep(1000); await state("other app in front");
    front("rub"); await sleep(1200); await state("back in RUB"); keys("x"); await sleep(900); await state("one more key"); shot("focus");
    keys("{ESC}"); await sleep(600); await state("after Escape"); stop(pad);
    await popout("rub", port);
    await bing(await ui("navigator.userAgent"));
    stop(child); await sleep(1000);
    const ext = fs.readdirSync(path.join(data, "extensions")).map(d => path.join(data, "extensions", d)).find(d => fs.existsSync(path.join(d, "manifest.json")));
    say("extension files", fs.readdirSync(ext).filter(f => /^rub_|background/.test(f)));
    const edge = ["C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe", "C:/Program Files/Microsoft/Edge/Application/msedge.exe"].find(f => fs.existsSync(f));
    alive.push(spawn(edge, ["--remote-debugging-port=9335", "--user-data-dir=" + path.join(data, "edge"), "--no-first-run", "--load-extension=" + ext, site], { stdio: "ignore" })); await sleep(5000);
    await popout("edge", 9335);
    alive.forEach(stop); await sleep(1500);
    fs.writeFileSync(path.join(data, "probe-mark"), "");
    for (const forget of [false, true]) {
      const reg = fs.readdirSync(data).filter(f => /ext.*\.json$/.test(f)); say("registry", reg);
      const dir = fs.readdirSync(path.join(data, "extensions")).map(d => path.join(data, "extensions", d)).find(d => fs.existsSync(path.join(d, "manifest.json")));
      const m = JSON.parse(fs.readFileSync(path.join(dir, "manifest.json"), "utf8")); m.background.service_worker = "background.js"; fs.writeFileSync(path.join(dir, "manifest.json"), JSON.stringify(m));
      for (const f of ["rub_worker.js", "rub_windows.js"]) fs.rmSync(path.join(dir, f), { force: true });
      for (const f of reg) { const j = JSON.parse(fs.readFileSync(path.join(data, f), "utf8")); for (const e of j.items ?? []) delete e.window_helper; fs.writeFileSync(path.join(data, f), JSON.stringify(j)); }
      if (forget) for (const e of fs.readdirSync(data, { withFileTypes: true })) if (e.isDirectory() && !["extensions", "edge"].includes(e.name)) { say("removing", e.name); fs.rmSync(path.join(data, e.name), { recursive: true, force: true, maxRetries: 5, retryDelay: 500 }); }
      const pp = forget ? 9339 : 9338; child = start(now, pp, [site]); alive.push(child); await find(pp, t => /rub\.app\/chrome/.test(t.url)); await sleep(7000);
      await popout(forget ? "forgotten" : "upgrade", pp); stop(child); await sleep(1500);
    }
    for (const [name, exe, p] of [["new", now, 9336], ["old", old, 9337]]) {
      child = start(exe, p, [site]); alive.push(child);
      const u = await find(p, t => /rub\.app\/chrome/.test(t.url)); await sleep(5000);
      await toolbar(name, u, p); stop(child); await sleep(1500);
    }
  } catch (e) { console.log("PROBE ERROR", e.stack); }
  alive.forEach(stop); process.exit(0);
});
setTimeout(() => { console.log("PROBE ERROR out of time"); process.exit(0); }, 420000);
