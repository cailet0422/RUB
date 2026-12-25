# RUB Gmail 진단: 메일이 열리지 않을 때 어디에서 멈추는지 기록합니다.
# 메일 내용, 쿠키, 비밀번호는 읽지 않습니다. 주소의 ? 뒷부분과 이메일 주소는 지우고 저장합니다.
# 결과는 바탕 화면의 텍스트 파일로만 저장되며, 어디에도 전송하지 않습니다.
param(
  [string]$Rub = "",
  [string]$Url = "https://mail.google.com/mail/u/0/",
  [int]$Seconds = 40,
  [string]$Out = (Join-Path ([Environment]::GetFolderPath("Desktop")) "RUB-Gmail-진단.txt")
)
$ErrorActionPreference = "Stop"
$target = [Uri]$Url

if (-not $Rub) {
  $running = Get-Process rub -ErrorAction SilentlyContinue | Where-Object { $_.Path } | Select-Object -First 1
  if ($running) { $Rub = $running.Path }
  else { $Rub = Join-Path $env:LOCALAPPDATA "Programs\RUB\rub.exe" }
}
if (-not (Test-Path $Rub)) { Write-Host "RUB를 찾지 못했습니다. RUB를 켠 상태에서 다시 실행해 주세요."; exit 1 }
while (Get-Process rub -ErrorAction SilentlyContinue) {
  Write-Host "RUB 창을 모두 닫아 주세요. 닫히면 자동으로 계속합니다. (다운로드 중이면 끝난 뒤에 닫으세요)"
  Start-Sleep 3
}

function Clean([string]$s) {
  $s = $s -replace '[A-Za-z0-9._%+-]+(@|%40)[A-Za-z0-9.-]+', '<email>'
  $s = $s -replace '(https?://[^\s?#"'']+)[?#][^\s"'']*', '$1?...'
  $s = $s -replace '[A-Za-z0-9_\-]{60,}', '<long>'
  $s = $s -replace '\s+', ' '
  if ($s.Length -gt 300) { $s = $s.Substring(0, 300) + '...' }
  $s
}

$listener = New-Object System.Net.Sockets.TcpListener ([System.Net.IPAddress]::Loopback, 0)
$listener.Start(); $port = $listener.LocalEndpoint.Port; $listener.Stop()
$env:RUB_DEBUG_PORT = "$port"
Start-Process -FilePath $Rub -ArgumentList $Url
Remove-Item Env:RUB_DEBUG_PORT

Write-Host "RUB에서 Gmail을 엽니다. 로그인 화면이 나오면 평소처럼 로그인해 주세요. (최대 5분 기다립니다)"
$page = $null
$until = (Get-Date).AddMinutes(5)
while (-not $page -and (Get-Date) -lt $until) {
  Start-Sleep 1
  try {
    $list = (Invoke-WebRequest "http://127.0.0.1:$port/json/list" -UseBasicParsing -TimeoutSec 5).Content | ConvertFrom-Json
    $page = $list | Where-Object { $_.type -eq "page" -and $_.url.StartsWith($target.GetLeftPart([UriPartial]::Authority) + $target.AbsolutePath.Substring(0, [Math]::Min(6, $target.AbsolutePath.Length))) } | Select-Object -First 1
  } catch {}
}
if (-not $page) { Write-Host "Gmail 화면을 찾지 못했습니다. 로그인한 뒤 다시 실행해 주세요."; exit 1 }

$ws = New-Object System.Net.WebSockets.ClientWebSocket
[void]$ws.ConnectAsync([Uri]$page.webSocketDebuggerUrl, [Threading.CancellationToken]::None).Wait(10000)
$script:id = 0; $script:reading = $null
$buffer = New-Object byte[] 1048576
$message = New-Object System.IO.MemoryStream
$lines = New-Object System.Collections.Generic.List[string]

