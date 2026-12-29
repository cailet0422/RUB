const { spawn, execFileSync } = require("node:child_process");
const fs = require("node:fs"), http = require("node:http"), os = require("node:os"), path = require("node:path");
const sleep = ms => new Promise(r => setTimeout(r, ms));
const say = (k, v) => console.log("PROBE", k, typeof v === "string" ? v : JSON.stringify(v));
const list = async port => (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
async function attach(target) {
  const ws = new WebSocket(target.webSocketDebuggerUrl), waiting = new Map(); let id = 0;
  await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = no; });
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

const exe = path.resolve(process.argv[2]), port = 9333, BW = "nngceckbapebfimnlniiiahkandclblb";
const data = fs.mkdtempSync(path.join(process.cwd(), "rub-probe-"));
fs.writeFileSync(path.join(data, "settings.json"), JSON.stringify({ default_asked: true, language: "ko" }));
const server = http.createServer((q, r) => { r.writeHead(200, { "Content-Type": "text/html" }); r.end("<title>site</title><body>login page"); }).listen(0, "127.0.0.1", async () => {
  const site = `http://localhost:${server.address().port}/`;
  const child = spawn(exe, [site], { env: { ...process.env, RUB_DATA_DIR: data, RUB_DEBUG_PORT: String(port), RUB_NO_SETTINGS: "1" }, stdio: "ignore" });
  try {
    const ui = await find(port, t => /rub\.app\/chrome/.test(t.url)); await sleep(3000);
    // ---- suggestions
    const isPop = t => /rub\.app\/popup/.test(t.url);
    const type = async text => { await ui(`addr.focus(); addr.select(); 0`.replaceAll("addr", "document.getElementById('addr')")); await ui.cmd("Input.insertText", { text }); };
    const rows = async () => { try { const p = await find(port, isPop, 5); const v = await p(`[...document.querySelectorAll(".omni .mi")].map(e => e.innerText.replace(/\\s+/g, " "))`); p.close(); return v; } catch (e) { return String(e); } };
    say("engine", await ui("navigator.userAgent"));
    for (const u of ["https://api.bing.com/osjson.aspx?query=weather&language=ko-KR", "https://www.bing.com/osjson.aspx?query=weather&language=ko-KR", "https://api.bing.com/osjson.aspx?query=%EC%84%9C%EC%9A%B8", "https://www.bing.com/AS/Suggestions?qry=weather&cvid=1&mkt=ko-KR"])
      for (const ua of ["Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36 Edg/140.0.0.0", "curl/8"])
        try { const r = await fetch(u, { headers: { "User-Agent": ua } }); say("bing " + u, [r.status, r.headers.get("content-type"), (await r.text()).slice(0, 250)]); } catch (e) { say("bing " + u, String(e)); }
    await ui(`BRRR.call("set_settings", { patch: { search_engine: "google" } })`);
    // letter by letter: how the list changes while typing
    await type("w"); const seen = []; const p = await find(port, isPop);
    for (const c of "eather to") { await ui.cmd("Input.insertText", { text: c }); for (let i = 0; i < 4; i++) { await sleep(60); seen.push(await p(`document.querySelectorAll(".omni .mi").length`)); } }
    say("rows while typing", seen); windows("typing"); shot("typing");
    // ---- focus loss
    const keys = k => ps(`Add-Type -A System.Windows.Forms;[Windows.Forms.SendKeys]::SendWait('${k}')`);
    const state = async tag => say(tag, { value: await ui(`document.getElementById("addr").value`), focused: await ui(`document.activeElement.id + " " + document.hasFocus()`), rows: await rows() });
    front("rub"); await sleep(600); keys("^l"); await sleep(500); keys("seoul w"); await sleep(1500); await state("typed with keys");
    spawn("notepad.exe", { stdio: "ignore", detached: true }); await sleep(2500); front("notepad"); await sleep(1200); await state("other app in front"); windows("notepad");
    front("rub"); await sleep(1200); await state("back in RUB"); keys("x"); await sleep(900); await state("one more key");
    execFileSync("taskkill", ["/im", "notepad.exe", "/f"], { stdio: "ignore" });
    // ---- Bitwarden
    say("install", await ui(`BRRR.call("ext_install", { source: "chrome", value: "${BW}" })`)); await sleep(9000);
    say("targets", (await list(port)).map(t => t.type + " " + t.url.slice(0, 110)));
    const sw = await find(port, t => t.type === "service_worker" && t.url.includes(BW));
    say("manifest", await sw(`(m => ({ v: m.version, bg: m.background, js: m.content_scripts?.map(c => c.js) }))(chrome.runtime.getManifest())`));
    const api = `(async () => { const T = p => Promise.race([Promise.resolve().then(() => p()).catch(e => "ERR " + e.message), new Promise(r => setTimeout(() => r("NO ANSWER"), 4000))]);`;
    say("chrome.windows", await sw(api + `const all = await T(() => chrome.windows.getAll({ populate: true })); const tabs = await T(() => chrome.tabs.query({}));
      return { all: Array.isArray(all) ? all.map(w => ({ ...w, tabs: w.tabs?.map(t => t.id + " " + t.url?.slice(0, 60)) })) : all, tabs: Array.isArray(tabs) ? tabs.map(t => [t.id, t.windowId, t.active, t.url?.slice(0, 60)]) : tabs }; })()`));
    say("create", await sw(api + `const tab = (await chrome.tabs.query({})).find(t => t.url?.includes("localhost")); const s = await T(() => chrome.windows.get(tab.windowId));
      const w = 380, opt = { type: "popup", focused: true, width: w, height: 570, left: s.left + s.width - w - 15, top: s.top + 90, url: "popup/index.html?uilocation=popout&singleActionPopout=vault_Fido2Popout_abc#/fido2?sessionId=abc&fallbackSupported=true&senderTabId=" + tab.id + "&senderUrl=" + encodeURIComponent(tab.url) };
      const made = await T(() => chrome.windows.create(opt)); return { sender: s, opt, made }; })()`));
    await sleep(5000); windows("popout"); shot("popout");
    const pop = await find(port, t => t.url.includes("singleActionPopout"), 10).catch(e => null);
    if (pop) say("popout page", await pop(`({ url: location.href, text: document.body.innerText.slice(0, 300), size: [innerWidth, innerHeight], vis: document.visibilityState, focus: document.hasFocus() })`));
    say("after", await sw(api + `return { w: await T(() => chrome.windows.getAll({ populate: true })).then(a => a.map?.(w => [w.id, w.type, w.left, w.top, w.width, w.height, w.focused, w.tabs?.map(t => t.url?.slice(0, 90))]) ?? a), q: await T(() => chrome.tabs.query({ url: chrome.runtime.getURL("popup/index.html") + "*" })).then(a => a.map?.(t => t.url) ?? a) }; })()`));
    say("close", await sw(api + `const t = (await chrome.tabs.query({})).find(t => t.url?.includes("singleActionPopout")); return t ? { r: await T(() => chrome.windows.remove(t.windowId)) } : "no tab"; })()`)); await sleep(1500); windows("closed");
    // ---- toolbar popup + Windows Security dialog
    say("open popup", await ui(`BRRR.call("ext_open", { id: "${BW}", rect: [600, 40, 640, 80] })`)); await sleep(6000); windows("toolbar popup"); shot("toolbar");
    const tb = await find(port, t => t.type !== "service_worker" && t.url.includes(BW) && !t.url.includes("singleAction") && t.url.includes("popup/index"), 10).catch(() => null);
    if (tb) {
      tb(`window.__r = "waiting"; navigator.credentials.get({ publicKey: { challenge: new Uint8Array(32), rpId: "bitwarden.com", timeout: 60000, userVerification: "required" } }).then(c => __r = "ok", e => __r = e.name + ": " + e.message); 0`);
      await sleep(5000); windows("passkey dialog"); shot("passkey"); say("passkey", await tb(`__r`)); say("popup alive", (await list(port)).filter(t => t.url.includes("popup/index")).map(t => t.url));
    } else say("toolbar popup", "no target");
  } catch (e) { console.log("PROBE ERROR", e.stack); }
  try { execFileSync("taskkill", ["/pid", String(child.pid), "/t", "/f"], { stdio: "ignore" }); } catch {}
  process.exit(0);
});
