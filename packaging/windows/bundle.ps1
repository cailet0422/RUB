# Run after build.ps1, in the same x64 Visual Studio developer shell.
[CmdletBinding()]
param([switch]$DebugBuild)

$ErrorActionPreference = "Stop"
$repo = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot "../.."))
$launcher = Join-Path $PSScriptRoot "launcher"
$profileDir = if ($DebugBuild) { "debug" } else { "release" }
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "target" }
if (-not [IO.Path]::IsPathRooted($target)) { $target = Join-Path $repo $target }
$target = [IO.Path]::GetFullPath($target)
$dir = Join-Path $target $profileDir
$version = (Select-String -LiteralPath "$repo/Cargo.toml" -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
if (-not $version) { throw "Cannot read RUB version from Cargo.toml" }
$gst = $env:GSTREAMER_1_0_ROOT_MSVC_X86_64
if (-not $gst) { $gst = "C:\gstreamer\1.0\msvc_x86_64" }

function Find-RubCrt {
    $paths = @()
    if ($env:VCToolsRedistDir) { $paths += "$env:VCToolsRedistDir/x64/Microsoft.VC*.CRT" }
    if ($env:VCINSTALLDIR) { $paths += "$env:VCINSTALLDIR/Redist/MSVC/*/x64/Microsoft.VC*.CRT" }
    foreach ($path in $paths) {
        $crt = Get-ChildItem -Path $path -Directory -ErrorAction SilentlyContinue |
            Sort-Object FullName -Descending | Select-Object -First 1
        if ($crt) { return $crt.FullName }
    }
    throw "MSVC x64 app-local redistributable not found. Run in a Visual Studio x64 developer shell."
}

function Copy-RubFile([string]$Source, [string]$Destination) {
    if (-not (Test-Path -LiteralPath $Source -PathType Leaf)) { throw "Missing runtime file $Source" }
    [IO.File]::Copy($Source, $Destination, $false)
}

function Test-RubProcess([string]$Binary, [string[]]$Arguments, [int]$Expected) {
    $process = Start-Process -FilePath $Binary -ArgumentList $Arguments -PassThru
    if (-not $process.WaitForExit(120000)) {
        $process.Kill()
        throw "Timed out running $Binary $Arguments"
    }
    if ($process.ExitCode -ne $Expected) {
        throw "Expected exit $Expected, got $($process.ExitCode) running $Binary $Arguments"
    }
}

$work = Join-Path $dir ("bundle-" + [Guid]::NewGuid().ToString("N"))
$stage = Join-Path $work "files"
$artifact = Join-Path $dir "rub-beta.exe"
$binary = Join-Path $work "rub.exe"
$payload = Join-Path $work "payload.zst"
$manifest = Join-Path $work "manifest.txt"
$cache = Join-Path $work "local"
$report = Join-Path $work "media.json"
$save = @{}
foreach ($key in @("PATH", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "LOCALAPPDATA",
                   "RUB_LAUNCHER_VERSION", "RUB_LAUNCHER_MANIFEST", "GSTREAMER_1_0_ROOT_MSVC_X86_64")) {
    $save[$key] = [Environment]::GetEnvironmentVariable($key, "Process")
}
try {
    foreach ($path in @("$stage/plugins", "$stage/licenses", $cache)) {
        [void][IO.Directory]::CreateDirectory($path)
    }
    Copy-RubFile "$dir/rub.exe" "$stage/rub-engine.exe"
    foreach ($dll in @("libEGL.dll", "libGLESv2.dll")) { Copy-RubFile "$dir/$dll" "$stage/$dll" }
    $crt = Find-RubCrt
    foreach ($dll in Get-ChildItem -LiteralPath $crt -File -Filter "*.dll") {
        Copy-RubFile $dll.FullName "$stage/$($dll.Name)"
    }
    foreach ($file in @("msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll")) {
        if (-not (Test-Path -LiteralPath "$stage/$file")) { throw "Missing VC runtime $file" }
    }
    # Pin the component set. Do not copy every optional plugin on a developer's machine.
    $gstVersion = & "$gst/bin/gst-inspect-1.0.exe" --version
    if ($LASTEXITCODE -ne 0 -or -not ($gstVersion -match '^GStreamer 1\.26\.11\s*$')) {
        throw "Expected GStreamer MSVC 1.26.11"
    }
    foreach ($relative in Get-Content -LiteralPath "$launcher/gstreamer-runtime.txt") {
        if (-not $relative -or $relative.StartsWith("#")) { continue }
        $folder = if ($relative.StartsWith("lib/")) { "$stage/plugins" } else { $stage }
        Copy-RubFile "$gst/$relative" "$folder/$([IO.Path]::GetFileName($relative))"
    }
    Copy-RubFile "$launcher/NOTICE.txt" "$stage/NOTICE.txt"
    Copy-RubFile "$repo/docs/yuv-license.md" "$stage/licenses/yuv.txt"
    Copy-RubFile "$repo/docs/vvdec-licenses.md" "$stage/licenses/vvdec.txt"
    Copy-RubFile "$repo/docs/render-licenses.md" "$stage/licenses/render.txt"
    Copy-RubFile "$repo/docs/hangul-license.md" "$stage/licenses/hangul.txt"
    Copy-RubFile "$repo/vendor/servo-script/LICENSE" "$stage/licenses/Servo-MPL.txt"
    foreach ($file in Get-ChildItem -LiteralPath "$launcher/licenses" -File -Filter "*.txt") {
        Copy-RubFile $file.FullName "$stage/licenses/$($file.Name)"
    }

    $triple = "x86_64-pc-windows-msvc"
    $out = Join-Path $target "rub-launcher"
    $cargoArgs = @("--locked", "--release", "--target", $triple, "--target-dir", $out,
                   "--manifest-path", "$launcher/Cargo.toml")
    $env:RUB_LAUNCHER_VERSION = $version
    $env:RUB_LAUNCHER_MANIFEST = $null
    $env:CARGO_ENCODED_RUSTFLAGS = $null
    $env:RUSTFLAGS = "-C target-feature=+crt-static"
    # Exercise real NTFS sharing and deletion semantics before making an artifact.
    & cargo test @cargoArgs --features pack
    if ($LASTEXITCODE -ne 0) { throw "RUB launcher tests failed" }
    & cargo build @cargoArgs --features pack --bin rub-pack
    if ($LASTEXITCODE -ne 0) { throw "Could not build RUB packer" }
    & "$out/$triple/release/rub-pack.exe" $stage $payload $manifest
    if ($LASTEXITCODE -ne 0) { throw "Could not compress RUB runtime" }
    $env:RUB_LAUNCHER_MANIFEST = $manifest
    & cargo build @cargoArgs --bin rub-launcher
    if ($LASTEXITCODE -ne 0) { throw "Could not build standalone launcher" }

    $stream = [IO.File]::Open($binary, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None)
    try {
        foreach ($source in @("$out/$triple/release/rub-launcher.exe", $payload)) {
            $inputStream = [IO.File]::OpenRead($source)
            try { $inputStream.CopyTo($stream) } finally { $inputStream.Dispose() }
        }
        $stream.Flush($true)
    } finally { $stream.Dispose() }

    # A cold launch and a second warm launch, with no global runtime on PATH.
    $env:PATH = "$env:SystemRoot\System32;$env:SystemRoot"
    $env:LOCALAPPDATA = $cache
    $env:GSTREAMER_1_0_ROOT_MSVC_X86_64 = $null
    Test-RubProcess $binary @("--rub-update-probe", $version) 73
    Test-RubProcess $binary @("--media-info", "--no-hw-accel", "--output", ('"' + $report + '"')) 0
    $info = Get-Content -LiteralPath $report -Raw | ConvertFrom-Json
    if ($info.version -ne "1.26.11" -or $info.hardwareAcceleration -ne $false -or $info.missingElements.Count) {
        throw "Invalid bundled media probe report: $($info | ConvertTo-Json -Depth 8 -Compress)"
    }
    Get-Content -LiteralPath $report -Raw
    Move-Item -LiteralPath $binary -Destination $artifact -Force
    Get-Item -LiteralPath $artifact | Format-Table FullName, Length
    Get-FileHash -Algorithm SHA256 -LiteralPath $artifact
} finally {
    foreach ($key in $save.Keys) {
        [Environment]::SetEnvironmentVariable($key, $save[$key], "Process")
    }
    if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force }
}