function Send($method, $params = @{}, $session = "") {
  $script:id++
  $body = @{ id = $script:id; method = $method; params = $params }
  if ($session) { $body.sessionId = $session }
  $bytes = [Text.Encoding]::UTF8.GetBytes(($body | ConvertTo-Json -Depth 6 -Compress))
  [void]$ws.SendAsync((New-Object ArraySegment[byte] (,$bytes)), "Text", $true, [Threading.CancellationToken]::None).Wait(5000)
  $script:id
}
# One message, or $null when none arrives in time.
function Receive([int]$ms) {
  while ($true) {
    if (-not $script:reading) { $script:reading = $ws.ReceiveAsync((New-Object ArraySegment[byte] (,$buffer)), [Threading.CancellationToken]::None) }
    if (-not $script:reading.Wait($ms)) { return $null }
    $part = $script:reading.Result; $script:reading = $null
    $message.Write($buffer, 0, $part.Count)
    if ($part.EndOfMessage) {
      $text = [Text.Encoding]::UTF8.GetString($message.ToArray()); $message.SetLength(0)
      return $text
    }
  }
}

$watched = "Network\.(requestWillBeSent|responseReceived|loadingFinished|loadingFailed)|Runtime\.(exceptionThrown|consoleAPICalled)|Log\.entryAdded|Target\.attachedToTarget|Page\.frameNavigated"
function Watch([string]$name, [int]$seconds) {
  $requests = @{}; $notes = [ordered]@{}; $counts = @{ total = 0; done = 0; failed = 0 }; $kinds = @{}
  $clock = [Diagnostics.Stopwatch]::StartNew()
  $note = { param($text) $text = Clean $text; if ($notes.Contains($text)) { $notes[$text]++ } elseif ($notes.Count -lt 80) { $notes[$text] = 1 } }
  $at = { "[{0,5:n1}s]" -f $clock.Elapsed.TotalSeconds }
  while ($clock.Elapsed.TotalSeconds -lt $seconds) {
    $text = Receive 500
    if (-not $text -or $text -notmatch "^\{`"method`":`"($watched)`"") { continue }
    try { $m = $text | ConvertFrom-Json } catch { continue }
    $p = $m.params; $key = "$($m.sessionId)/$($p.requestId)"
    switch ($m.method) {
      "Network.requestWillBeSent" { $counts.total++; $requests[$key] = @{ url = $p.request.url; type = $p.type; start = $clock.Elapsed.TotalSeconds; status = "" } }
      "Network.responseReceived" {
        if ($requests[$key]) { $requests[$key].status = "$($p.response.status)$(if ($p.response.fromServiceWorker) { ' (service worker)' })" }
        if ($p.response.status -ge 400) { & $note "HTTP $($p.response.status) $($p.response.statusText) $($p.type) $($p.response.url)" }
      }
      "Network.loadingFinished" { $counts.done++; $requests.Remove($key) }
      "Network.loadingFailed" { $counts.failed++; & $note "FAILED $($p.errorText) $($p.blockedReason) $($p.type) canceled=$($p.canceled) $($requests[$key].url)"; $requests.Remove($key) }
      "Runtime.exceptionThrown" { & $note "EXCEPTION $($p.exceptionDetails.text) $($p.exceptionDetails.exception.description) @ $($p.exceptionDetails.url):$($p.exceptionDetails.lineNumber)" }
      "Runtime.consoleAPICalled" { if ($p.type -in "error", "warning", "assert") { & $note "CONSOLE $($p.type) $(($p.args | ForEach-Object { if ($_.value) { $_.value } else { $_.description } }) -join ' ')" } }
      "Log.entryAdded" { if ($p.entry.level -in "error", "warning") { & $note "LOG $($p.entry.source) $($p.entry.text) $($p.entry.url)" } }
      "Page.frameNavigated" { if (-not $p.frame.parentId) { $lines.Add("  $(& $at) page $(Clean $p.frame.url)") } }
      "Target.attachedToTarget" {
        $kinds[$p.targetInfo.type] = 1 + $kinds[$p.targetInfo.type]
        foreach ($domain in "Network", "Runtime", "Log") { [void](Send "$domain.enable" @{} $p.sessionId) }
      }
    }
  }
  $lines.Add("  requests: started $($counts.total), finished $($counts.done), failed $($counts.failed); frames/workers: $(($kinds.Keys | Sort-Object | ForEach-Object { "$_=$($kinds[$_])" }) -join ', ')")
  $lines.Add("  still waiting:")
  $requests.Values | Sort-Object { $_.start } | Select-Object -First 25 | ForEach-Object { $lines.Add(("    from {0:n1}s {1} status={2} {3}" -f $_.start, $_.type, $_.status, (Clean $_.url))) }
  $lines.Add("  problems:")
  foreach ($n in $notes.Keys) { $lines.Add("    x$($notes[$n]) $n") }
}

$probe = @'
(async () => {
  const wait = (p) => Promise.race([Promise.resolve(p).catch(e => "error " + e.name), new Promise(r => setTimeout(() => r("no answer"), 3000))]);
  const box = s => { const e = document.querySelector(s); if (!e) return "missing"; const r = e.getBoundingClientRect(); return getComputedStyle(e).display + " " + Math.round(r.width) + "x" + Math.round(r.height); };
  return JSON.stringify({
    opened: !!document.querySelector('[role="main"]'),
    ready: document.readyState, visibility: document.visibilityState, focus: document.hasFocus(), online: navigator.onLine,
    elements: document.querySelectorAll("*").length, frames: frames.length, loadingBox: box("#loading"),
    animationFrame: await wait(new Promise(r => requestAnimationFrame(() => r("ok")))),
    idle: await wait(new Promise(r => requestIdleCallback(() => r("ok")))),
    cookies: navigator.cookieEnabled,
    serviceWorkers: await wait(navigator.serviceWorker?.getRegistrations().then(l => l.map(r => [r.active?.state, !!r.waiting, !!r.installing]))),
    caches: await wait(globalThis.caches?.keys().then(k => k.length)),
    databases: await wait(indexedDB.databases().then(d => d.length)),
    openDatabase: await wait(new Promise(r => { const q = indexedDB.open("rub-diagnose"); q.onsuccess = () => { q.result.close(); indexedDB.deleteDatabase("rub-diagnose"); r("ok"); }; q.onerror = () => r("error " + q.error?.name); q.onblocked = () => r("blocked"); })),
    storage: await wait(navigator.storage?.estimate().then(e => Math.round(e.usage / 1048576) + "/" + Math.round(e.quota / 1048576) + " MB")),
    locks: await wait(navigator.locks?.query().then(l => l.held.length + " held, " + l.pending.length + " pending")),
    notifications: globalThis.Notification?.permission,
    agent: navigator.userAgent
  });
})()
'@
function State {
  $sent = Send "Runtime.evaluate" @{ expression = $probe; awaitPromise = $true; returnByValue = $true }
  $until = (Get-Date).AddSeconds(30)
  while ((Get-Date) -lt $until) {
    $text = Receive 1000
    if ($text -and $text -match "^\{`"id`":$sent,") {
      $m = $text | ConvertFrom-Json
      $lines.Add("  state: " + $m.result.result.value + $m.result.exceptionDetails.text)
      return
    }
  }
  $lines.Add("  state: the page did not answer in 30 s (its scripts are busy or stuck)")
}

$lines.Add("RUB Gmail diagnosis 1")
$lines.Add("RUB $((Get-Item $Rub).VersionInfo.ProductVersion); Windows $([Environment]::OSVersion.Version)")
$exts = (Invoke-WebRequest "http://127.0.0.1:$port/json/list" -UseBasicParsing).Content | ConvertFrom-Json | Where-Object { $_.url -like "chrome-extension:*" }
$lines.Add("extension pages/workers running: $(@($exts).Count)")
foreach ($domain in "Page", "Network", "Runtime", "Log") { [void](Send "$domain.enable") }
[void](Send "Target.setAutoAttach" @{ autoAttach = $true; waitForDebuggerOnStart = $false; flatten = $true })

Write-Host "1/2 평소처럼 여는 중... (${Seconds}초) 창을 건드리지 말고 기다려 주세요."
$lines.Add(""); $lines.Add("== 1. normal reload")
[void](Send "Page.reload"); Watch "normal" $Seconds; State

Write-Host "2/2 저장된 캐시를 쓰지 않고 여는 중... (${Seconds}초)"
$lines.Add(""); $lines.Add("== 2. reload without cache and service worker")
[void](Send "Network.setCacheDisabled" @{ cacheDisabled = $true })
[void](Send "Network.setBypassServiceWorker" @{ bypass = $true })
[void](Send "Page.reload" @{ ignoreCache = $true }); Watch "fresh" $Seconds; State

[IO.File]::WriteAllLines($Out, $lines, (New-Object Text.UTF8Encoding $true))
$ws.Abort()
Write-Host ""
Write-Host "끝났습니다. 이 파일을 보내 주세요: $Out"
Write-Host "진단이 끝났으니 RUB를 닫고 다시 켜 주세요. 진단용 연결도 함께 닫힙니다."
